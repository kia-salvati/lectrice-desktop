//! Backup files on the desktop: where they are written, and the one that was picked to be restored. What is in them is the
//! core's (`lectrice_app::backup`). A backup says which books someone reads, so the file is for the user only, and neither
//! its place nor anything in it is logged.

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lectrice_app::backup::{BackupSummary, MAX_BACKUP_BYTES, MadeBackup, MakeBackupArgs, RestoreBackupArgs, RestoreReport};
use lectrice_app::services::Services;
use lectrice_app::{Cancellation, RequestContext, UseCase};
use lectrice_desktop_infra::fs_util::write_users_file;
use lectrice_desktop_infra::platform::open_without_waiting;
use lectrice_domain::{AppError, AppResult, BackupApp, BackupDevice, BackupSettings, DocumentId, ErrorName, Timestamp};
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::engine_host::EngineHost;

const SERVICE: &str = "backups";
const REQUEST_ID: &str = "backup";
/// How long quitting waits for a file that is being written, to a slow stick for example.
const LAST_WRITE_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedBackup {
    /// As it stands in the file.
    pub saved_at: Timestamp,
    pub books: usize,
    /// Books that are here and not in the file.
    pub books_left_out: usize,
    /// The same for books that wait for their PDF.
    pub waiting_left_out: usize,
}

#[derive(Debug, Serialize)]
pub struct OpenedBackup {
    pub token: String,
    pub summary: BackupSummary,
}

pub struct Backups {
    engine: Arc<EngineHost>,
    app_version: String,
    held: Mutex<Held>,
    writes: Writes,
    /// Quitting ends what is running.
    cancellation: Cancellation,
}

/// The backup files being written now.
#[derive(Default)]
struct Writes {
    running: Mutex<usize>,
    ended: Condvar,
}

struct Writing<'a>(&'a Writes);

impl Writes {
    fn start(&self) -> Writing<'_> {
        *self.lock() += 1;
        Writing(self)
    }

    /// False when one still runs after `limit`.
    fn wait_ended(&self, limit: Duration) -> bool {
        *self.ended.wait_timeout_while(self.lock(), limit, |running| *running > 0).unwrap_or_else(PoisonError::into_inner).0 == 0
    }

    fn lock(&self) -> MutexGuard<'_, usize> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        *self.0.lock() -= 1;
        self.0.ended.notify_all();
    }
}

/// The bytes that were read, so a file that changes after the question changes nothing.
#[derive(Default)]
struct Held {
    last_token: u64,
    backup: Option<(String, Vec<u8>)>,
}

/// Only what the page is told about a file just made.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Made {
    created_at: Timestamp,
}

impl Backups {
    pub fn new(engine: Arc<EngineHost>, app_version: impl Into<String>) -> Self {
        Self { engine, app_version: app_version.into(), held: Mutex::default(), writes: Writes::default(), cancellation: Cancellation::default() }
    }

    pub fn save(&self, settings: BackupSettings, target: &Path) -> AppResult<SavedBackup> {
        let app = BackupApp { kind: BackupDevice::Desktop, version: self.app_version.clone() };
        let made = self.services()?.library.make_backup.run(&self.context(), MakeBackupArgs { app, settings, previous: None })?;
        let Made { created_at } = serde_json::from_slice(&made.bytes)
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("the new backup can't be read back").with_source(error))?;
        self.write(target, &made.bytes)?;
        let MadeBackup { bytes, books, books_left_out, waiting_left_out } = made;
        info!(service = SERVICE, books, books_left_out, waiting_left_out, bytes = bytes.len(), "Backup saved");
        Ok(SavedBackup { saved_at: created_at, books, books_left_out, waiting_left_out })
    }

    /// Holds the backup for [`Self::restore`], in place of the one before.
    pub fn open(&self, path: &Path) -> AppResult<OpenedBackup> {
        let bytes = read_backup(path)?;
        let summary = self.services()?.library.inspect_backup.run(&self.context(), bytes.clone())?;
        let mut held = self.lock();
        held.last_token += 1;
        let token = held.last_token.to_string();
        held.backup = Some((token.clone(), bytes));
        Ok(OpenedBackup { token, summary })
    }

    /// `open_books`: the one that is heard and the one on the screen keep their places. Keeps the backup after a failure, so it can be
    /// tried again.
    pub fn restore(&self, token: &str, with_settings: bool, open_books: &[String]) -> AppResult<RestoreReport> {
        let open_books = open_books.iter().map(|id| DocumentId::parse(id)).collect::<AppResult<Vec<_>>>()?;
        let bytes = self.held(token).ok_or_else(|| AppError::new(ErrorName::FileUnreadable).with_detail("no backup is held under this token"))?;
        let report = self.services()?.library.restore_backup.run(&self.context(), RestoreBackupArgs { bytes, with_settings, open_books })?;
        self.discard(token);
        Ok(report)
    }

    /// How many books of restored backups wait for their PDF.
    pub fn waiting(&self) -> AppResult<usize> {
        self.services()?.library.count_waiting.run(&self.context(), ())
    }

    /// Deletes their places, bookmarks and names, and says how many books that were.
    pub fn forget_waiting(&self) -> AppResult<usize> {
        self.services()?.library.forget_waiting.run(&self.context(), ())
    }

    pub fn discard(&self, token: &str) {
        self.lock().backup.take_if(|(held, _)| held == token);
    }

    /// The page starts anew: the question about the backup it had opened is gone.
    pub fn page_started(&self) {
        self.lock().backup = None;
    }

    /// Before quitting: a restore stops between two books, and no new file is begun.
    pub fn stop(&self) {
        self.cancellation.cancel();
    }

    /// The last thing before the end of the process, which would leave a piece of the file behind.
    pub fn finish_writing(&self) {
        if !self.writes.wait_ended(LAST_WRITE_WAIT) {
            warn!(service = SERVICE, waited_s = LAST_WRITE_WAIT.as_secs(), "Quitting while a backup is still being written");
        }
    }

    fn write(&self, target: &Path, bytes: &[u8]) -> AppResult<()> {
        let _writing = self.writes.start();
        // Asked only now, so that quitting either sees the write or prevents it.
        self.cancellation.check()?;
        write_users_file(target, bytes)
    }

    fn held(&self, token: &str) -> Option<Vec<u8>> {
        self.lock().backup.as_ref().filter(|(held, _)| held == token).map(|(_, bytes)| bytes.clone())
    }

    fn context(&self) -> RequestContext {
        RequestContext::cancellable(REQUEST_ID, self.cancellation.clone())
    }

    fn services(&self) -> AppResult<Services> {
        self.engine.services_after_reload().ok_or_else(|| AppError::new(ErrorName::RequestCancelled).with_detail("the app is quitting"))
    }

    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Never more than a backup may have, whatever the file says about its size.
fn read_backup(path: &Path) -> AppResult<Vec<u8>> {
    let unreadable = |error| AppError::new(ErrorName::FileUnreadable).with_detail("the picked backup can't be read").with_source(error);
    let file = open_without_waiting(path).map_err(unreadable)?;
    let metadata = file.metadata().map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(AppError::new(ErrorName::FileUnreadable).with_detail("the picked backup is no normal file"));
    }
    let limit = MAX_BACKUP_BYTES as u64;
    let too_large = || AppError::new(ErrorName::BackupInvalid).with_detail(format!("more than {limit} bytes"));
    if metadata.len() > limit {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).map_err(unreadable)?;
    if bytes.len() > MAX_BACKUP_BYTES { Err(too_large()) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests;
