//! Looks after exports nobody is watching: while one runs and the computer is plugged in, the computer doesn't go to
//! sleep by itself, and one that ends while the window isn't in front is told by a system notification.
//!
//! One thread does it. It sleeps until an export's record changes ([`ExportChanges`]) and, while one runs, also looks
//! every `power_check`, because nothing tells when the cable is pulled. A system without such a service changes nothing
//! for the export. Logs carry ids and states, never titles.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::platform::notice::{Notice, Notifier};
use lectrice_desktop_infra::platform::power::{AwakeReason, PowerSource, PowerState, SleepHold, SleepInhibitor};
use lectrice_domain::{AppError, AppResult, AudioExport, ErrorName, ExportId, ExportRecord, ExportRecordStore, ExportStatus, PauseReason};
use serde::Serialize;
use tracing::{info, warn};

use crate::engine_host::EngineHost;

const SERVICE: &str = "export_watch";
const REQUEST_ID: &str = "export-watch";
const THREAD_NAME: &str = "export-watch";
/// A pulled cable is seen within this time.
pub const POWER_CHECK: Duration = Duration::from_secs(10);

const READY_TITLE: &str = "Audiobook ready";
const STOPPED_TITLE: &str = "Export stopped";
const DISK_FULL: &str = "the disk is full";
const COULD_NOT_CONTINUE: &str = "the export couldn't continue";
const OPEN_BUTTON: &str = "Open Lectrice";
const SECONDS_PER_MINUTE: u32 = 60;
const MINUTES_PER_HOUR: u32 = 60;

/// Whether the computer is kept awake for an export, as the page gets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AwakeStatus {
    /// No export is running.
    #[default]
    NotNeeded,
    Awake,
    /// An export is running, but not plugged in.
    OnBattery,
    /// An export is running, but the system can't be kept awake, or doesn't say whether it is plugged in.
    Unavailable,
}

pub trait AwakeSink: Send + Sync {
    fn publish(&self, status: AwakeStatus);
}

pub trait WindowFocus: Send + Sync {
    fn is_in_front(&self) -> bool;
}

pub trait ExportList: Send + Sync {
    /// Every export; `None` while the engine is swapped and after the core has shut down.
    fn exports(&self) -> Option<Vec<AudioExport>>;
}

impl ExportList for EngineHost {
    fn exports(&self) -> Option<Vec<AudioExport>> {
        let listed = self.services()?.library.list_all_exports.run(&RequestContext::new(REQUEST_ID), ());
        listed.inspect_err(|error| warn!(service = SERVICE, error = %error, "Cannot list the exports")).ok()
    }
}

/// Says that an export's record changed; every state an export can get into is saved.
#[derive(Default)]
pub struct ExportChanges {
    state: Mutex<ChangeState>,
    changed: Condvar,
}

#[derive(Default)]
struct ChangeState {
    dirty: bool,
    stopped: bool,
}

impl ExportChanges {
    fn mark(&self) {
        lock(&self.state).dirty = true;
        self.changed.notify_all();
    }

    fn stop(&self) {
        lock(&self.state).stopped = true;
        self.changed.notify_all();
    }

    /// Waits for the next change, or at most `limit`. False once stopped.
    fn wait(&self, limit: Option<Duration>) -> bool {
        let quiet = |state: &mut ChangeState| !state.dirty && !state.stopped;
        let guard = lock(&self.state);
        let mut guard = match limit {
            Some(limit) => self.changed.wait_timeout_while(guard, limit, quiet).unwrap_or_else(PoisonError::into_inner).0,
            None => self.changed.wait_while(guard, quiet).unwrap_or_else(PoisonError::into_inner),
        };
        guard.dirty = false;
        !guard.stopped
    }
}

/// The export records, telling [`ExportChanges`] about each write.
pub struct WatchedExportRecords<S> {
    records: S,
    changes: Arc<ExportChanges>,
}

impl<S> WatchedExportRecords<S> {
    pub fn new(records: S, changes: Arc<ExportChanges>) -> Self {
        Self { records, changes }
    }
}

impl<S: ExportRecordStore> ExportRecordStore for WatchedExportRecords<S> {
    fn load_all(&self) -> AppResult<Vec<ExportRecord>> {
        self.records.load_all()
    }

    /// Also after a failed write (a full disk): the export's state changed in memory.
    fn save(&self, record: &ExportRecord) -> AppResult<()> {
        let saved = self.records.save(record);
        self.changes.mark();
        saved
    }

    fn delete(&self, id: &ExportId) -> AppResult<()> {
        let deleted = self.records.delete(id);
        self.changes.mark();
        deleted
    }
}

pub struct ExportWatchDeps {
    pub exports: Arc<dyn ExportList>,
    pub changes: Arc<ExportChanges>,
    pub sleep: Arc<dyn SleepInhibitor>,
    pub power: Arc<dyn PowerSource>,
    pub notifier: Arc<dyn Notifier>,
    pub window: Arc<dyn WindowFocus>,
    pub sink: Arc<dyn AwakeSink>,
    pub power_check: Duration,
}

