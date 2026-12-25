//! Which engine makes a phone's clips: the engine the desktop has loaded when the
//! ids match (borrowed per item, never held across a reload), else a helper engine loaded from an installed bundle when
//! memory allows (unloaded after `HELPER_ENGINE_IDLE` without items), else a refusal naming the bundle to download.
//! The phone's engine id only ever selects a bundle in the desktop's own manifest.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lectrice_desktop_infra::models::{Bundle, Manifest};
use lectrice_desktop_infra::platform::helper::SystemMemory;
use lectrice_domain::{AppError, AppResult, ErrorName, SpeechEngine, SpeechRequest, VoiceId};
use lectrice_link::server::{ClipEngine, EngineProvider};
use lectrice_link::{EngineOffer, ItemError, Refusal};
use tracing::{info, warn};

use crate::engine_host::Lendable;

const SERVICE: &str = "helper_engines";
pub const HELPER_ENGINE_IDLE: Duration = Duration::from_secs(5 * 60);
const GIB: u64 = 1024 * 1024 * 1024;
/// A second engine costs ~0.35 GB loaded and ~0.7 GB once used.
const MIN_TOTAL_MEMORY: u64 = 8 * GIB;
const MIN_AVAILABLE_MEMORY: u64 = 3 * GIB / 2;

/// The desktop's loaded engine, as [`crate::engine_host::EngineHost`] lends it.
pub trait EngineLender: Send + Sync {
    fn lend(&self) -> Lendable;
}

/// Loads a bundle's engine without the CPU gate (the composition root's `load_bundle_engine`).
pub trait BundleEngineLoader: Send + Sync {
    fn is_installed(&self, bundle: &Bundle) -> bool;
    fn load(&self, bundle: &Bundle) -> AppResult<Arc<dyn SpeechEngine>>;
}

/// What every bundle's engine reports, offered and checked before a model is loaded. A loaded engine's own
/// `SpeechEngine::revision()` is what `Ready` reports and must match too.
#[derive(Debug, Clone)]
pub struct BundleEngineTraits {
    pub frontend_revision: String,
    pub sample_rate: u32,
}

pub struct HelperEnginesDeps {
    pub lender: Arc<dyn EngineLender>,
    pub loader: Arc<dyn BundleEngineLoader>,
    pub memory: Arc<dyn SystemMemory>,
    pub manifest: Manifest,
    pub traits: BundleEngineTraits,
    pub idle_unload: Duration,
}

struct Loaded {
    engine_id: String,
    engine: Arc<dyn SpeechEngine>,
    last_used: Instant,
}

#[derive(Default)]
struct SlotState {
    loaded: Option<Loaded>,
    /// When a helper engine couldn't be loaded or lost its voice.
    failed_at: Option<Instant>,
}

/// The one helper engine slot: a phone using another model than the desktop's.
struct Slot {
    state: Mutex<SlotState>,
    loader: Arc<dyn BundleEngineLoader>,
    memory: Arc<dyn SystemMemory>,
    idle_unload: Duration,
}

pub struct HelperEngines {
    lender: Arc<dyn EngineLender>,
    manifest: Manifest,
    traits: BundleEngineTraits,
    slot: Arc<Slot>,
}

impl HelperEngines {
    pub fn new(deps: HelperEnginesDeps) -> Self {
        let HelperEnginesDeps { lender, loader, memory, manifest, traits, idle_unload } = deps;
        Self { lender, manifest, traits, slot: Arc::new(Slot { state: Mutex::default(), loader, memory, idle_unload }) }
    }

    /// Lets the helper engine go after `idle_unload` without items; the next item loads it again.
    pub fn unload_idle(&self) {
        let mut state = self.slot.lock();
        if state.loaded.as_ref().is_some_and(|current| current.last_used.elapsed() >= self.slot.idle_unload) {
            let engine_id = state.loaded.take().map(|current| current.engine_id);
            info!(service = SERVICE, engine_id = engine_id.as_deref().unwrap_or_default(), "Helper engine unloaded after idling");
        }
    }

    fn bundle(&self, engine_id: &str) -> Option<&Bundle> {
        self.manifest.bundles.iter().find(|bundle| bundle.engine_id == engine_id)
    }
}

impl EngineProvider for HelperEngines {
    fn offers(&self) -> Vec<EngineOffer> {
        self.manifest
            .bundles
            .iter()
            .filter(|bundle| !bundle.retired || self.slot.loader.is_installed(bundle))
            .map(|bundle| EngineOffer {
                engine_id: bundle.engine_id.clone(),
                revision: self.traits.frontend_revision.clone(),
                installed: self.slot.loader.is_installed(bundle),
                sample_rate: self.traits.sample_rate,
            })
            .collect()
    }

    fn open(&self, engine_id: &str, revision: &str) -> Result<Arc<dyn ClipEngine>, Refusal> {
        let ours = || Refusal::RevisionMismatch { revision: self.traits.frontend_revision.clone() };
        if revision != self.traits.frontend_revision {
            return Err(ours());
        }
        match self.lender.lend() {
            Lendable::Engine(engine) if engine.id() == engine_id => {
                check_revision(engine.as_ref(), revision)?;
                return Ok(Arc::new(PhoneClipEngine::new(Source::Lent(self.lender.clone()), engine.as_ref())));
            }
            Lendable::Switching => return Err(Refusal::Busy),
            Lendable::Engine(_) | Lendable::Nothing => {}
        }
        // A model this computer doesn't know: the phone's app is newer.
        let bundle = self.bundle(engine_id).ok_or_else(ours)?;
        if !self.slot.loader.is_installed(bundle) {
            return Err(Refusal::ModelMissing { bundle_id: bundle.id.clone() });
        }
        let engine = self.slot.get_or_load(bundle).map_err(|refusal| {
            info!(service = SERVICE, engine_id, refusal = ?refusal, "No helper engine for a phone");
            refusal
        })?;
        check_revision(engine.as_ref(), revision)?;
        Ok(Arc::new(PhoneClipEngine::new(Source::Helper { slot: self.slot.clone(), bundle: Box::new(bundle.clone()) }, engine.as_ref())))
    }
}

