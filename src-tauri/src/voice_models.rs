//! The voice-model use cases behind the model commands: the installer, which bundle is active, the engine reload,
//! and the overview the first-run and settings screens show.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::models::{
    Bundle, BundleStore, FreeSpace, InstallObserver, InstallState, InstallerDeps, InstallerSettings, Manifest, ModelInstaller, ModelPrefs, ModelSource,
    PrefsStore,
};
use lectrice_domain::{AppError, AppResult, ErrorName};
use tracing::{info, warn};

use crate::composition;
use crate::engine_host::{EngineHost, EngineStatus, EngineStatusObserver, EngineTarget, FailedSwitch};

const SERVICE: &str = "voice_models";
const REQUEST_ID: &str = "voice-models";
/// After this many runs in a row that a loading engine ended, the app starts without it, so it can be used at all.
const MAX_INTERRUPTED_LOADS: u32 = 2;

/// Where the overview goes whenever it changes (the window, as the `model-status` event).
pub trait StatusSink: Send + Sync {
    fn publish(&self, overview: &ModelOverview);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportUse {
    pub export_id: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct BundleOverview {
    pub bundle: Bundle,
    pub installed: bool,
    pub active: bool,
    pub partial_bytes: u64,
    /// Free space a download of it needs now.
    pub needed_bytes: u64,
    /// Unfinished exports made with this bundle's engine.
    pub exports: Vec<ExportUse>,
    pub voice_count: usize,
}

#[derive(Debug, Clone)]
pub struct ModelOverview {
    pub bundles: Vec<BundleOverview>,
    pub active_bundle: Option<String>,
    pub engine: EngineStatus,
    /// The last switch, when it failed.
    pub failed_switch: Option<FailedSwitch>,
    pub download: InstallState,
    pub free_bytes: Option<u64>,
    pub setup_dismissed: bool,
}

#[derive(Debug, Clone)]
pub enum DeleteOutcome {
    Deleted,
    /// Refused: these unfinished exports use the bundle.
    InUse(Vec<ExportUse>),
}

pub struct VoiceModelsDeps {
    pub manifest: Manifest,
    pub store: Arc<BundleStore>,
    pub prefs: PrefsStore,
    pub source: Arc<dyn ModelSource>,
    pub space: Arc<dyn FreeSpace>,
    pub engine: Arc<EngineHost>,
    pub sink: Arc<dyn StatusSink>,
    pub settings: InstallerSettings,
    /// How many voices a bundle offers (the speech adapter knows; every bundle has the same ones).
    pub voice_count: usize,
}

pub struct VoiceModels {
    installer: ModelInstaller,
    store: Arc<BundleStore>,
    prefs: PrefsStore,
    space: Arc<dyn FreeSpace>,
    engine: Arc<EngineHost>,
    sink: Arc<dyn StatusSink>,
    voice_count: usize,
    /// One activate or delete at a time (a click and a finished install can race), so the saved active bundle is
    /// always the one whose engine loads last, and a bundle being activated isn't deleted.
    switching: Mutex<()>,
    failed_switch: Mutex<Option<FailedSwitch>>,
}

/// The bundle to load at start: the active one if it is installed, else the first installed one (which becomes
/// active). `None` when nothing is installed, or when loading it ended the last runs: "Try again" loads it then.
pub fn startup_target(manifest: &Manifest, store: &BundleStore, prefs: &PrefsStore) -> Option<EngineTarget> {
    let active = prefs.get().active_bundle;
    let installed = |bundle: &&Bundle| store.installed(bundle).is_some();
    let bundle = manifest
        .bundles
        .iter()
        .filter(installed)
        .find(|bundle| active.as_deref() == Some(bundle.id.as_str()))
        .or_else(|| manifest.bundles.iter().find(installed))?;
    let interrupted_loads = prefs.get().interrupted_loads;
    if interrupted_loads > 0 {
        warn!(service = SERVICE, bundle_id = %bundle.id, interrupted_loads, "The last run ended while a speech engine was loading: killed, or an abort inside the engine");
    }
    if active.as_deref() != Some(bundle.id.as_str())
        && let Err(error) = prefs.update(|prefs| prefs.active_bundle = Some(bundle.id.clone()))
    {
        warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "Cannot save the active model");
    }
    if interrupted_loads >= MAX_INTERRUPTED_LOADS {
        warn!(service = SERVICE, bundle_id = %bundle.id, "Starting without the speech engine");
        return None;
    }
    Some(target(store, bundle))
}

/// Runs an engine load with a mark on disk: one that stays says at the next start that the load ended the app. Since the voice has a
/// program of its own that can't happen any more; the mark stays for one version, for a start after an older one.
pub fn marked_load<T>(prefs: &PrefsStore, load: impl FnOnce() -> T) -> T {
    let mark = |change: fn(&mut ModelPrefs)| {
        if let Err(error) = prefs.update(change) {
            warn!(service = SERVICE, error = %error, "Cannot save the mark of an engine load");
        }
    };
    mark(|prefs| prefs.interrupted_loads += 1);
    let loaded = load();
    mark(|prefs| prefs.interrupted_loads = 0);
    loaded
}

fn target(store: &BundleStore, bundle: &Bundle) -> EngineTarget {
    EngineTarget { bundle_id: bundle.id.clone(), choice: composition::engine_choice(store.bundle_dir(&bundle.id), bundle) }
}

impl VoiceModels {
    pub fn start(deps: VoiceModelsDeps) -> AppResult<Arc<Self>> {
        let VoiceModelsDeps { manifest, store, prefs, source, space, engine, sink, settings, voice_count } = deps;
        let events = Arc::new(InstallerEvents { models: OnceLock::new() });
        let installer =
            ModelInstaller::new(InstallerDeps { manifest, store: store.clone(), source, space: space.clone(), observer: events.clone(), settings })?;
        let models = Arc::new(Self { installer, store, prefs, space, engine, sink, voice_count, switching: Mutex::new(()), failed_switch: Mutex::default() });
        // Set before any job can run: none starts until a command arrives.
        let _ = events.models.set(Arc::downgrade(&models));
        let observer: Weak<dyn EngineStatusObserver> = Arc::downgrade(&models) as Weak<Self>;
        models.engine.set_status_observer(observer);
        Ok(models)
    }

