//! Moves a finished export out of the app's storage to where the user picked ("Save as…").

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lectrice_domain::AppResult;

use crate::models::store::io_error;
use crate::platform::make_private_file;

/// Added to the target's name while a copy to another disk is under way, so a half-written file never has the name.
const PARTIAL_SUFFIX: &str = ".part";

/// How the file got there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    Renamed,
    /// Another disk: copied, then the original deleted.
    Copied,
}

/// Moves `from` to `to`, replacing a file already at `to` (the save dialog asked about that). A rename on the same disk;
/// across disks a copy next to the target, renamed into place, then the original deleted. On failure `from` is kept.
/// Errors are `StorageFull` or `StorageFailed`; their details name no path (a user's path can carry a book title).
///
/// The file is made the user's only first (0600 on Linux; a rename and a copy both keep that), so a book saved into a
/// folder other users can open, like a shared `~/Music`, isn't theirs to read unless the user says so (security
/// review S11).
pub fn move_file(from: &Path, to: &Path) -> AppResult<Moved> {
    make_private_file(from).map_err(|error| io_error(error, "cannot make the export file private".into()))?;
    match fs::rename(from, to) {
        Ok(()) => Ok(Moved::Renamed),
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => copy_then_delete(from, to).map(|()| Moved::Copied),
        Err(error) => Err(io_error(error, "cannot move the export file".into())),
    }
}

fn copy_then_delete(from: &Path, to: &Path) -> AppResult<()> {
    let partial = partial_path(to);
    let copied = fs::copy(from, &partial).and_then(|_| fs::rename(&partial, to));
    if let Err(error) = copied {
        let _ = fs::remove_file(&partial);
        return Err(io_error(error, "cannot copy the export file to the other disk".into()));
    }
    fs::remove_file(from).map_err(|error| io_error(error, "the export file was copied but the original can't be deleted".into()))
}

fn partial_path(to: &Path) -> PathBuf {
    let mut name = to.file_name().map(OsString::from).unwrap_or_default();
    name.push(PARTIAL_SUFFIX);
    to.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use lectrice_domain::ErrorName;

    use super::*;

    const AUDIO: &[u8] = b"not really audio";

    fn source(folder: &Path) -> PathBuf {
        let path = folder.join("export.m4b");
        fs::write(&path, AUDIO).unwrap();
        path
    }

    #[test]
    fn on_the_same_disk_the_file_is_renamed() {
        let root = tempfile::tempdir().unwrap();
        let from = source(root.path());
        let to = root.path().join("Book - Heart.m4b");

        assert_eq!(move_file(&from, &to).unwrap(), Moved::Renamed);

        assert_eq!(fs::read(&to).unwrap(), AUDIO);
        assert!(!from.exists());
    }

    #[test]
    fn a_file_already_at_the_target_is_replaced() {
        let root = tempfile::tempdir().unwrap();
        let from = source(root.path());
        let to = root.path().join("Book - Heart.m4b");
        fs::write(&to, b"an older export").unwrap();

        move_file(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), AUDIO);
    }

    /// The other-disk path, called directly: a test can't count on two file systems.
    #[test]
    fn across_disks_the_file_is_copied_and_the_original_deleted() {
        let app = tempfile::tempdir().unwrap();
        let music = tempfile::tempdir().unwrap();
        let from = source(app.path());
        let to = music.path().join("Book - Heart.m4b");
        fs::write(&to, b"an older export").unwrap();

        copy_then_delete(&from, &to).unwrap();

        assert_eq!(fs::read(&to).unwrap(), AUDIO);
        assert!(!from.exists());
        assert_eq!(fs::read_dir(music.path()).unwrap().count(), 1, "no partial file left");
    }

    #[test]
    fn a_failed_copy_keeps_the_original_and_leaves_nothing_behind() {
        let app = tempfile::tempdir().unwrap();
        let from = source(app.path());
        let to = app.path().join("no-such-folder").join("Book - Heart.m4b");

        let error = copy_then_delete(&from, &to).unwrap_err();

        assert_eq!(error.primary(), ErrorName::StorageFailed);
        assert_eq!(fs::read(&from).unwrap(), AUDIO);
    }

    #[test]
    fn a_missing_target_folder_is_refused_and_the_file_kept() {
        let root = tempfile::tempdir().unwrap();
        let from = source(root.path());

        let error = move_file(&from, &root.path().join("gone").join("Book.m4b")).unwrap_err();

        assert_eq!(error.primary(), ErrorName::StorageFailed);
        assert!(error.detail().is_some_and(|detail| !detail.contains("Book")), "no path in the detail");
        assert!(from.exists());
    }
}
