//! Gets a voice-model bundle onto disk: download (resumable, checked), or import from an archive or a folder; one job
//! at a time, on its own thread. The state machine mirrors Android's.
//!
//! `Starting → Downloading ⇄ Paused`, `Downloading → WaitingForNetwork → Downloading` (network errors, backoff) or
//! `→ Failed` (too many tries without a new byte; the bytes are kept), `Downloading (retrying) → Failed` (damaged
//! twice), `→ NoSpace`, then `Checking → Unpacking → Idle` with the bundle installed. Engine loading is the shell's part ([`InstallObserver::installed`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lectrice_domain::{AppError, AppResult, ErrorName};
use serde::Serialize;
use tracing::{info, warn};

use super::files::copy_kept_files;
use super::manifest::{Bundle, Manifest};
use super::source::ModelSource;
use super::space::FreeSpace;
use super::store::{BundleStore, InstallSource};
use super::unpack::unpack_archive;
use super::{download, import};
use crate::fs_util::{BYTES_PER_MB, elapsed_ms, os_error_code};

const SERVICE: &str = "model_installer";
const THREAD_NAME: &str = "model-installer";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallState {
    Idle,
    /// Connecting (or reading back the partial file) before the first new byte.
    Starting {
        bundle_id: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    /// Speed and time left appear after a few seconds of data. `retrying`: the first copy was damaged.
    Downloading {
        bundle_id: String,
        bytes_done: u64,
        bytes_total: u64,
        bytes_per_second: Option<u64>,
        seconds_left: Option<u64>,
        retrying: bool,
    },
    Paused {
        bundle_id: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    WaitingForNetwork {
        bundle_id: String,
        bytes_done: u64,
        bytes_total: u64,
        retry_in_seconds: u64,
        reason: WaitReason,
    },
    /// Hashing an archive, or finding out which bundle an import is.
    Checking {
        bundle_id: Option<String>,
        source: InstallSource,
    },
    Unpacking {
        bundle_id: String,
        source: InstallSource,
    },
    /// `ModelChecksumMismatch` (damaged twice, or not a Lectrice model), `ModelDownloadFailed`, `FileUnreadable`,
    /// `StorageFailed`, `Internal`.
    Failed {
        bundle_id: Option<String>,
        source: InstallSource,
        step: InstallStep,
        error: ErrorName,
    },
    NoSpace {
        bundle_id: String,
        source: InstallSource,
        needed_bytes: u64,
        free_bytes: u64,
    },
    /// An import of a model that is installed already: nothing was changed.
    AlreadyInstalled {
        bundle_id: String,
    },
}

impl InstallState {
    /// Whether this state names `bundle_id` (a download or import of it).
    pub fn is_about(&self, bundle_id: &str) -> bool {
        let named = match self {
            Self::Idle => None,
            Self::Starting { bundle_id, .. }
            | Self::Downloading { bundle_id, .. }
            | Self::Paused { bundle_id, .. }
            | Self::WaitingForNetwork { bundle_id, .. }
            | Self::Unpacking { bundle_id, .. }
            | Self::NoSpace { bundle_id, .. }
            | Self::AlreadyInstalled { bundle_id } => Some(bundle_id.as_str()),
            Self::Checking { bundle_id, .. } | Self::Failed { bundle_id, .. } => bundle_id.as_deref(),
        };
        named == Some(bundle_id)
    }

    /// The download is running (not paused): it can be paused or cancelled.
    fn is_transfer(&self) -> bool {
        matches!(self, Self::Starting { .. } | Self::Downloading { .. } | Self::WaitingForNetwork { .. })
    }

    fn is_refused_import(&self) -> bool {
        matches!(self, Self::Failed { source: InstallSource::Import, .. } | Self::NoSpace { source: InstallSource::Import, .. } | Self::AlreadyInstalled { .. })
    }

    /// The bundle whose partial download this state is about.
    fn download_bundle(&self) -> Option<&str> {
        match self {
            Self::Starting { bundle_id, .. }
            | Self::Downloading { bundle_id, .. }
            | Self::Paused { bundle_id, .. }
            | Self::WaitingForNetwork { bundle_id, .. }
            | Self::NoSpace { bundle_id, source: InstallSource::Download, .. } => Some(bundle_id),
            Self::Failed { bundle_id: Some(bundle_id), source: InstallSource::Download, .. } => Some(bundle_id),
            _ => None,
        }
    }

    fn bytes(&self) -> Option<(u64, u64)> {
        match self {
            Self::Starting { bytes_done, bytes_total, .. }
            | Self::Downloading { bytes_done, bytes_total, .. }
            | Self::Paused { bytes_done, bytes_total, .. }
            | Self::WaitingForNetwork { bytes_done, bytes_total, .. } => Some((*bytes_done, *bytes_total)),
            _ => None,
        }
    }
}

/// The part of an install that failed, so the page can name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallStep {
    /// The server has no such file, another one in its place, or refuses it (4xx); another try isn't likely to help.
    Request,
    /// The server answered every try with an error that may pass (5xx).
    Download,
    /// The connection failed on every try. What was loaded is kept, and another try goes on from there.
    Connection,
    /// The archive or folder isn't (exactly) a known model.
    Check,
    Unpack,
    /// Moving the unpacked files into place.
    Install,
}

/// Why a download waits before it tries again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WaitReason {
    /// No connection could be made.
    Unreachable,
    /// Connected, but nothing came any more.
    Stalled,
    /// The connection ended too early.
    Cut,
    /// The server answered with an error that may pass.
    Server,
}