    pub fn overview(&self) -> ModelOverview {
        self.overview_with(self.installer.state())
    }

    fn overview_with(&self, download: InstallState) -> ModelOverview {
        let prefs = self.prefs.get();
        let exports = self.unfinished_exports();
        let manifest = self.installer.manifest();
        // During a switch the engine is ahead of the saved choice.
        let active_bundle = self
            .engine
            .status()
            .bundle_id()
            .or(prefs.active_bundle)
            .filter(|id| manifest.bundle(id).is_ok_and(|bundle| self.store.installed(bundle).is_some()));
        let bundles = manifest
            .bundles
            .iter()
            .map(|bundle| BundleOverview {
                installed: self.store.installed(bundle).is_some(),
                active: active_bundle.as_deref() == Some(bundle.id.as_str()),
                partial_bytes: self.store.partial_bytes(&bundle.id),
                needed_bytes: self.installer.space_needed(bundle),
                exports: exports.iter().filter(|(engine_id, _)| *engine_id == bundle.engine_id).map(|(_, used)| used.clone()).collect(),
                voice_count: self.voice_count,
                bundle: bundle.clone(),
            })
            .filter(|overview| !overview.bundle.retired || overview.installed || overview.partial_bytes > 0 || download.is_about(&overview.bundle.id))
            .collect();
        let free_bytes = self.space.available_bytes(self.store.root()).inspect_err(|error| warn!(service = SERVICE, error = %error, "Free space unknown")).ok();
        ModelOverview {
            bundles,
            active_bundle,
            engine: self.engine.status(),
            failed_switch: lock(&self.failed_switch).clone(),
            download,
            free_bytes,
            setup_dismissed: prefs.setup_dismissed,
        }
    }

    /// (engine id, export) of every unfinished export; none while the engine reloads.
    fn unfinished_exports(&self) -> Vec<(String, ExportUse)> {
        let Some(services) = self.engine.services() else { return Vec::new() };
        match services.library.list_all_exports.run(&RequestContext::new(REQUEST_ID), ()) {
            Ok(exports) => exports
                .into_iter()
                .filter(|export| export.status.is_unfinished())
                .map(|export| (export.engine_id, ExportUse { export_id: export.id.to_string(), title: export.title }))
                .collect(),
            Err(error) => {
                warn!(service = SERVICE, error = %error, "Cannot list the exports");
                Vec::new()
            }
        }
    }

    fn publish(&self) {
        self.sink.publish(&self.overview());
    }

    /// Starts, resumes or retries a download. The bundle in use can't be downloaded again while its engine works.
    pub fn download(&self, bundle_id: &str) -> AppResult<()> {
        if self.engine.status() == (EngineStatus::Ready { bundle_id: Some(bundle_id.to_string()) }) {
            return Err(AppError::new(ErrorName::RequestInvalid).with_detail(format!("bundle {bundle_id} is installed and in use")));
        }
        self.installer.download(bundle_id)
    }

    pub fn pause(&self) {
        self.installer.pause();
    }

    pub fn cancel(&self) -> AppResult<()> {
        self.installer.cancel()
    }