pub struct ExportWatch {
    changes: Arc<ExportChanges>,
    status: Arc<Mutex<AwakeStatus>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl ExportWatch {
    pub fn start(deps: ExportWatchDeps) -> AppResult<Arc<Self>> {
        let changes = deps.changes.clone();
        let status = Arc::<Mutex<AwakeStatus>>::default();
        let mut watcher = Watcher { deps, status: status.clone(), hold: None, known: None, told_no_hold: false, told_no_notice: false };
        let thread = thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || watcher.run())
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot start the export watch thread").with_source(error))?;
        Ok(Arc::new(Self { changes, status, thread: Mutex::new(Some(thread)) }))
    }

    pub fn status(&self) -> AwakeStatus {
        *lock(&self.status)
    }

    /// Before quitting: lets the computer sleep again, and no more notices. Waits for the thread to end.
    pub fn stop(&self) {
        self.changes.stop();
        let thread = lock(&self.thread).take();
        if thread.is_some_and(|thread| thread.join().is_err()) {
            warn!(service = SERVICE, "The export watch had stopped with a panic");
        }
    }
}

struct Watcher {
    deps: ExportWatchDeps,
    status: Arc<Mutex<AwakeStatus>>,
    hold: Option<SleepHold>,
    /// As of the last look; `None` before the first one, which only learns what is there.
    known: Option<HashMap<ExportId, ExportStatus>>,
    told_no_hold: bool,
    told_no_notice: bool,
}

impl Watcher {
    fn run(&mut self) {
        loop {
            let exports = self.deps.exports.exports();
            let running = exports.iter().flatten().filter(|export| export.status == ExportStatus::Running).count();
            self.keep_awake(running);
            if let Some(exports) = exports {
                self.tell_ended(&exports);
            }
            if !self.deps.changes.wait((running > 0).then_some(self.deps.power_check)) {
                self.keep_awake(0);
                return;
            }
        }
    }

    fn keep_awake(&mut self, running: usize) {
        let power = (running > 0).then(|| self.deps.power.state());
        let status = match power {
            None => AwakeStatus::NotNeeded,
            Some(power) if power.is_plugged_in() => self.hold(),
            Some(PowerState::Battery) => AwakeStatus::OnBattery,
            Some(_) => AwakeStatus::Unavailable,
        };
        if status != AwakeStatus::Awake {
            self.hold = None;
        }
        let previous = std::mem::replace(&mut *lock(&self.status), status);
        if previous != status {
            info!(service = SERVICE, status = ?status, power = ?power, running, "Keeping the computer awake for exports");
            self.deps.sink.publish(status);
        }
    }

    /// Asked again at each look after a failure, but logged once.
    fn hold(&mut self) -> AwakeStatus {
        if self.hold.is_none() {
            match self.deps.sleep.hold(AwakeReason::Export) {
                Ok(hold) => self.hold = Some(hold),
                Err(error) if !self.told_no_hold => {
                    warn!(service = SERVICE, error = %error, "This system can't be kept awake; exports go on without it");
                    self.told_no_hold = true;
                }
                Err(_) => {}
            }
        }
        if self.hold.is_some() { AwakeStatus::Awake } else { AwakeStatus::Unavailable }
    }

    fn tell_ended(&mut self, exports: &[AudioExport]) {
        let now = exports.iter().map(|export| (export.id.clone(), export.status)).collect();
        let Some(before) = self.known.replace(now) else { return };
        let was_in_progress = |export: &AudioExport| before.get(&export.id).is_none_or(|status| status.is_active());
        for export in exports.iter().filter(|export| was_in_progress(export)) {
            let Some(notice) = notice_for(export) else { continue };
            let in_front = self.deps.window.is_in_front();
            info!(service = SERVICE, export_id = %export.id, status = ?export.status, in_front, "An export ended");
            if !in_front {
                self.show(&notice, &export.id);
            }
        }
    }

    fn show(&mut self, notice: &Notice, export_id: &ExportId) {
        match self.deps.notifier.show(notice) {
            Ok(()) => info!(service = SERVICE, export_id = %export_id, "Notification sent"),
            Err(error) if !self.told_no_notice => {
                warn!(service = SERVICE, export_id = %export_id, error = %error, "This system takes no notifications");
                self.told_no_notice = true;
            }
            Err(_) => {}
        }
    }
}

/// The same ends as the page's card (main repo `frontend/src/desktop/utils/exportToasts.ts`): a pause by the user or
/// the app and a cancel say nothing.
fn notice_for(export: &AudioExport) -> Option<Notice> {
    let (title, outcome) = match (export.status, export.paused_by) {
        (ExportStatus::Done, _) => (READY_TITLE, export.duration_seconds.map(duration_text)),
        (ExportStatus::Paused, Some(PauseReason::StorageFull)) => (STOPPED_TITLE, Some(DISK_FULL.to_string())),
        (ExportStatus::Failed, _) => (STOPPED_TITLE, Some(COULD_NOT_CONTINUE.to_string())),
        _ => return None,
    };
    let body: Vec<&str> = [Some(export.title.as_str()), outcome.as_deref()].into_iter().flatten().filter(|part| !part.is_empty()).collect();
    Some(Notice::new(title, &body.join(" · "), OPEN_BUTTON))
}

/// "1 min", "8 h", "8 h 10 min": minutes rounded up, as on the page.
fn duration_text(seconds: u32) -> String {
    let minutes = seconds.div_ceil(SECONDS_PER_MINUTE).max(1);
    match (minutes / MINUTES_PER_HOUR, minutes % MINUTES_PER_HOUR) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
