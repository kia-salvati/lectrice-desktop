//! This computer's X25519 static key (`<data>/link/identity.key`): created on the first helper start, readable by
//! the user only (desktop phone-helper spec §4). Phones pin its public key, so it must survive restarts. On Linux the
//! file is 0600 in a 0700 folder; on Windows it is also wrapped with the user's DPAPI key (`platform::seal_key`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_link::StaticKeys;
use tracing::{info, warn};

use crate::models::store::io_error;
use crate::platform::{create_private_dir, make_private_file, open_key, seal_key, write_private_file};

const SERVICE: &str = "link_identity";
const IDENTITY_FILE: &str = "identity.key";
/// An X25519 private key.
const KEY_BYTES: usize = 32;

pub struct FsIdentityStore {
    dir: PathBuf,
}

impl FsIdentityStore {
    pub fn new(link_dir: impl Into<PathBuf>) -> Self {
        Self { dir: link_dir.into() }
    }

    /// The stored key, or a new one saved first. A damaged file is replaced: the phones then have to pair again,
    /// which is all a lost key can mean.
    pub fn load_or_create(&self) -> AppResult<StaticKeys> {
        let path = self.dir.join(IDENTITY_FILE);
        match fs::read(&path) {
            Ok(bytes) => match open_key::<KEY_BYTES>(&bytes) {
                Some(opened) => {
                    self.tighten(&path, &opened.private, opened.sealed);
                    return Ok(StaticKeys::from_private(opened.private));
                }
                None => warn!(service = SERVICE, bytes = bytes.len(), "Identity key file is damaged; making a new key"),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(error, format!("cannot read {}", path.display()))),
        }
        let keys = StaticKeys::generate().map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot make a key pair").with_source(error))?;
        self.write(&path, keys.private())?;
        info!(service = SERVICE, peer = keys.peer_id().short(), "Identity key created");
        Ok(keys)
    }

    fn write(&self, path: &Path, private: &[u8; KEY_BYTES]) -> AppResult<()> {
        create_private_dir(&self.dir).map_err(|error| io_error(error, format!("cannot create {}", self.dir.display())))?;
        write_private_file(path, &seal_key(private)).map_err(|error| io_error(error, format!("cannot write {}", path.display())))
    }

    /// A key file from an older version (or one copied into place) gets today's protection: the folder and the file
    /// the user's only, and the key in the form `seal_key` writes. A failure is logged; the key still works.
    fn tighten(&self, path: &Path, private: &[u8; KEY_BYTES], sealed: bool) {
        let tightened = if sealed {
            create_private_dir(&self.dir).and_then(|()| make_private_file(path)).map_err(|error| io_error(error, "cannot make the key file private".into()))
        } else {
            self.write(path, private)
        };
        if let Err(error) = tightened {
            warn!(service = SERVICE, error = %error, "Cannot tighten the identity key file");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_created_once_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        let store = FsIdentityStore::new(root.path().join("link"));

        let first = store.load_or_create().unwrap();
        let again = FsIdentityStore::new(root.path().join("link")).load_or_create().unwrap();

        assert_eq!(first, again);
        assert_eq!(stored_key(&root.path().join("link")), *first.private());
    }

    #[test]
    fn a_damaged_key_is_replaced() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(IDENTITY_FILE), b"short").unwrap();

        let keys = FsIdentityStore::new(root.path()).load_or_create().unwrap();

        assert_eq!(stored_key(root.path()), *keys.private());
    }

    fn stored_key(dir: &Path) -> [u8; KEY_BYTES] {
        open_key::<KEY_BYTES>(&fs::read(dir.join(IDENTITY_FILE)).unwrap()).unwrap().private
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_left_open_to_others_is_closed_on_load() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("link");
        let keys = FsIdentityStore::new(&dir).load_or_create().unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(dir.join(IDENTITY_FILE), fs::Permissions::from_mode(0o644)).unwrap();

        let again = FsIdentityStore::new(&dir).load_or_create().unwrap();

        assert_eq!(again, keys);
        assert_eq!(fs::metadata(dir.join(IDENTITY_FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[cfg(windows)]
    #[test]
    fn a_plain_key_from_an_older_version_is_kept_and_wrapped() {
        let root = tempfile::tempdir().unwrap();
        let plain = [9u8; KEY_BYTES];
        fs::write(root.path().join(IDENTITY_FILE), plain).unwrap();

        let keys = FsIdentityStore::new(root.path()).load_or_create().unwrap();

        assert_eq!(*keys.private(), plain);
        let stored = fs::read(root.path().join(IDENTITY_FILE)).unwrap();
        assert_ne!(stored, plain, "the key is no longer stored as it is");
        assert_eq!(stored_key(root.path()), plain);
    }
}