/// Told about every change, so the shell can show it and load the engine.
pub trait InstallObserver: Send + Sync {
    /// Called with the installer's lock held, so states arrive in order: don't call back into the installer here.
    fn state_changed(&self, state: &InstallState);
    /// A bundle is installed. Runs on the installer's thread before it goes idle (the engine load belongs here).
    fn installed(&self, bundle_id: &str);
}

#[derive(Debug, Clone)]
pub struct InstallerSettings {
    /// Kept free on top of the download and the unpacked files.
    pub space_margin_bytes: u64,
    pub first_retry_delay: Duration,
    pub max_retry_delay: Duration,
    /// The download ends after this many tries in a row that brought no new byte.
    pub tries_without_progress: u32,
    pub progress_interval: Duration,
    pub speed_window: Duration,
    /// Speed and time left only after this much data, so the first numbers aren't wild.
    pub estimate_after: Duration,
}

impl Default for InstallerSettings {
    /// The same limits as the Android app's installer: a minute and a half of waiting in all.
    fn default() -> Self {
        Self {
            space_margin_bytes: 200 * BYTES_PER_MB,
            first_retry_delay: Duration::from_secs(1),
            max_retry_delay: Duration::from_secs(30),
            tries_without_progress: 8,
            progress_interval: Duration::from_millis(250),
            speed_window: Duration::from_secs(5),
            estimate_after: Duration::from_secs(3),
        }
    }
}

pub struct InstallerDeps {
    pub manifest: Manifest,
    pub store: Arc<BundleStore>,
    pub source: Arc<dyn ModelSource>,
    pub space: Arc<dyn FreeSpace>,
    pub observer: Arc<dyn InstallObserver>,
    pub settings: InstallerSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Run,
    Pause,
    Cancel,
}

struct Job {
    /// The bundle being downloaded; `None` for an import.
    download: Option<String>,
    request: Request,
    /// "Try now" during a network wait.
    retry_now: bool,
}

struct Control {
    state: InstallState,
    job: Option<Job>,
}

/// What a job's thread ended with.
pub(super) enum Outcome {
    Done(InstallState),
    /// It saw a pause or cancel request.
    Stopped,
}

pub(super) enum Wait {
    Elapsed,
    /// The user pressed "Try now".
    TryNow,
    Stop,
}

pub(super) struct Shared {
    pub manifest: Manifest,
    pub store: Arc<BundleStore>,
    pub source: Arc<dyn ModelSource>,
    pub settings: InstallerSettings,
    space: Arc<dyn FreeSpace>,
    observer: Arc<dyn InstallObserver>,
    control: Mutex<Control>,
    wake: Condvar,
}

pub struct ModelInstaller {
    shared: Arc<Shared>,
}

impl ModelInstaller {
    /// Removes what a crash left behind; a partial download found on disk shows as paused.
    pub fn new(deps: InstallerDeps) -> AppResult<Self> {
        let InstallerDeps { manifest, store, source, space, observer, settings } = deps;
        let removed = store.clean_up(&manifest);
        let state = resting_state(&manifest, &store);
        info!(service = SERVICE, removed_leftovers = removed, state = ?state, "Model installer ready");
        let control = Mutex::new(Control { state, job: None });
        Ok(Self { shared: Arc::new(Shared { manifest, store, source, settings, space, observer, control, wake: Condvar::new() }) })
    }

    pub fn state(&self) -> InstallState {
        self.shared.lock().state.clone()
    }

    pub fn manifest(&self) -> &Manifest {
        &self.shared.manifest
    }

