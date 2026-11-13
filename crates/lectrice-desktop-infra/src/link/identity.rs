//! This computer's X25519 static key (`<data>/link/identity.key`): created on the first helper start, readable by
//! the user only (desktop phone-helper spec §4). Phones pin its public key, so it must survive restarts.

use std::fs;
use std::io;
use std::path::PathBuf;

use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_link::StaticKeys;
use tracing::{info, warn};

use crate::models::store::io_error;
use crate::platform::{create_private_dir, write_private_file};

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
            Ok(bytes) => match <[u8; KEY_BYTES]>::try_from(bytes.as_slice()) {
                Ok(private) => return Ok(StaticKeys::from_private(private)),
                Err(_) => warn!(service = SERVICE, bytes = bytes.len(), "Identity key file is damaged; making a new key"),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(error, format!("cannot read {}", path.display()))),
        }
        let keys = StaticKeys::generate().map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot make a key pair").with_source(error))?;
        create_private_dir(&self.dir).map_err(|error| io_error(error, format!("cannot create {}", self.dir.display())))?;
        write_private_file(&path, keys.private()).map_err(|error| io_error(error, format!("cannot write {}", path.display())))?;
        info!(service = SERVICE, peer = keys.peer_id().short(), "Identity key created");
        Ok(keys)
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
        assert_eq!(fs::read(root.path().join("link").join(IDENTITY_FILE)).unwrap(), first.private());
    }

    #[test]
    fn a_damaged_key_is_replaced() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(IDENTITY_FILE), b"short").unwrap();

        let keys = FsIdentityStore::new(root.path()).load_or_create().unwrap();

        assert_eq!(fs::read(root.path().join(IDENTITY_FILE)).unwrap(), keys.private());
    }
}
