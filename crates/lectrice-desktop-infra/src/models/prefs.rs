//! The voice-model choices that outlive a restart: which bundle is active, and whether the user chose "Not now".

use std::path::PathBuf;
use std::sync::Mutex;

use lectrice_domain::AppResult;
use serde::{Deserialize, Serialize};

use crate::fs_util::{read_json, write_json};

const PREFS_FILE: &str = "prefs.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelPrefs {
    pub active_bundle: Option<String>,
    pub setup_dismissed: bool,
    /// Runs in a row that ended while a voice engine was loading (killed for memory, or an abort inside the engine).
    pub interrupted_loads: u32,
}

pub struct PrefsStore {
    path: PathBuf,
    current: Mutex<ModelPrefs>,
}

impl PrefsStore {
    /// A missing or unreadable file starts from the defaults (no active bundle, setup not dismissed).
    pub fn open(models_dir: impl Into<PathBuf>) -> Self {
        let path = models_dir.into().join(PREFS_FILE);
        let current = read_json(&path).unwrap_or_default();
        Self { path, current: Mutex::new(current) }
    }

    pub fn get(&self) -> ModelPrefs {
        self.lock().clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut ModelPrefs)) -> AppResult<ModelPrefs> {
        let mut current = self.lock();
        let mut next = current.clone();
        change(&mut next);
        write_json(&self.path, &next)?;
        *current = next.clone();
        Ok(next)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ModelPrefs> {
        self.current.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_saved_and_read_back() {
        let root = tempfile::tempdir().unwrap();

        PrefsStore::open(root.path()).update(|prefs| prefs.active_bundle = Some("a".into())).unwrap();

        assert_eq!(PrefsStore::open(root.path()).get(), ModelPrefs { active_bundle: Some("a".into()), ..ModelPrefs::default() });
    }

    #[test]
    fn a_damaged_file_starts_from_the_defaults() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(PREFS_FILE), b"{oops").unwrap();

        assert_eq!(PrefsStore::open(root.path()).get(), ModelPrefs::default());
    }
}
