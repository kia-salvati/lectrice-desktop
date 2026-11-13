use std::path::{Path, PathBuf};

use lectrice_domain::{AppError, AppResult, ErrorName};

use crate::platform::create_private_dir;

const LIBRARY_DIR: &str = "library";
const MODELS_DIR: &str = "models";
const CACHE_DIR: &str = "cache";
const LINK_DIR: &str = "link";

/// The app's own folders as the OS names them (from Tauri's path API: `app_local_data_dir`, `app_cache_dir`,
/// `app_log_dir`), already per user and per app identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseDirs {
    pub local_data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
}

/// Where everything goes. `library` is the core's data folder, `cache` the core's cache folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopFolders {
    /// The app's own data folder, above `library`, `models` and `link` (the webview keeps its storage there too).
    pub data_root: PathBuf,
    pub library: PathBuf,
    pub models: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
    /// The phone helper's key, paired phones and settings; created (user-only) when first needed.
    pub link: PathBuf,
}

impl DesktopFolders {
    /// Windows gives the same folder for local data and cache, so the cache gets its own subfolder there; Linux
    /// (XDG) gives two folders.
    pub fn layout(base: &BaseDirs) -> Self {
        let cache = if base.cache == base.local_data { base.cache.join(CACHE_DIR) } else { base.cache.clone() };
        Self {
            data_root: base.local_data.clone(),
            library: base.local_data.join(LIBRARY_DIR),
            models: base.local_data.join(MODELS_DIR),
            cache,
            logs: base.logs.clone(),
            link: base.local_data.join(LINK_DIR),
        }
    }

    /// Creates the folders and makes them the user's only (0700 on Linux, also for folders an older version made):
    /// the books, their cleaned text, the audio and the logs are nobody else's to read, even where home folders are
    /// open to other users (security review S11). On Windows the folders are under the user's own `%LOCALAPPDATA%`.
    pub fn create_all(&self) -> AppResult<()> {
        [&self.data_root, &self.library, &self.models, &self.cache, &self.logs].into_iter().try_for_each(|folder| create(folder))
    }
}

fn create(folder: &Path) -> AppResult<()> {
    create_private_dir(folder)
        .map_err(|error| AppError::new(ErrorName::StorageFailed).with_detail(format!("cannot create {}", folder.display())).with_source(error))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn base(local_data: &str, cache: &str, logs: &str) -> BaseDirs {
        BaseDirs { local_data: local_data.into(), cache: cache.into(), logs: logs.into() }
    }

    #[test]
    fn separate_cache_folder_is_used_as_it_is() {
        let folders = DesktopFolders::layout(&base("/data/app", "/cache/app", "/data/app/logs"));

        assert_eq!(folders.library, Path::new("/data/app/library"));
        assert_eq!(folders.models, Path::new("/data/app/models"));
        assert_eq!(folders.cache, Path::new("/cache/app"));
        assert_eq!(folders.logs, Path::new("/data/app/logs"));
        assert_eq!(folders.link, Path::new("/data/app/link"));
    }

    #[test]
    fn cache_that_is_the_data_folder_gets_its_own_subfolder() {
        let folders = DesktopFolders::layout(&base(r"C:\Users\a\AppData\Local\app", r"C:\Users\a\AppData\Local\app", r"C:\logs"));

        assert_eq!(folders.cache, Path::new(r"C:\Users\a\AppData\Local\app").join(CACHE_DIR));
        assert_ne!(folders.cache, folders.library);
    }

    #[test]
    fn create_all_makes_every_folder() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("app");
        let folders = DesktopFolders::layout(&BaseDirs { local_data: shared.clone(), cache: shared.clone(), logs: shared.join("logs") });

        folders.create_all().unwrap();

        for folder in [&folders.library, &folders.models, &folders.cache, &folders.logs] {
            assert!(folder.is_dir(), "{} missing", folder.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_folders_are_the_users_only_also_when_they_existed_before() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let folders = DesktopFolders::layout(&BaseDirs { local_data: data.clone(), cache: root.path().join("cache"), logs: data.join("logs") });
        // As an older version left them.
        fs::create_dir_all(&folders.library).unwrap();
        for open in [&data, &folders.library] {
            fs::set_permissions(open, fs::Permissions::from_mode(0o755)).unwrap();
        }

        folders.create_all().unwrap();

        for folder in [&folders.data_root, &folders.library, &folders.models, &folders.cache, &folders.logs] {
            assert_eq!(fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700, "{}", folder.display());
        }
    }

    #[test]
    fn create_all_reports_storage_failed() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        fs::write(&file, b"").unwrap();
        let folders = DesktopFolders::layout(&base(file.to_str().unwrap(), file.to_str().unwrap(), file.to_str().unwrap()));

        assert_eq!(folders.create_all().unwrap_err().primary(), ErrorName::StorageFailed);
    }
}
