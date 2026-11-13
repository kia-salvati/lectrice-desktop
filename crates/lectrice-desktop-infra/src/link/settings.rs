//! The phone helper's settings (`<data>/link/settings.json`), kept apart from the voice-model prefs. Off by default;
//! `allowed_networks` are the networks the user turned the helper on for (security review S5).

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use lectrice_domain::AppResult;
use lectrice_link::limits::DEFAULT_PORT;
use serde::{Deserialize, Serialize};

use crate::models::store::{io_error, read_json, write_json};
use crate::platform::create_private_dir;

const SETTINGS_FILE: &str = "settings.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HelperSettings {
    pub phone_helper_enabled: bool,
    /// `None`: the OS host name.
    pub computer_name: Option<String>,
    pub port: u16,
    pub download_voices_for_phone: bool,
    pub allowed_networks: Vec<String>,
    /// Windows asks about the firewall the first time the app listens; the notice explains it before then.
    pub listened_before: bool,
}

impl Default for HelperSettings {
    fn default() -> Self {
        Self {
            phone_helper_enabled: false,
            computer_name: None,
            port: DEFAULT_PORT,
            download_voices_for_phone: false,
            allowed_networks: Vec::new(),
            listened_before: false,
        }
    }
}

pub struct HelperSettingsStore {
    dir: PathBuf,
    current: Mutex<HelperSettings>,
}

impl HelperSettingsStore {
    /// A missing or unreadable file starts from the defaults (helper off).
    pub fn open(link_dir: impl Into<PathBuf>) -> Self {
        let dir = link_dir.into();
        let current = read_json(&dir.join(SETTINGS_FILE)).unwrap_or_default();
        Self { dir, current: Mutex::new(current) }
    }

    pub fn get(&self) -> HelperSettings {
        self.lock().clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut HelperSettings)) -> AppResult<HelperSettings> {
        let mut current = self.lock();
        let mut next = current.clone();
        change(&mut next);
        if next != *current {
            create_private_dir(&self.dir).map_err(|error| io_error(error, format!("cannot create {}", self.dir.display())))?;
            write_json(&self.dir.join(SETTINGS_FILE), &next)?;
            *current = next.clone();
        }
        Ok(next)
    }

    fn lock(&self) -> MutexGuard<'_, HelperSettings> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_on_the_default_port() {
        let root = tempfile::tempdir().unwrap();

        let settings = HelperSettingsStore::open(root.path()).get();

        assert!(!settings.phone_helper_enabled && !settings.download_voices_for_phone);
        assert_eq!(settings.port, DEFAULT_PORT);
    }

    #[test]
    fn changes_are_saved_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        HelperSettingsStore::open(root.path().join("link"))
            .update(|settings| {
                settings.phone_helper_enabled = true;
                settings.allowed_networks.push("gw-02:1a:2b:3c:4d:5e".into());
            })
            .unwrap();

        let again = HelperSettingsStore::open(root.path().join("link")).get();

        assert!(again.phone_helper_enabled);
        assert_eq!(again.allowed_networks, ["gw-02:1a:2b:3c:4d:5e"]);
    }

    #[test]
    fn a_damaged_file_starts_from_the_defaults() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(SETTINGS_FILE), b"{oops").unwrap();

        assert_eq!(HelperSettingsStore::open(root.path()).get(), HelperSettings::default());
    }
}
