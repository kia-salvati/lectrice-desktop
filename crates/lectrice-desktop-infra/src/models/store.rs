//! The models folder: `<id>/` installed bundles (with `installed.json`, written last: the "installed" marker),
//! `<id>.download/archive.part` partial downloads, `<id>.unpack/` and `<id>.old/` while an install swaps folders.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lectrice_domain::AppResult;
use serde::{Deserialize, Serialize};
use tracing::warn;

use super::manifest::{Bundle, Manifest, ModelVariant};
use crate::fs_util::{io_error, os_error_code, read_json, retry_while_in_use, write_json};

const SERVICE: &str = "model_store";

const INSTALLED_FILE: &str = "installed.json";
const DOWNLOAD_SUFFIX: &str = ".download";
const UNPACK_SUFFIX: &str = ".unpack";
const OLD_SUFFIX: &str = ".old";
const PART_FILE: &str = "archive.part";
/// Beside a partial download: the address it comes from.
const PART_URL_FILE: &str = "url.json";
/// How long an install waits for another program (a virus scanner reading the files just written) to let go of them.
const IN_USE_WAIT: Duration = Duration::from_secs(30);
/// The same for what is thrown away: nobody waits long for that, and the next start removes leftovers too.
const LEFTOVER_WAIT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallSource {
    Download,
    Import,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRecord {
    pub bundle_id: String,
    pub variant: ModelVariant,
    pub source: InstallSource,
    pub installed_at_unix: u64,
}

pub struct BundleStore {
    root: PathBuf,
}

impl BundleStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder the engine loads.
    pub fn bundle_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    pub fn part_path(&self, id: &str) -> PathBuf {
        self.download_dir(id).join(PART_FILE)
    }

    fn download_dir(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}{DOWNLOAD_SUFFIX}"))
    }

    fn unpack_dir(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}{UNPACK_SUFFIX}"))
    }

    fn old_dir(&self, id: &str) -> PathBuf {
        self.root.join(format!("{id}{OLD_SUFFIX}"))
    }

    pub fn installed(&self, bundle: &Bundle) -> Option<InstalledRecord> {
        read_json::<InstalledRecord>(&self.bundle_dir(&bundle.id).join(INSTALLED_FILE)).ok().filter(|record| record.bundle_id == bundle.id)
    }

    pub fn partial_bytes(&self, id: &str) -> u64 {
        fs::metadata(self.part_path(id)).map_or(0, |metadata| metadata.len())
    }

    /// The folder of a partial download. A new one notes its address, so a version that loads the archive from another place
    /// doesn't go on with it: what came from the old one may be the start of another file.
    pub fn begin_download(&self, id: &str, url: &str) -> AppResult<()> {
        let dir = self.download_dir(id);
        fs::create_dir_all(&dir).map_err(|error| io_error(error, format!("cannot create {}", dir.display())))?;
        if self.partial_bytes(id) == 0 { write_json(&dir.join(PART_URL_FILE), &url) } else { Ok(()) }
    }

    fn can_go_on(&self, bundle: &Bundle) -> bool {
        let noted = read_json::<String>(&self.download_dir(&bundle.id).join(PART_URL_FILE)).ok();
        let from = noted.or_else(|| bundle.previous_url.clone());
        bundle.url.is_some() && (from.is_none() || from == bundle.url)
    }

    /// What a crash during an install or a delete left behind, the archive of an installed bundle, and partial downloads
    /// from an address that isn't used any more; other partial downloads are kept, so they can resume. Returns how many
    /// folders were removed; one that can't be removed waits for the next start.
    pub fn clean_up(&self, manifest: &Manifest) -> usize {
        let mut removed = 0;
        for bundle in &manifest.bundles {
            let mut leftovers = vec![self.unpack_dir(&bundle.id), self.old_dir(&bundle.id)];
            if self.installed(bundle).is_none() {
                leftovers.push(self.bundle_dir(&bundle.id));
            }
            let archive_of_installed = self.installed(bundle).is_some() && self.partial_bytes(&bundle.id) == bundle.archive_bytes;
            if archive_of_installed || !self.can_go_on(bundle) {
                leftovers.push(self.download_dir(&bundle.id));
            }
            removed += leftovers.iter().filter(|leftover| remove_leftover(leftover, Duration::ZERO)).count();
        }
        removed
    }

    /// An empty folder to unpack into.
    pub fn begin_unpack(&self, id: &str) -> AppResult<PathBuf> {
        let dir = self.unpack_dir(id);
        remove_dir_if_present(&dir, IN_USE_WAIT)?;
        fs::create_dir_all(&dir).map_err(|error| io_error(error, format!("cannot create {}", dir.display())))?;
        Ok(dir)
    }

    pub fn discard_unpack(&self, id: &str) -> AppResult<()> {
        remove_dir_if_present(&self.unpack_dir(id), LEFTOVER_WAIT).map(drop)
    }

    /// Moves the unpacked folder into place (an older copy of the bundle is replaced), then writes `installed.json`.
    /// When the move fails, the older copy is back where it was.
    pub fn commit(&self, bundle: &Bundle, source: InstallSource) -> AppResult<InstalledRecord> {
        let target = self.bundle_dir(&bundle.id);
        let old = self.old_dir(&bundle.id);
        remove_dir_if_present(&old, IN_USE_WAIT)?;
        let replaces = target.exists();
        if replaces {
            rename(&target, &old)?;
        }
        if let Err(error) = rename(&self.unpack_dir(&bundle.id), &target) {
            if replaces && let Err(restore) = rename(&old, &target) {
                warn!(service = SERVICE, bundle_id = %bundle.id, error = %restore, "Cannot put the older copy of the model back");
            }
            return Err(error);
        }
        let record = InstalledRecord { bundle_id: bundle.id.clone(), variant: bundle.variant, source, installed_at_unix: unix_now() };
        write_json(&target.join(INSTALLED_FILE), &record)?;
        remove_leftover(&old, LEFTOVER_WAIT);
        Ok(record)
    }

    pub fn delete_download(&self, id: &str) -> AppResult<()> {
        remove_dir_if_present(&self.download_dir(id), LEFTOVER_WAIT).map(drop)
    }

    /// The archive of a bundle that is installed now: it isn't needed any more, so it may stay until the next start.
    pub fn discard_download(&self, id: &str) {
        remove_leftover(&self.download_dir(id), LEFTOVER_WAIT);
    }

    /// The marker goes first, so a half-deleted folder is never taken for an installed bundle.
    pub fn delete(&self, id: &str) -> AppResult<()> {
        let dir = self.bundle_dir(id);
        remove_file_if_present(&dir.join(INSTALLED_FILE), IN_USE_WAIT)?;
        remove_dir_if_present(&dir, IN_USE_WAIT).map(drop)
    }
}