    /// The free space a download of `bundle` needs now: what is left to fetch, the unpacked files and the margin.
    pub fn space_needed(&self, bundle: &Bundle) -> u64 {
        self.shared.space_needed(bundle, bundle.archive_bytes.saturating_sub(self.shared.store.partial_bytes(&bundle.id)))
    }

    /// Starts, resumes or retries the download of `bundle_id` (during a network wait: tries now). `RequestInvalid`
    /// while another job runs.
    pub fn download(&self, bundle_id: &str) -> AppResult<()> {
        let bundle = self.shared.manifest.bundle(bundle_id)?.clone();
        let mut control = self.shared.lock();
        if let Some(job) = control.job.as_mut() {
            if job.download.as_deref() != Some(bundle_id) {
                return Err(busy());
            }
            job.request = Request::Run;
            job.retry_now = true;
            if let InstallState::Paused { bytes_done, bytes_total, .. } = control.state {
                let state = InstallState::Starting { bundle_id: bundle.id.clone(), bytes_done, bytes_total };
                self.shared.set_state(&mut control, state);
            }
            drop(control);
            self.shared.wake.notify_all();
            info!(service = SERVICE, bundle_id, "Model download continued");
            return Ok(());
        }
        info!(service = SERVICE, bundle_id, offset = self.shared.store.partial_bytes(bundle_id), "Model download started");
        Shared::spawn_download(&self.shared, &mut control, bundle)
    }

    /// Keeps the partial file. Does nothing unless a download is running.
    pub fn pause(&self) {
        let mut control = self.shared.lock();
        let Some((bytes_done, bytes_total)) = control.state.bytes().filter(|_| control.state.is_transfer()) else { return };
        let Some(bundle_id) = control.state.download_bundle().map(str::to_string) else { return };
        if let Some(job) = control.job.as_mut() {
            job.request = Request::Pause;
        }
        self.shared.set_state(&mut control, InstallState::Paused { bundle_id: bundle_id.clone(), bytes_done, bytes_total });
        drop(control);
        self.shared.wake.notify_all();
        info!(service = SERVICE, bundle_id, bytes_done, "Model download paused");
    }

    /// Stops the download and deletes its partial file. After a refused import it only clears the refusal, and a
    /// download paused before it shows again. A running import stops at its next check: nothing is installed, unless
    /// it was already done.
    pub fn cancel(&self) -> AppResult<()> {
        let mut control = self.shared.lock();
        if control.job.is_none() && control.state.is_refused_import() {
            self.shared.set_state(&mut control, resting_state(&self.shared.manifest, &self.shared.store));
            info!(service = SERVICE, "Refused model import dismissed");
            return Ok(());
        }
        if let Some(job) = control.job.as_mut().filter(|job| job.download.is_none()) {
            job.request = Request::Cancel;
            let resting = resting_state(&self.shared.manifest, &self.shared.store);
            self.shared.set_state(&mut control, resting);
            drop(control);
            self.shared.wake.notify_all();
            info!(service = SERVICE, "Model import cancelled");
            return Ok(());
        }
        let Some(bundle_id) = control.state.download_bundle().map(str::to_string) else { return Ok(()) };
        match control.job.as_mut() {
            Some(job) => job.request = Request::Cancel,
            None => self.shared.store.delete_download(&bundle_id)?,
        }
        self.shared.set_state(&mut control, InstallState::Idle);
        drop(control);
        self.shared.wake.notify_all();
        info!(service = SERVICE, bundle_id, "Model download cancelled");
        Ok(())
    }

    /// Imports a `.tar.bz2` archive or an unpacked bundle folder. `RequestInvalid` while another job runs.
    pub fn import(&self, path: PathBuf) -> AppResult<()> {
        let mut control = self.shared.lock();
        if control.job.is_some() {
            return Err(busy());
        }
        info!(service = SERVICE, is_folder = path.is_dir(), "Model import started");
        Shared::spawn(&self.shared, &mut control, None, move |shared| import::run(shared, &path))
    }
}

impl Shared {
    fn spawn_download(shared: &Arc<Self>, control: &mut Control, bundle: Bundle) -> AppResult<()> {
        Self::spawn(shared, control, Some(bundle.id.clone()), move |shared| download::run(shared, &bundle))
    }

    fn spawn(shared: &Arc<Self>, control: &mut Control, download: Option<String>, work: impl FnOnce(&Arc<Self>) -> Outcome + Send + 'static) -> AppResult<()> {
        control.job = Some(Job { download, request: Request::Run, retry_now: false });
        let thread_shared = shared.clone();
        let spawned = std::thread::Builder::new().name(THREAD_NAME.into()).spawn(move || {
            let outcome = work(&thread_shared);
            thread_shared.finish(outcome);
        });
        spawned.map(drop).map_err(|error| {
            control.job = None;
            AppError::new(ErrorName::Internal).with_detail("cannot start the model installer thread").with_source(error)
        })
    }

