use std::path::Path;

use lectrice_domain::{AppError, AppResult, ErrorName};

/// Free space for the current user on the drive that holds `path`.
pub trait FreeSpace: Send + Sync {
    fn available_bytes(&self, path: &Path) -> AppResult<u64>;
}

/// `statvfs` on Linux, `GetDiskFreeSpaceExW` on Windows (through `fs4`).
pub struct DiskFreeSpace;

impl FreeSpace for DiskFreeSpace {
    fn available_bytes(&self, path: &Path) -> AppResult<u64> {
        fs4::available_space(path).map_err(|error| {
            AppError::new(ErrorName::StorageFailed).with_detail(format!("cannot measure the free space at {}", path.display())).with_source(error)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_an_existing_folder() {
        let root = tempfile::tempdir().unwrap();

        assert!(DiskFreeSpace.available_bytes(root.path()).unwrap() > 0);
    }
}