fn rename(from: &Path, to: &Path) -> AppResult<()> {
    retry_while_in_use("move", IN_USE_WAIT, || fs::rename(from, to))
        .map_err(|error| io_error(error, format!("cannot move {} to {}", from.display(), to.display())))
}

/// Whether it was there and is gone; a failure is only logged.
fn remove_leftover(dir: &Path, wait: Duration) -> bool {
    remove_dir_if_present(dir, wait).unwrap_or_else(|error| {
        warn!(service = SERVICE, os_error = os_error_code(&error), error = %error, "A leftover model folder stays until the next start");
        false
    })
}

fn remove_dir_if_present(dir: &Path, wait: Duration) -> AppResult<bool> {
    match retry_while_in_use("remove folder", wait, || fs::remove_dir_all(dir)) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io_error(error, format!("cannot remove {}", dir.display()))),
    }
}

fn remove_file_if_present(file: &Path, wait: Duration) -> AppResult<()> {
    match retry_while_in_use("remove file", wait, || fs::remove_file(file)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(io_error(error, format!("cannot remove {}", file.display()))),
        _ => Ok(()),
    }
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::test_fixtures::fake_manifest;

    fn store(root: &tempfile::TempDir) -> BundleStore {
        BundleStore::new(root.path())
    }

    fn unpacked(store: &BundleStore, id: &str, marker: &str) {
        let dir = store.begin_unpack(id).unwrap();
        fs::write(dir.join("marker"), marker).unwrap();
    }

    #[test]
    fn a_committed_bundle_is_installed_and_replaces_the_older_copy() {
        let root = tempfile::tempdir().unwrap();
        let store = store(&root);
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];

        unpacked(&store, &bundle.id, "first");
        store.commit(bundle, InstallSource::Download).unwrap();
        unpacked(&store, &bundle.id, "second");
        let record = store.commit(bundle, InstallSource::Import).unwrap();

        assert_eq!(store.installed(bundle), Some(record));
        assert_eq!(fs::read_to_string(store.bundle_dir(&bundle.id).join("marker")).unwrap(), "second");
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1, "no .unpack or .old left");
    }

    #[test]
    fn clean_up_removes_unfinished_installs_and_keeps_partial_downloads() {
        let root = tempfile::tempdir().unwrap();
        let store = store(&root);
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        unpacked(&store, &bundle.id, "half");
        fs::create_dir_all(store.bundle_dir(&bundle.id)).unwrap();
        fs::create_dir_all(store.download_dir(&bundle.id)).unwrap();
        fs::write(store.part_path(&bundle.id), b"12345").unwrap();

        assert_eq!(store.clean_up(&manifest), 2);

        assert!(!store.bundle_dir(&bundle.id).exists() && !store.unpack_dir(&bundle.id).exists());
        assert_eq!(store.partial_bytes(&bundle.id), 5);
    }

    #[test]
    fn a_failed_swap_keeps_the_older_copy() {
        let root = tempfile::tempdir().unwrap();
        let store = store(&root);
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        unpacked(&store, &bundle.id, "first");
        let record = store.commit(bundle, InstallSource::Download).unwrap();

        // Nothing was unpacked, so there is nothing to move into place.
        store.commit(bundle, InstallSource::Download).unwrap_err();

        assert_eq!(store.installed(bundle), Some(record));
        assert_eq!(fs::read_to_string(store.bundle_dir(&bundle.id).join("marker")).unwrap(), "first");
    }

    #[test]
    fn clean_up_removes_the_archive_of_an_installed_bundle() {
        let root = tempfile::tempdir().unwrap();
        let store = store(&root);
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        unpacked(&store, &bundle.id, "x");
        store.commit(bundle, InstallSource::Download).unwrap();
        fs::create_dir_all(store.download_dir(&bundle.id)).unwrap();
        fs::write(store.part_path(&bundle.id), vec![0; usize::try_from(bundle.archive_bytes).unwrap()]).unwrap();

        assert_eq!(store.clean_up(&manifest), 1);

        assert_eq!(store.partial_bytes(&bundle.id), 0);
        assert!(store.installed(bundle).is_some());
    }

    #[test]
    fn a_partial_download_is_kept_only_while_its_address_is_the_same() {
        const HERE: &str = "https://models.invalid/here";
        const BEFORE: &str = "https://models.invalid/before";
        let kept_after_start = |noted: Option<&str>, url: Option<&str>, previous: Option<&str>| {
            let root = tempfile::tempdir().unwrap();
            let store = store(&root);
            let mut manifest = fake_manifest();
            manifest.bundles[0].url = url.map(str::to_string);
            manifest.bundles[0].previous_url = previous.map(str::to_string);
            let id = manifest.bundles[0].id.clone();
            match noted {
                Some(noted) => store.begin_download(&id, noted).unwrap(),
                None => fs::create_dir_all(store.download_dir(&id)).unwrap(),
            }
            fs::write(store.part_path(&id), b"12345").unwrap();
            store.clean_up(&manifest);
            store.partial_bytes(&id) == 5
        };

        assert!(kept_after_start(None, Some(HERE), None), "from a version that noted nothing, and the address is the old one");
        assert!(!kept_after_start(None, Some(HERE), Some(BEFORE)), "from a version that noted nothing, and the address is new");
        assert!(kept_after_start(Some(HERE), Some(HERE), Some(BEFORE)));
        assert!(!kept_after_start(Some(BEFORE), Some(HERE), None));
        assert!(!kept_after_start(Some(HERE), None, None), "can't be downloaded any more");
    }

    #[test]
    fn delete_removes_the_marker_and_the_folder() {
        let root = tempfile::tempdir().unwrap();
        let store = store(&root);
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        unpacked(&store, &bundle.id, "x");
        store.commit(bundle, InstallSource::Download).unwrap();

        store.delete(&bundle.id).unwrap();

        assert!(store.installed(bundle).is_none());
        assert!(!store.bundle_dir(&bundle.id).exists());
    }
}