    fn lock(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_state(&self, control: &mut Control, state: InstallState) {
        control.state = state;
        self.observer.state_changed(&control.state);
    }

    /// From a job: ignored once a pause or cancel was asked (that state is shown already).
    pub fn publish(&self, state: InstallState) {
        let mut control = self.lock();
        if control.job.as_ref().is_some_and(|job| job.request == Request::Run) {
            self.set_state(&mut control, state);
        }
    }

    pub fn stop_requested(&self) -> bool {
        self.lock().job.as_ref().is_some_and(|job| job.request != Request::Run)
    }

    /// Shows `waiting` and waits out the retry delay; a pause, cancel or "try now" ends it early. One lock for both, so
    /// a "try now" pressed as soon as the wait shows isn't lost.
    pub fn wait_retry(&self, waiting: InstallState, delay: Duration) -> Wait {
        let mut control = self.lock();
        if let Some(job) = control.job.as_mut().filter(|job| job.request == Request::Run) {
            job.retry_now = false;
            self.set_state(&mut control, waiting);
        }
        let (control, _) = self
            .wake
            .wait_timeout_while(control, delay, |control| control.job.as_ref().is_some_and(|job| job.request == Request::Run && !job.retry_now))
            .unwrap_or_else(PoisonError::into_inner);
        match control.job.as_ref().filter(|job| job.request == Request::Run) {
            Some(job) if job.retry_now => Wait::TryNow,
            Some(_) => Wait::Elapsed,
            None => Wait::Stop,
        }
    }

    /// `NoSpace` when the models folder's drive has less than `needed_bytes` free.
    pub fn check_space(&self, bundle: &Bundle, source: InstallSource, needed_bytes: u64) -> Result<(), InstallState> {
        let free_bytes = match self.space.available_bytes(self.store.root()) {
            Ok(free) => free,
            Err(error) => {
                warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "Free space unknown; going ahead");
                return Ok(());
            }
        };
        if free_bytes >= needed_bytes {
            return Ok(());
        }
        info!(service = SERVICE, bundle_id = %bundle.id, needed_bytes, free_bytes, "Not enough space for the model");
        Err(InstallState::NoSpace { bundle_id: bundle.id.clone(), source, needed_bytes, free_bytes })
    }

    pub fn space_needed(&self, bundle: &Bundle, archive_bytes_left: u64) -> u64 {
        archive_bytes_left + bundle.installed_bytes + self.settings.space_margin_bytes
    }

    /// A failure as a state; a full disk becomes `NoSpace` with the numbers measured now.
    pub fn failed(&self, bundle: &Bundle, source: InstallSource, step: InstallStep, error: &AppError) -> InstallState {
        warn!(service = SERVICE, bundle_id = %bundle.id, source = ?source, step = ?step, os_error = os_error_code(error), error = %error, "Model install failed");
        if error.primary() == ErrorName::StorageFull {
            let archive_left = match source {
                InstallSource::Download => bundle.archive_bytes.saturating_sub(self.store.partial_bytes(&bundle.id)),
                InstallSource::Import => 0,
            };
            let needed = self.space_needed(bundle, archive_left);
            if let Err(no_space) = self.check_space(bundle, source, needed) {
                return no_space;
            }
        }
        InstallState::Failed { bundle_id: Some(bundle.id.clone()), source, step, error: error.primary() }
    }

    /// Unpacks a checked archive and installs it.
    pub fn install_archive(&self, bundle: &Bundle, archive: &Path, source: InstallSource) -> InstallState {
        self.publish(InstallState::Unpacking { bundle_id: bundle.id.clone(), source });
        let started = Instant::now();
        let unpacked =
            self.store.begin_unpack(&bundle.id).and_then(|target| unpack_archive(archive, &self.manifest, bundle, &target, &|| self.stop_requested()));
        match unpacked {
            Ok(bytes) => {
                info!(service = SERVICE, bundle_id = %bundle.id, bytes, unpack_ms = elapsed_ms(started), "Model archive unpacked");
                self.commit(bundle, source, bytes, started)
            }
            Err(error) => self.discard(bundle, source, InstallStep::Unpack, &error),
        }
    }

