//! One Lectrice per library. The first start locks the library until its process ends, however that happens. A later start
//! leaves what it was opened with beside the lock and waits until the first one has taken it. If that one quits instead, the lock
//! is free and the waiting start becomes the app. So two never work on one library, and no file is lost between them, also when
//! many start at the same moment. The system's own ways to find a running app have gaps there.

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::hash::BuildHasher;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lectrice_domain::AppResult;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::fs_util::{io_error, write_json};
use crate::platform::create_private_dir;

const SERVICE: &str = "library_owner";
const LOCK_FILE: &str = "library.lock";
const HANDOVER_DIR: &str = "opened";
const HANDOVER_EXTENSION: &str = "json";
const WAIT_POLL: Duration = Duration::from_millis(50);

/// What the app was started with: names of files, maybe relative to `folder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    pub folder: OsString,
    pub arguments: Vec<OsString>,
}

pub enum Claim {
    /// This process is the app now.
    Owner(LibraryOwner),
    /// The app that runs has taken what this start was opened with.
    HandedOver,
    /// The app that runs neither took it nor ended. Nothing was handed over.
    NoAnswer,
}

/// Waits at most `patience` for the app that runs.
pub fn claim(data_root: &Path, opened: &Opened, patience: Duration) -> AppResult<Claim> {
    let handover = data_root.join(HANDOVER_DIR);
    let owner = |lock| Claim::Owner(LibraryOwner { lock, handover: handover.clone(), takes: Mutex::new(true) });
    // Where the drive can't lock files, the app starts all the same; the system's way to find a running one has to do.
    let Ok(lock) = OpenOptions::new().write(true).create(true).truncate(false).open(data_root.join(LOCK_FILE)) else { return Ok(owner(None)) };
    match lock.try_lock() {
        Ok(()) => return Ok(owner(Some(lock))),
        Err(TryLockError::Error(_)) => return Ok(owner(None)),
        Err(TryLockError::WouldBlock) => {}
    }
    let left = leave(&handover, opened)?;
    let started = Instant::now();
    loop {
        if lock.try_lock().is_ok() {
            // Whether the last app still took it doesn't matter: it is gone, and this start has it all.
            let _ = fs::remove_file(&left);
            return Ok(owner(Some(lock)));
        }
        if matches!(left.try_exists(), Ok(false)) {
            return Ok(Claim::HandedOver);
        }
        if started.elapsed() >= patience {
            // Taken in this very moment, it can't be deleted any more.
            return Ok(if fs::remove_file(&left).is_ok() { Claim::NoAnswer } else { Claim::HandedOver });
        }
        std::thread::sleep(WAIT_POLL);
    }
}

fn leave(handover: &Path, opened: &Opened) -> AppResult<PathBuf> {
    create_private_dir(handover).map_err(|error| io_error(error, "cannot create the handover folder".into()))?;
    // The time first, so that they are taken in the order they came.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let unique = RandomState::new().hash_one(std::process::id());
    let path = handover.join(format!("{now:015}-{unique:016x}.{HANDOVER_EXTENSION}"));
    write_json(&path, opened)?;
    Ok(path)
}

/// The library is this process's until it ends.
pub struct LibraryOwner {
    lock: Option<File>,
    handover: PathBuf,
    /// False once the app is quitting: what comes then is for the start that takes its place.
    takes: Mutex<bool>,
}

impl LibraryOwner {
    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }

    /// What later starts were opened with since the last call; `None` once [`Self::stop`] was called.
    pub fn take(&self) -> Option<Vec<Opened>> {
        let takes = self.lock_takes();
        takes.then(|| self.waiting().iter().filter_map(|path| self.take_one(path)).collect())
    }

    /// Before quitting. Nothing is taken any more when this returns.
    pub fn stop(&self) {
        *self.lock_takes() = false;
    }

    fn waiting(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = match fs::read_dir(&self.handover) {
            Ok(entries) => entries.filter_map(|entry| Some(entry.ok()?.path())).collect(),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    warn!(service = SERVICE, error = %error, "Cannot look for files opened by a later start");
                }
                return Vec::new();
            }
        };
        paths.retain(|path| path.extension().is_some_and(|extension| extension == HANDOVER_EXTENSION));
        paths.sort_unstable();
        paths
    }

    /// Taken once it is read and deleted: that is what the later start waits for. When one of them can't be done now (a virus
    /// scanner looks at the file), the next look tries again.
    fn take_one(&self, path: &Path) -> Option<Opened> {
        let bytes = fs::read(path).inspect_err(|error| warn!(service = SERVICE, error = %error, "Cannot read what a later start was opened with yet")).ok()?;
        if let Err(error) = fs::remove_file(path) {
            if error.kind() != io::ErrorKind::NotFound {
                warn!(service = SERVICE, error = %error, "Cannot take what a later start was opened with yet");
            }
            return None;
        }
        serde_json::from_slice::<Opened>(&bytes)
            .inspect(|opened| info!(service = SERVICE, arguments = opened.arguments.len(), "Taken over from a later start"))
            .inspect_err(|_| warn!(service = SERVICE, bytes = bytes.len(), "What a later start left makes no sense"))
            .ok()
    }

    fn lock_takes(&self) -> MutexGuard<'_, bool> {
        self.takes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
