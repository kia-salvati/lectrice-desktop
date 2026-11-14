//! The paired phones (`<data>/link/peers.json`): public keys and names only, at most `MAX_PAIRED_PHONES`, written
//! atomically and readable by the user only. Pairing a ninth phone drops the one seen least recently.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lectrice_domain::{AppError, AppResult, Clock, ErrorName};
use lectrice_link::limits::MAX_PAIRED_PHONES;
use lectrice_link::{LinkError, LinkResult, PeerId, PeerRecord, PeerStore};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use super::KEY_BYTES;
use crate::fs_util::io_error;
use crate::hex;
use crate::platform::{create_private_dir, write_private_file};

const SERVICE: &str = "link_peers";
const PEERS_FILE: &str = "peers.json";

/// A paired phone and when it was paired and last connected (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedPhone {
    pub record: PeerRecord,
    pub paired_at: i64,
    pub last_seen_at: Option<i64>,
}

impl PairedPhone {
    fn recency(&self) -> i64 {
        self.last_seen_at.unwrap_or(self.paired_at)
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredPeer {
    peer_id: String,
    name: String,
    static_pub: String,
    paired_at: i64,
    last_seen_at: Option<i64>,
}

pub struct FsPeerStore {
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    phones: Mutex<Vec<PairedPhone>>,
    /// The file exists but couldn't be read: it is never overwritten, so the phones come back once it can be.
    unreadable: bool,
}

impl FsPeerStore {
    /// A missing file is no phones; a damaged one too (logged): the phones then pair again. A file that can't be
    /// read (permissions, a locked file) is also no phones for now, but nothing is saved over it.
    pub fn open(link_dir: impl Into<PathBuf>, clock: Arc<dyn Clock>) -> Self {
        let dir = link_dir.into();
        let (phones, unreadable) = match std::fs::read(dir.join(PEERS_FILE)) {
            Ok(bytes) => {
                let phones = parse(&bytes).unwrap_or_else(|| {
                    warn!(service = SERVICE, "Paired phones file is damaged; starting with none");
                    Vec::new()
                });
                (phones, false)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Vec::new(), false),
            Err(error) => {
                warn!(service = SERVICE, error = %error, "Cannot read the paired phones file; pairing is off until it can be read");
                (Vec::new(), true)
            }
        };
        Self { dir, clock, phones: Mutex::new(phones), unreadable }
    }

    /// Oldest pairing first.
    pub fn list(&self) -> Vec<PairedPhone> {
        let mut phones = self.lock().clone();
        phones.sort_by_key(|phone| phone.paired_at);
        phones
    }

    pub fn find_by_id(&self, peer_id: &str) -> Option<PairedPhone> {
        self.lock().iter().find(|phone| phone.record.peer_id.as_str() == peer_id).cloned()
    }

    /// Records that the phone connected now.
    pub fn touch(&self, peer_id: &PeerId) -> AppResult<()> {
        let now = self.now();
        self.change(|phones| {
            let found = phones.iter_mut().find(|phone| phone.record.peer_id == *peer_id);
            found.into_iter().for_each(|phone| phone.last_seen_at = Some(now));
        })
    }

    fn now(&self) -> i64 {
        self.clock.now().timestamp()
    }

    fn change(&self, edit: impl FnOnce(&mut Vec<PairedPhone>)) -> AppResult<()> {
        if self.unreadable {
            return Err(AppError::new(ErrorName::StorageFailed).with_detail("the paired phones file can't be read, so it isn't overwritten"));
        }
        let mut phones = self.lock();
        let mut next = phones.clone();
        edit(&mut next);
        self.save(&next)?;
        *phones = next;
        Ok(())
    }

    fn save(&self, phones: &[PairedPhone]) -> AppResult<()> {
        let stored: Vec<StoredPeer> = phones
            .iter()
            .map(|phone| StoredPeer {
                peer_id: phone.record.peer_id.to_string(),
                name: phone.record.name.clone(),
                static_pub: hex::encode(&phone.record.static_public),
                paired_at: phone.paired_at,
                last_seen_at: phone.last_seen_at,
            })
            .collect();
        let bytes = serde_json::to_vec_pretty(&stored)
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot encode the phones").with_source(error))?;
        let path = self.dir.join(PEERS_FILE);
        create_private_dir(&self.dir).map_err(|error| io_error(error, format!("cannot create {}", self.dir.display())))?;
        write_private_file(&path, &bytes).map_err(|error| io_error(error, format!("cannot write {}", path.display())))
    }

    fn lock(&self) -> MutexGuard<'_, Vec<PairedPhone>> {
        self.phones.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The peer id is derived from the key again, so an edited file can't name a phone after another key.
fn parse(bytes: &[u8]) -> Option<Vec<PairedPhone>> {
    let stored: Vec<StoredPeer> = serde_json::from_slice(bytes).ok()?;
    stored
        .into_iter()
        .map(|peer| {
            let key = hex::decode::<KEY_BYTES>(&peer.static_pub)?;
            Some(PairedPhone { record: PeerRecord::new(peer.name, key), paired_at: peer.paired_at, last_seen_at: peer.last_seen_at })
        })
        .collect()
}

impl PeerStore for FsPeerStore {
    fn find(&self, static_public: &[u8; KEY_BYTES]) -> LinkResult<Option<PeerRecord>> {
        Ok(self.lock().iter().find(|phone| phone.record.static_public == *static_public).map(|phone| phone.record.clone()))
    }

    fn put(&self, peer: PeerRecord) -> LinkResult<()> {
        let now = self.now();
        let peer_id = peer.peer_id.clone();
        let mut dropped = 0;
        self.change(|phones| {
            phones.retain(|phone| phone.record.static_public != peer.static_public);
            while phones.len() >= MAX_PAIRED_PHONES {
                let Some(oldest) = phones.iter().enumerate().min_by_key(|(_, phone)| phone.recency()).map(|(index, _)| index) else { break };
                phones.remove(oldest);
                dropped += 1;
            }
            phones.push(PairedPhone { record: peer, paired_at: now, last_seen_at: None });
        })
        .map_err(storage_error)?;
        info!(service = SERVICE, peer = peer_id.short(), dropped, "Paired phone saved");
        Ok(())
    }

    fn remove(&self, peer_id: &PeerId) -> LinkResult<bool> {
        let mut removed = false;
        self.change(|phones| {
            let before = phones.len();
            phones.retain(|phone| phone.record.peer_id != *peer_id);
            removed = phones.len() != before;
        })
        .map_err(storage_error)?;
        Ok(removed)
    }
}

/// The store's own error rides inside, so the shell can still answer its name (`StorageFull`).
fn storage_error(error: AppError) -> LinkError {
    LinkError::Io(io::Error::other(error))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};

    use lectrice_domain::Timestamp;

    use super::*;

    #[derive(Default)]
    struct StepClock(AtomicI64);

    impl Clock for StepClock {
        fn now(&self) -> Timestamp {
            Timestamp::from_timestamp(self.0.fetch_add(1, Ordering::SeqCst) + 1_700_000_000, 0).unwrap()
        }
    }

    fn phone(seed: u8) -> PeerRecord {
        PeerRecord::new(format!("Phone {seed}"), [seed; KEY_BYTES])
    }

    fn store(dir: &std::path::Path) -> FsPeerStore {
        FsPeerStore::open(dir, Arc::new(StepClock::default()))
    }

    #[test]
    fn phones_are_saved_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        let peers = store(root.path());
        peers.put(phone(1)).unwrap();
        peers.touch(&phone(1).peer_id).unwrap();

        let again = store(root.path());

        assert_eq!(again.find(&[1; KEY_BYTES]).unwrap(), Some(phone(1)));
        let listed = again.list();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].last_seen_at.unwrap() > listed[0].paired_at);
        assert_eq!(again.find_by_id(phone(1).peer_id.as_str()).unwrap().record, phone(1));
    }

    #[test]
    fn pairing_again_replaces_the_phone() {
        let root = tempfile::tempdir().unwrap();
        let peers = store(root.path());
        peers.put(phone(1)).unwrap();
        peers.put(PeerRecord::new("Renamed".into(), [1; KEY_BYTES])).unwrap();

        assert_eq!(peers.list().iter().map(|phone| phone.record.name.as_str()).collect::<Vec<_>>(), ["Renamed"]);
    }

    #[test]
    fn a_ninth_phone_drops_the_least_recently_seen() {
        let root = tempfile::tempdir().unwrap();
        let peers = store(root.path());
        for seed in 1..=8 {
            peers.put(phone(seed)).unwrap();
        }
        // Phone 1 was paired first but connected since; phone 2 is now the least recently seen.
        peers.touch(&phone(1).peer_id).unwrap();

        peers.put(phone(9)).unwrap();

        let kept: Vec<u8> = peers.list().iter().map(|phone| phone.record.static_public[0]).collect();
        assert_eq!(kept, [1, 3, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn remove_says_whether_the_phone_was_there() {
        let root = tempfile::tempdir().unwrap();
        let peers = store(root.path());
        peers.put(phone(1)).unwrap();

        assert!(peers.remove(&phone(1).peer_id).unwrap());
        assert!(!peers.remove(&phone(1).peer_id).unwrap());
        assert!(store(root.path()).list().is_empty());
    }

    #[test]
    fn a_damaged_file_means_no_phones() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(PEERS_FILE), b"[{\"oops\"").unwrap();

        assert!(store(root.path()).list().is_empty());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_saved_over() {
        let root = tempfile::tempdir().unwrap();
        // A folder in the file's place: reading it fails with something other than "not found".
        std::fs::create_dir(root.path().join(PEERS_FILE)).unwrap();
        let peers = store(root.path());

        let error = peers.put(phone(1)).unwrap_err();

        assert!(peers.list().is_empty());
        let LinkError::Io(io) = error else { panic!("expected the store's error inside an I/O error") };
        let inner = io.get_ref().and_then(|inner| inner.downcast_ref::<AppError>()).unwrap();
        assert_eq!(inner.primary(), ErrorName::StorageFailed);
        assert!(root.path().join(PEERS_FILE).is_dir());
    }

    #[test]
    fn the_file_is_written_whole() {
        let root = tempfile::tempdir().unwrap();
        let peers = store(root.path());
        peers.put(phone(1)).unwrap();

        let names: Vec<String> = std::fs::read_dir(root.path()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, [PEERS_FILE], "no temporary file left behind");
    }
}
