//! The theme the user picked, kept by the shell too: the page's own copy can only be read once the page runs, and the
//! window needs it before that.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use lectrice_domain::AppResult;
use serde::{Deserialize, Serialize};

use crate::fs_util::{read_json, write_json};

const WINDOW_FILE: &str = "window.json";

/// The page's three choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct WindowPrefs {
    theme: ThemeChoice,
}

pub struct ThemeStore {
    path: PathBuf,
    current: Mutex<ThemeChoice>,
}

impl ThemeStore {
    /// A missing or unreadable file means the system's theme.
    pub fn open(data_root: &Path) -> Self {
        let path = data_root.join(WINDOW_FILE);
        let prefs: WindowPrefs = read_json(&path).unwrap_or_default();
        Self { path, current: Mutex::new(prefs.theme) }
    }

    pub fn get(&self) -> ThemeChoice {
        *self.lock()
    }

    /// False when it was the choice already.
    pub fn set(&self, theme: ThemeChoice) -> AppResult<bool> {
        let mut current = self.lock();
        if *current == theme {
            return Ok(false);
        }
        write_json(&self.path, &WindowPrefs { theme })?;
        *current = theme;
        Ok(true)
    }

    fn lock(&self) -> MutexGuard<'_, ThemeChoice> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_there_at_the_next_start() {
        let root = tempfile::tempdir().unwrap();
        let store = ThemeStore::open(root.path());
        assert_eq!(store.get(), ThemeChoice::System);

        assert!(store.set(ThemeChoice::Dark).unwrap());
        assert!(!store.set(ThemeChoice::Dark).unwrap(), "nothing to write");

        assert_eq!(ThemeStore::open(root.path()).get(), ThemeChoice::Dark);
    }

    #[test]
    fn a_damaged_file_means_the_systems_theme() {
        let root = tempfile::tempdir().unwrap();
        for content in ["{oops", r#"{"theme":"purple"}"#, "{}"] {
            std::fs::write(root.path().join(WINDOW_FILE), content).unwrap();
            assert_eq!(ThemeStore::open(root.path()).get(), ThemeChoice::System, "{content}");
        }
    }
}