    /// Copies an unpacked bundle folder and installs it when its files are exactly the bundle's.
    pub fn install_folder(&self, bundle: &Bundle, folder: &Path) -> Result<InstallState, AppError> {
        self.publish(InstallState::Unpacking { bundle_id: bundle.id.clone(), source: InstallSource::Import });
        let started = Instant::now();
        let target = self.store.begin_unpack(&bundle.id)?;
        let copied = copy_kept_files(folder, &self.manifest, bundle, &target, &|| self.stop_requested()).and_then(|copied| {
            if copied.digest == bundle.files_sha256 {
                return Ok(copied.bytes);
            }
            Err(AppError::new(ErrorName::ModelChecksumMismatch).with_detail(format!("the folder's files don't match bundle {}", bundle.id)))
        });
        match copied {
            Ok(_) if self.store.installed(bundle).is_some() => {
                if let Err(cleanup) = self.store.discard_unpack(&bundle.id) {
                    warn!(service = SERVICE, bundle_id = %bundle.id, error = %cleanup, "Cannot remove the unpack folder");
                }
                Ok(import::already_installed(bundle))
            }
            Ok(bytes) => Ok(self.commit(bundle, InstallSource::Import, bytes, started)),
            Err(error) => {
                if let Err(cleanup) = self.store.discard_unpack(&bundle.id) {
                    warn!(service = SERVICE, bundle_id = %bundle.id, error = %cleanup, "Cannot remove the unpack folder");
                }
                Err(error)
            }
        }
    }

    fn commit(&self, bundle: &Bundle, source: InstallSource, bytes: u64, started: Instant) -> InstallState {
        if let Err(error) = self.store.commit(bundle, source) {
            return self.discard(bundle, source, InstallStep::Install, &error);
        }
        self.store.discard_download(&bundle.id);
        info!(service = SERVICE, bundle_id = %bundle.id, source = ?source, bytes, install_ms = elapsed_ms(started), "Model installed");
        self.observer.installed(&bundle.id);
        InstallState::Idle
    }

    fn discard(&self, bundle: &Bundle, source: InstallSource, step: InstallStep, error: &AppError) -> InstallState {
        if let Err(cleanup) = self.store.discard_unpack(&bundle.id) {
            warn!(service = SERVICE, bundle_id = %bundle.id, error = %cleanup, "Cannot remove the unpack folder");
        }
        self.failed(bundle, source, step, error)
    }

    /// Ends the job: a pause or cancel asked meanwhile wins over what the thread ended with. A download resumed while
    /// its thread was already stopping starts again.
    fn finish(self: &Arc<Self>, outcome: Outcome) {
        let mut control = self.lock();
        let (request, bundle_id) = control.job.take().map_or((Request::Run, None), |job| (job.request, job.download));
        if let (Request::Run, Outcome::Stopped, Some(bundle)) = (request, &outcome, bundle_id.as_ref().and_then(|id| self.manifest.bundle(id).ok())) {
            match Self::spawn_download(self, &mut control, bundle.clone()) {
                Ok(()) => return,
                Err(error) => warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "Cannot restart the model download"),
            }
        }
        let state = match (request, outcome) {
            (Request::Cancel, _) => match &bundle_id {
                Some(bundle_id) => {
                    if let Err(error) = self.store.delete_download(bundle_id) {
                        warn!(service = SERVICE, bundle_id, error = %error, "Cannot delete the cancelled download");
                    }
                    InstallState::Idle
                }
                // An import: a download paused before it shows again.
                None => resting_state(&self.manifest, &self.store),
            },
            (Request::Pause, _) | (Request::Run, Outcome::Stopped) => match bundle_id.and_then(|id| self.manifest.bundle(&id).ok().cloned()) {
                Some(bundle) => {
                    InstallState::Paused { bytes_done: self.store.partial_bytes(&bundle.id), bytes_total: bundle.archive_bytes, bundle_id: bundle.id }
                }
                None => InstallState::Idle,
            },
            (Request::Run, Outcome::Done(state)) => state,
        };
        self.set_state(&mut control, state);
    }
}

/// The state without a job: a partial download on disk is a paused one.
fn resting_state(manifest: &Manifest, store: &BundleStore) -> InstallState {
    let partial = manifest.bundles.iter().find_map(|bundle| {
        let bytes_done = store.partial_bytes(&bundle.id);
        (bytes_done > 0).then(|| InstallState::Paused { bundle_id: bundle.id.clone(), bytes_done, bytes_total: bundle.archive_bytes })
    });
    partial.unwrap_or(InstallState::Idle)
}

fn busy() -> AppError {
    AppError::new(ErrorName::RequestInvalid).with_detail("another model download or import is running")
}

#[cfg(test)]
mod tests;