/// The engine itself says which front end it has; a phone with another one gets no clips.
fn check_revision(engine: &dyn SpeechEngine, revision: &str) -> Result<(), Refusal> {
    if engine.revision() == revision {
        return Ok(());
    }
    Err(Refusal::RevisionMismatch { revision: engine.revision().to_string() })
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, SlotState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A voice that is lost isn't tried again for as long as an unused one would stay: the phones speak themselves meanwhile.
    fn give_up(&self) {
        *self.lock() = SlotState { loaded: None, failed_at: Some(Instant::now()) };
        warn!(service = SERVICE, "The helper engine lost its voice; phones speak themselves");
    }

    /// Loads under the lock, so two phones never load the same model twice.
    fn get_or_load(&self, bundle: &Bundle) -> Result<Arc<dyn SpeechEngine>, Refusal> {
        let mut state = self.lock();
        match state.loaded.as_mut() {
            Some(current) if current.engine_id == bundle.engine_id => {
                current.last_used = Instant::now();
                return Ok(current.engine.clone());
            }
            Some(current) if current.last_used.elapsed() < self.idle_unload => return Err(Refusal::Busy),
            _ => {}
        }
        if state.failed_at.is_some_and(|failed_at| failed_at.elapsed() < self.idle_unload) {
            return Err(Refusal::Busy);
        }
        *state = SlotState::default();
        // Unknown memory counts as too little. Windows can't read it yet (no safe call in the workspace), so there a
        // phone on another model than the desktop's is always told `Busy` and uses its own engine.
        if !self.memory.read().is_some_and(|memory| memory.total_bytes >= MIN_TOTAL_MEMORY && memory.available_bytes >= MIN_AVAILABLE_MEMORY) {
            return Err(Refusal::Busy);
        }
        let engine = self.loader.load(bundle).map_err(|error| {
            warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "Helper engine failed to load");
            state.failed_at = Some(Instant::now());
            Refusal::Busy
        })?;
        info!(service = SERVICE, bundle_id = %bundle.id, "Helper engine loaded for a phone");
        state.loaded = Some(Loaded { engine_id: bundle.engine_id.clone(), engine: engine.clone(), last_used: Instant::now() });
        Ok(engine)
    }
}

/// What `Ready` reports, taken when the session opens.
struct Description {
    engine_id: String,
    revision: String,
    sample_rate: u32,
    voices: Vec<String>,
}

impl Description {
    fn of(engine: &dyn SpeechEngine) -> Self {
        Self {
            engine_id: engine.id().to_string(),
            revision: engine.revision().to_string(),
            sample_rate: engine.sample_rate(),
            voices: engine.voices().into_iter().map(|voice| voice.id.to_string()).collect(),
        }
    }
}

/// Where a session's engine comes from for each item.
enum Source {
    /// The desktop's own engine, looked up every time: after a model switch it is gone, never kept alive.
    Lent(Arc<dyn EngineLender>),
    /// The helper engine, loaded again if it was unloaded while idle.
    Helper { slot: Arc<Slot>, bundle: Box<Bundle> },
}

struct PhoneClipEngine {
    source: Source,
    description: Description,
}

impl PhoneClipEngine {
    fn new(source: Source, engine: &dyn SpeechEngine) -> Self {
        Self { source, description: Description::of(engine) }
    }

    fn engine(&self) -> Option<Arc<dyn SpeechEngine>> {
        match &self.source {
            Source::Lent(lender) => match lender.lend() {
                Lendable::Engine(engine) if engine.id() == self.description.engine_id => Some(engine),
                _ => None,
            },
            Source::Helper { slot, bundle } => slot.get_or_load(bundle).ok(),
        }
    }
}

impl ClipEngine for PhoneClipEngine {
    fn engine_id(&self) -> String {
        self.description.engine_id.clone()
    }

    fn revision(&self) -> String {
        self.description.revision.clone()
    }

    fn sample_rate(&self) -> u32 {
        self.description.sample_rate
    }

    fn voices(&self) -> Vec<String> {
        self.description.voices.clone()
    }

    fn synthesize(&self, text: &str, voice_id: &str) -> Result<Vec<f32>, ItemError> {
        let engine = self.engine().ok_or_else(|| item_error(ErrorName::SpeechEngineUnavailable))?;
        engine.synthesize(SpeechRequest { text: text.to_string(), voice_id: VoiceId::new(voice_id) }).map(|audio| audio.samples).map_err(|error: AppError| {
            if error.primary() != ErrorName::SpeechEngineUnavailable {
                return item_error(error.primary());
            }
            // The desktop's own engine tells its host itself.
            if let Source::Helper { slot, .. } = &self.source {
                slot.give_up();
            }
            item_error(ErrorName::HelperBusy)
        })
    }
}

fn item_error(name: ErrorName) -> ItemError {
    ItemError { name: name.as_str().into(), code: name.spec().code }
}

#[cfg(test)]
mod tests;