    pub fn import(&self, path: PathBuf) -> AppResult<()> {
        self.installer.import(path)
    }

    /// Makes `bundle_id` the active bundle and loads its engine (blocking, seconds). Also "try again" after the
    /// engine failed. `ModelMissing` when it isn't installed.
    pub fn activate(&self, bundle_id: &str) -> AppResult<EngineStatus> {
        let _one_at_a_time = lock(&self.switching);
        let bundle = self.installer.manifest().bundle(bundle_id)?;
        if self.store.installed(bundle).is_none() {
            return Err(AppError::new(ErrorName::ModelMissing).with_detail(format!("bundle {bundle_id} is not installed")));
        }
        let ready = EngineStatus::Ready { bundle_id: Some(bundle_id.to_string()) };
        if self.engine.status() == ready {
            return Ok(ready);
        }
        let in_use = match self.engine.status() {
            EngineStatus::Ready { bundle_id: Some(id) } => self.installer.manifest().bundle(&id).ok().map(|bundle| target(&self.store, bundle)),
            _ => None,
        };
        *lock(&self.failed_switch) = None;
        info!(service = SERVICE, bundle_id, "Model activated");
        let reloaded = marked_load(&self.prefs, || self.engine.reload(&target(&self.store, bundle), in_use.as_ref(), &|| self.publish()));
        // Saved only now, so an app that ended during a switch starts with the model that worked.
        if reloaded.failed_switch.is_none()
            && let Err(error) = self.prefs.update(|prefs| prefs.active_bundle = Some(bundle_id.to_string()))
        {
            warn!(service = SERVICE, bundle_id, error = %error, "Cannot save the active model");
        }
        *lock(&self.failed_switch) = reloaded.failed_switch;
        self.publish();
        Ok(reloaded.status)
    }

    /// The active bundle can't be deleted (`RequestInvalid`); one that unfinished exports use is refused.
    pub fn delete(&self, bundle_id: &str) -> AppResult<DeleteOutcome> {
        let _one_at_a_time = lock(&self.switching);
        let bundle = self.installer.manifest().bundle(bundle_id)?;
        if self.prefs.get().active_bundle.as_deref() == Some(bundle_id) {
            return Err(AppError::new(ErrorName::RequestInvalid).with_detail(format!("bundle {bundle_id} is the active one")));
        }
        let in_use: Vec<ExportUse> = self.unfinished_exports().into_iter().filter(|(id, _)| *id == bundle.engine_id).map(|(_, used)| used).collect();
        if !in_use.is_empty() {
            info!(service = SERVICE, bundle_id, exports = in_use.len(), "Model delete refused: exports use it");
            return Ok(DeleteOutcome::InUse(in_use));
        }
        self.store.delete(bundle_id)?;
        lock(&self.failed_switch).take_if(|failed| failed.bundle_id == bundle_id);
        info!(service = SERVICE, bundle_id, "Model deleted");
        self.publish();
        Ok(DeleteOutcome::Deleted)
    }

    /// "Not now, just read": the first-run screen isn't shown again.
    pub fn dismiss_setup(&self) -> AppResult<()> {
        self.prefs.update(|prefs| prefs.setup_dismissed = true)?;
        info!(service = SERVICE, "Model setup dismissed");
        self.publish();
        Ok(())
    }

    /// A new bundle becomes active when none is usable; reinstalling the active one loads it again.
    fn on_installed(&self, bundle_id: &str) {
        let active = self.prefs.get().active_bundle;
        let active_usable =
            active.as_deref().and_then(|id| self.installer.manifest().bundle(id).ok()).is_some_and(|bundle| self.store.installed(bundle).is_some());
        if active_usable && active.as_deref() != Some(bundle_id) {
            self.publish();
            return;
        }
        if let Err(error) = self.activate(bundle_id) {
            warn!(service = SERVICE, bundle_id, error = %error, "Cannot activate the installed model");
        }
    }
}

impl EngineStatusObserver for VoiceModels {
    fn engine_status_changed(&self) {
        self.publish();
    }
}

/// The installer's observer; it holds the models weakly, since they own the installer.
struct InstallerEvents {
    models: OnceLock<Weak<VoiceModels>>,
}

impl InstallerEvents {
    fn models(&self) -> Option<Arc<VoiceModels>> {
        self.models.get().and_then(Weak::upgrade)
    }
}

impl InstallObserver for InstallerEvents {
    fn state_changed(&self, state: &InstallState) {
        if let Some(models) = self.models() {
            models.sink.publish(&models.overview_with(state.clone()));
        }
    }

    fn installed(&self, bundle_id: &str) {
        if let Some(models) = self.models() {
            models.on_installed(bundle_id);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
