//! File helpers every adapter shares: the registry's storage errors, JSON files written whole, file hashes and
//! elapsed times for the logs.

use std::collections::hash_map::RandomState;
use std::error::Error;
use std::fs;
use std::hash::BuildHasher;
use std::io::{self, Read};
use std::path::Path;
use std::time::{Duration, Instant};

use lectrice_domain::{AppError, AppResult, ErrorName};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use crate::platform::{is_file_in_use, write_private_file};

const SERVICE: &str = "files";
pub const BYTES_PER_MB: u64 = 1024 * 1024;
const HASH_BUFFER_BYTES: usize = 1024 * 1024;
const FIRST_IN_USE_DELAY: Duration = Duration::from_millis(50);
const MAX_IN_USE_DELAY: Duration = Duration::from_secs(1);
/// How long a small JSON file may stay held by another program before its write fails.
const WRITE_WAIT: Duration = Duration::from_secs(3);

/// `StorageFull` when the disk (or the user's disk quota) is full, `StorageFailed` otherwise.
pub fn io_error(error: io::Error, detail: String) -> AppError {
    let name = if is_out_of_space(&error) { ErrorName::StorageFull } else { ErrorName::StorageFailed };
    AppError::new(name).with_detail(detail).with_source(error)
}

pub fn is_out_of_space(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

/// Tries `operation` again while another program holds the file, for at most `wait`. Other errors end it at once. Every
/// wait is logged under `action` with the OS error code, also one that ended well.
pub fn retry_while_in_use<T>(action: &'static str, wait: Duration, mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let started = Instant::now();
    let mut delay = FIRST_IN_USE_DELAY;
    let mut held_by_code = None;
    loop {
        match operation() {
            Err(error) if is_file_in_use(&error) && started.elapsed() < wait => {
                held_by_code = error.raw_os_error();
                std::thread::sleep(delay);
                delay = (delay * 2).min(MAX_IN_USE_DELAY);
            }
            Err(error) if is_file_in_use(&error) => {
                warn!(
                    service = SERVICE,
                    action,
                    os_error = error.raw_os_error(),
                    waited_ms = elapsed_ms(started),
                    "Another program still holds the files; gave up"
                );
                return Err(error);
            }
            result => {
                if delay > FIRST_IN_USE_DELAY {
                    info!(service = SERVICE, action, os_error = held_by_code, waited_ms = elapsed_ms(started), "Waited for files another program held");
                }
                return result;
            }
        }
    }
}

/// The OS error code behind a failure, for the logs.
pub fn os_error_code(error: &AppError) -> Option<i32> {
    std::iter::successors(error.source(), |&cause| cause.source()).find_map(|cause| cause.downcast_ref::<io::Error>()?.raw_os_error())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> AppResult<T> {
    let bytes = fs::read(path).map_err(|error| io_error(error, format!("cannot read {}", path.display())))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| AppError::new(ErrorName::StorageFailed).with_detail(format!("{} is not valid", path.display())).with_source(error))
}

/// Written to a temporary file first and renamed, so a crash never leaves half a file.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> AppResult<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot encode JSON").with_source(error))?;
    retry_while_in_use("write", WRITE_WAIT, || write_private_file(path, &bytes)).map_err(|error| io_error(error, format!("cannot write {}", path.display())))
}

/// A file in a folder the user picked, for the user only. Written under a name nobody uses and then renamed, so what was
/// there stays whole until the new file is, and nothing else in the folder is touched. The errors don't say where.
pub fn write_users_file(target: &Path, bytes: &[u8]) -> AppResult<()> {
    let unused = target.with_file_name(format!(".lectrice-{:016x}", RandomState::new().hash_one(target)));
    let written = write_private_file(&unused, bytes).and_then(|()| retry_while_in_use("replace", WRITE_WAIT, || fs::rename(&unused, target)));
    written.map_err(|error| {
        let _ = fs::remove_file(&unused);
        io_error(error, "cannot write the file to the chosen folder".into())
    })
}

/// Hashes what's left to read; also returns how many bytes that was.
pub fn hash_reader(reader: &mut impl Read) -> io::Result<(Sha256, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; HASH_BUFFER_BYTES];
    let mut done = 0;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok((hasher, done));
        }
        hasher.update(&buffer[..read]);
        done += read as u64;
    }
}

pub fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_or_quota_is_storage_full() {
        for kind in [io::ErrorKind::StorageFull, io::ErrorKind::QuotaExceeded] {
            assert_eq!(io_error(io::Error::from(kind), "x".into()).primary(), ErrorName::StorageFull, "{kind:?}");
        }
        assert_eq!(io_error(io::Error::from(io::ErrorKind::PermissionDenied), "x".into()).primary(), ErrorName::StorageFailed);
    }

    #[test]
    fn a_file_in_use_is_tried_again_until_it_is_free_or_the_wait_is_over() {
        let held = || io::Error::from(io::ErrorKind::ResourceBusy);
        let mut tries = 0;
        let freed = retry_while_in_use("test", Duration::from_secs(10), || {
            tries += 1;
            if tries < 3 { Err(held()) } else { Ok(tries) }
        });
        assert_eq!(freed.unwrap(), 3);

        let mut tries = 0;
        let missing = retry_while_in_use("test", Duration::from_secs(10), || -> io::Result<()> {
            tries += 1;
            Err(io::ErrorKind::NotFound.into())
        });
        assert_eq!((missing.unwrap_err().kind(), tries), (io::ErrorKind::NotFound, 1));
        assert!(retry_while_in_use("test", Duration::ZERO, || -> io::Result<()> { Err(held()) }).is_err());
    }

    #[test]
    fn the_os_code_is_found_behind_a_failure() {
        let denied = io_error(io::Error::from_raw_os_error(5), "cannot move".into());

        assert_eq!(os_error_code(&denied), Some(5));
        assert_eq!(os_error_code(&AppError::new(ErrorName::Internal)), None);
    }

    #[test]
    fn json_is_written_whole_and_read_back() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("value.json");

        write_json(&path, &vec![1, 2, 3]).unwrap();

        assert_eq!(read_json::<Vec<u32>>(&path).unwrap(), [1, 2, 3]);
        let names: Vec<String> = fs::read_dir(root.path()).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, ["value.json"], "no temporary file left behind");
    }

    #[test]
    fn a_users_file_replaces_the_old_one_and_touches_no_other() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("Lectrice backup 2026-12-23.json");
        let beside = root.path().join("Lectrice backup 2026-12-23.tmp");
        fs::write(&target, "old").unwrap();
        fs::write(&beside, "someone else's").unwrap();

        write_users_file(&target, b"new").unwrap();

        assert_eq!((fs::read(&target).unwrap(), fs::read(&beside).unwrap()), (b"new".to_vec(), b"someone else's".to_vec()));
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let error = write_users_file(&root.path().join("no-folder").join("secret name.json"), b"new").unwrap_err();
        assert_eq!(error.primary(), ErrorName::StorageFailed);
        assert!(!format!("{error:?}").contains("secret name"), "{error:?}");
    }

    #[test]
    fn a_reader_is_hashed_to_its_end() {
        let (hasher, bytes) = hash_reader(&mut &b"abc"[..]).unwrap();

        assert_eq!(bytes, 3);
        assert_eq!(crate::hex::encode(&hasher.finalize()), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
