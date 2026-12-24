//! Where the file dialogs open. A dialog that isn't told opens in the process's own folder, which for an AppImage is its
//! read-only content. These folders are the user's own: they are neither logged nor told to the page.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::fs_util::{read_json, write_json};

const SERVICE: &str = "dialog_folders";
const FOLDERS_FILE: &str = "dialogs.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Backup,
    Audiobook,
    VoiceModel,
}

/// The user's folders as the system names them; one that it doesn't know is missing.
#[derive(Debug, Clone, Default)]
pub struct UserFolders {
    pub home: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    pub music: Option<PathBuf>,
    pub downloads: Option<PathBuf>,
}

impl UserFolders {
    /// The best one first.
    fn usual_for(&self, kind: FileKind) -> impl Iterator<Item = &PathBuf> {
        let best = match kind {
            FileKind::Backup => [&self.documents, &None],
            FileKind::Audiobook => [&self.music, &self.documents],
            FileKind::VoiceModel => [&self.downloads, &None],
        };
        best.into_iter().chain([&self.home]).flatten()
    }
}

/// The folder last used for each kind of file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LastFolders {
    backup: Option<PathBuf>,
    audiobook: Option<PathBuf>,
    voice_model: Option<PathBuf>,
}

impl LastFolders {
    fn of(&mut self, kind: FileKind) -> &mut Option<PathBuf> {
        match kind {
            FileKind::Backup => &mut self.backup,
            FileKind::Audiobook => &mut self.audiobook,
            FileKind::VoiceModel => &mut self.voice_model,
        }
    }
}

pub struct DialogFolders {
    path: PathBuf,
    usual: UserFolders,
    last: Mutex<LastFolders>,
}

impl DialogFolders {
    /// A missing or unreadable file means that nothing was picked yet.
    pub fn open(data_root: &Path, usual: UserFolders) -> Self {
        let path = data_root.join(FOLDERS_FILE);
        let last = read_json(&path).unwrap_or_default();
        Self { path, usual, last: Mutex::new(last) }
    }

    /// The last folder for this kind of file, else the usual one. Only one that is there: a stick can be gone, and Windows
    /// shows no dialog at all for a missing folder.
    pub fn start(&self, kind: FileKind) -> Option<PathBuf> {
        let last = self.lock().of(kind).clone();
        last.iter().chain(self.usual.usual_for(kind)).find(|folder| folder.is_dir()).cloned()
    }

    /// `picked`: a file or folder that was saved or opened just now. When it can't be kept, the next dialog opens in the usual folder
    /// after a restart.
    pub fn remember(&self, kind: FileKind, picked: &Path) {
        let Some(folder) = picked.parent() else { return };
        let mut last = self.lock();
        if last.of(kind).as_deref() == Some(folder) {
            return;
        }
        *last.of(kind) = Some(folder.to_path_buf());
        if let Err(error) = write_json(&self.path, &*last) {
            warn!(service = SERVICE, ?kind, error.name = error.primary().as_str(), "Cannot keep the folder of the last file dialog");
        }
    }

    fn lock(&self) -> MutexGuard<'_, LastFolders> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    const KINDS: [FileKind; 3] = [FileKind::Backup, FileKind::Audiobook, FileKind::VoiceModel];

    /// A home folder with these folders in it; the system names all of them, there or not.
    fn home_with(there: &[&str]) -> (TempDir, UserFolders) {
        let root = tempfile::tempdir().unwrap();
        there.iter().for_each(|name| fs::create_dir(root.path().join(name)).unwrap());
        let named = |name: &str| Some(root.path().join(name));
        let folders = UserFolders { home: Some(root.path().into()), documents: named("Documents"), music: named("Music"), downloads: named("Downloads") };
        (root, folders)
    }

    fn starts(folders: &DialogFolders, root: &TempDir) -> [String; 3] {
        KINDS.map(|kind| folders.start(kind).unwrap().strip_prefix(root.path()).unwrap().display().to_string())
    }

    #[test]
    fn a_dialog_opens_in_the_usual_folder_for_its_files() {
        for (there, expected) in [
            (&["Documents", "Music", "Downloads"][..], ["Documents", "Music", "Downloads"]),
            (&["Documents"], ["Documents", "Documents", ""]),
            (&[], ["", "", ""]),
        ] {
            let (root, usual) = home_with(there);
            assert_eq!(starts(&DialogFolders::open(root.path(), usual), &root), expected, "{there:?}");
        }
    }

    /// As in the AppImage on a system without `user-dirs.dirs`: no folder would mean the app's own.
    #[test]
    fn a_system_that_names_no_folders_still_has_a_home() {
        let root = tempfile::tempdir().unwrap();
        let folders = DialogFolders::open(root.path(), UserFolders { home: Some(root.path().into()), ..UserFolders::default() });
        assert_eq!(starts(&folders, &root), ["", "", ""]);
    }

    #[test]
    fn the_last_folder_of_each_kind_is_kept_over_a_restart_and_forgotten_when_it_is_gone() {
        let (root, usual) = home_with(&["Documents", "Music", "Downloads", "stick", "shelf"]);
        let folders = DialogFolders::open(root.path(), usual.clone());
        folders.remember(FileKind::Backup, &root.path().join("stick/backup.json"));
        folders.remember(FileKind::Audiobook, &root.path().join("shelf/book.m4b"));

        let later = DialogFolders::open(root.path(), usual);
        assert_eq!(starts(&later, &root), ["stick", "shelf", "Downloads"]);

        fs::remove_dir(root.path().join("stick")).unwrap();
        assert_eq!(starts(&later, &root), ["Documents", "shelf", "Downloads"]);
    }

    #[test]
    fn a_damaged_file_means_the_usual_folders() {
        for content in ["{oops", r#"{"backup":7}"#, "{}"] {
            let (root, usual) = home_with(&["Documents", "Music", "Downloads"]);
            fs::write(root.path().join(FOLDERS_FILE), content).unwrap();
            assert_eq!(starts(&DialogFolders::open(root.path(), usual), &root), ["Documents", "Music", "Downloads"], "{content}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_kept_still_counts_until_the_end() {
        let (root, usual) = home_with(&["Documents", "stick"]);
        let folders = DialogFolders::open(&root.path().join("no-data-folder"), usual);
        folders.remember(FileKind::Backup, &root.path().join("stick/backup.json"));
        assert_eq!(folders.start(FileKind::Backup).unwrap(), root.path().join("stick"));
    }
}
