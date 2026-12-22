//! The running core and its engine reload: a model download, switch or "try again" loads another
//! engine without restarting the app. Two models are never in memory at once: the old services (and with them the
//! old engine) are gone before the new engine loads. Meanwhile the bridge holds the page's requests. Quitting lets the
//! services go the same way.
//!
//! An engine that can't load leaves the old one in use: too little memory refuses the switch before anything is touched,
//! and after any other failure the old one is loaded again.
//!
//! The phone helper may borrow the loaded engine through [`EngineHost::lend`], one
//! synthesis at a time and never across a reload: before one, the helper is told the engine is leaving, and the reload
//! waits until the engine's last borrowed use has ended.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant};

use axum::http::HeaderValue;
use lectrice_app::services::Services;
use lectrice_app::{RequestContext, UseCase};
use lectrice_domain::{ErrorName, PauseReason, SpeechEngine};
use tracing::{info, warn};

use crate::bridge::{Bridge, ClosedBridge};
use crate::composition::{self, Core, EngineChoice, EngineLoad, MemoryShortage, Storage};

const SERVICE: &str = "engine_host";
const RETIRE_REQUEST_ID: &str = "engine-retire";
/// How long a reload or quit waits for requests that still use the old services (a sentence being spoken).
const RELEASE_TIMEOUT: Duration = Duration::from_secs(30);
const RELEASE_POLL: Duration = Duration::from_millis(20);

/// `bundle_id` is `None` for the debug-only model folder (`LECTRICE_DEV_MODEL_DIR`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineStatus {
    Missing,
    Loading { bundle_id: Option<String> },
    Ready { bundle_id: Option<String> },
    Failed { bundle_id: Option<String>, error: ErrorName, shortage: Option<MemoryShortage> },
}

impl EngineStatus {
    pub fn bundle_id(&self) -> Option<String> {
        match self {
            Self::Missing => None,
            Self::Loading { bundle_id } | Self::Ready { bundle_id } | Self::Failed { bundle_id, .. } => bundle_id.clone(),
        }
    }
}

/// A switch that didn't work; the engine used before is in use again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedSwitch {
    pub bundle_id: String,
    pub shortage: Option<MemoryShortage>,
}

pub struct Reloaded {
    pub status: EngineStatus,
    pub failed_switch: Option<FailedSwitch>,
}

pub struct EngineTarget {
    pub bundle_id: String,
    pub choice: EngineChoice,
}

/// What the phone helper may borrow right now.
pub enum Lendable {
    /// The loaded engine without the CPU gate; hold it for one synthesis only.
    Engine(Arc<dyn SpeechEngine>),
    /// A reload is under way.
    Switching,
    Nothing,
}

/// Told before the loaded engine goes (a model switch), so the phones using it let go first.
pub trait EngineSwitchObserver: Send + Sync {
    fn engine_leaving(&self, engine_id: &str);
}

pub struct EngineHost {
    storage: Storage,
    /// `None` only while a reload swaps them.
    services: RwLock<Option<Services>>,
    status: Mutex<EngineStatus>,
    bridge: Arc<Bridge>,
    origin: HeaderValue,
    reloads: Mutex<()>,
    /// Weak, so the services alone keep the engine alive.
    lendable: RwLock<Option<Weak<dyn SpeechEngine>>>,
    switch_observer: OnceLock<Weak<dyn EngineSwitchObserver>>,
}

impl EngineHost {
    /// `bundle_id`: the bundle `core` was started with.
    pub fn new(core: Core, bundle_id: Option<String>, origin: HeaderValue) -> Self {
        let Core { storage, services, engine } = core;
        let lendable = engine.engine().map(|loaded| Arc::downgrade(&loaded.engine));
        let status = match engine {
            EngineLoad::NotChosen => EngineStatus::Missing,
            EngineLoad::Loaded(_) => EngineStatus::Ready { bundle_id },
            EngineLoad::Failed(failure) => EngineStatus::Failed { bundle_id, error: failure.error.primary(), shortage: failure.shortage },
        };
        let app = lectrice_api::app::build_app(composition::app_state(services.clone(), storage.running()), origin.clone());
        let bridge = Arc::new(Bridge::new(app).with_cancels(lectrice_api::app::build_cancel_app(storage.running(), origin.clone())));
        Self {
            storage,
            services: RwLock::new(Some(services)),
            status: Mutex::new(status),
            bridge,
            origin,
            reloads: Mutex::new(()),
            lendable: RwLock::new(lendable),
            switch_observer: OnceLock::new(),
        }
    }

    /// Set once, by the composition root, when the phone helper exists.
    pub fn set_switch_observer(&self, observer: Weak<dyn EngineSwitchObserver>) {
        if self.switch_observer.set(observer).is_err() {
            warn!(service = SERVICE, "Engine switch observer already set");
        }
    }

    pub fn lend(&self) -> Lendable {
        if matches!(self.status(), EngineStatus::Loading { .. }) {
            return Lendable::Switching;
        }
        match self.lendable.read().unwrap_or_else(PoisonError::into_inner).as_ref().and_then(Weak::upgrade) {
            Some(engine) => Lendable::Engine(engine),
            None => Lendable::Nothing,
        }
    }

    /// Stops lending the engine, tells the helper (`announce`), and returns it to wait for.
    fn stop_lending(&self, announce: bool) -> Option<Weak<dyn SpeechEngine>> {
        let leaving = self.lendable.write().unwrap_or_else(PoisonError::into_inner).take();
        let engine_id = leaving.as_ref().and_then(Weak::upgrade).map(|engine| engine.id().to_string());
        if let Some(engine_id) = engine_id.filter(|_| announce)
            && let Some(observer) = self.switch_observer.get().and_then(Weak::upgrade)
        {
            observer.engine_leaving(&engine_id);
        }
        leaving
    }

    pub fn bridge(&self) -> Arc<Bridge> {
        self.bridge.clone()
    }

    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    pub fn services(&self) -> Option<Services> {
        self.services.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Waits (seconds) for a reload under way, so it finds services; `None` only once the core has shut down. Call it
    /// outside async code.
    pub fn services_after_reload(&self) -> Option<Services> {
        let _no_reload = lock(&self.reloads);
        self.services()
    }

    pub fn status(&self) -> EngineStatus {
        lock(&self.status).clone()
    }

    /// Blocks for the whole load (seconds): call it off the main thread and outside async code. `changed` runs after
    /// each status change (loading, then ready or failed). `in_use`: the engine that works now, if any.
    pub fn reload(&self, target: &EngineTarget, in_use: Option<&EngineTarget>, changed: &dyn Fn()) -> Reloaded {
        let _one_at_a_time = lock(&self.reloads);
        let started = Instant::now();
        if let Some(in_use) = in_use
            && let Err(shortage) = self.storage.check_memory(&target.choice, in_use.choice.memory.held_bytes)
        {
            warn!(service = SERVICE, bundle_id = %target.bundle_id, shortage = ?shortage, "Not enough memory for the engine switch; nothing changed");
            return Reloaded { status: self.status(), failed_switch: Some(FailedSwitch { bundle_id: target.bundle_id.clone(), shortage: Some(shortage) }) };
        }
        *lock(&self.status) = EngineStatus::Loading { bundle_id: Some(target.bundle_id.clone()) };
        changed();

        // Phones on the old engine are told to go first; the reload then waits for their last item.
        let leaving = self.stop_lending(true);
        // Paused for the engine switch, so they continue by themselves once their engine is back.
        let mut gate = self.retire(PauseReason::EngineSwitch);
        let released = wait_released(leaving);

        let (engine, loaded, failed_switch) = self.load_or_go_back(target, in_use, released);
        let bundle_id = Some(loaded.bundle_id.clone());
        *self.lendable.write().unwrap_or_else(PoisonError::into_inner) = engine.engine().map(|loaded| Arc::downgrade(&loaded.engine));
        let (services, status) = match composition::assemble_services(&self.storage, engine.engine()) {
            Ok(services) => {
                let status = match &engine {
                    EngineLoad::Failed(failure) => EngineStatus::Failed { bundle_id, error: failure.error.primary(), shortage: failure.shortage },
                    _ => EngineStatus::Ready { bundle_id },
                };
                (Some(services), status)
            }
            Err(error) => {
                warn!(service = SERVICE, bundle_id = %target.bundle_id, error = %error, "Services failed to assemble with the new engine");
                let without_engine = composition::assemble_services(&self.storage, None)
                    .inspect_err(|error| warn!(service = SERVICE, error = %error, "Services failed to assemble without an engine"))
                    .ok();
                (without_engine, EngineStatus::Failed { bundle_id, error: error.primary(), shortage: None })
            }
        };
        if let Some(services) = &services {
            gate.set(lectrice_api::app::build_app(composition::app_state(services.clone(), self.storage.running()), self.origin.clone()));
        }
        *self.services.write().unwrap_or_else(PoisonError::into_inner) = services.clone();
        drop(gate);
        if let Some(services) = &services
            && let Err(error) = composition::resume_exports(services)
        {
            warn!(service = SERVICE, error = %error, "Cannot resume the exports after the engine reload");
        }

        info!(service = SERVICE, bundle_id = %target.bundle_id, status = ?status, reload_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX), "Engine reloaded");
        *lock(&self.status) = status.clone();
        changed();
        Reloaded { status, failed_switch }
    }

    /// Loads `target`, or else the engine that was `in_use` before; also says which of them it is. With the old engine
    /// `released`, the memory was checked already: the OS counts what the app keeps for its next engine as used.
    fn load_or_go_back<'a>(
        &self,
        target: &'a EngineTarget,
        in_use: Option<&'a EngineTarget>,
        released: bool,
    ) -> (EngineLoad, &'a EngineTarget, Option<FailedSwitch>) {
        let load = |choice: &EngineChoice| {
            if in_use.is_some() && released { composition::load_engine_unchecked(choice) } else { composition::load_chosen_engine(&self.storage, Some(choice)) }
        };
        let engine = load(&target.choice);
        let (EngineLoad::Failed(failure), Some(in_use)) = (&engine, in_use) else { return (engine, target, None) };
        warn!(service = SERVICE, bundle_id = %target.bundle_id, back_to = %in_use.bundle_id, "The engine switch failed; loading the engine used before");
        match load(&in_use.choice) {
            back @ EngineLoad::Loaded(_) => {
                let failed_switch = FailedSwitch { bundle_id: target.bundle_id.clone(), shortage: failure.shortage };
                (back, in_use, Some(failed_switch))
            }
            _ => (engine, target, None),
        }
    }

    /// Before the app quits: an import under way is cancelled, the exports are paused by the system (the next start resumes them) and the services let
    /// go, so the engine's threads have ended before the process does (exiting while the engine speaks aborts the
    /// process). The page's requests find no routes afterwards. Blocks for the sentence being spoken: call it off the
    /// main thread and outside async code.
    pub fn shut_down(&self) {
        // First: a reload under way waits for them, too.
        self.storage.openings().stop();
        let _one_at_a_time = lock(&self.reloads);
        let leaving = self.stop_lending(false);
        drop(self.retire(PauseReason::System));
        wait_released(leaving);
        info!(service = SERVICE, "Core shut down for quitting");
    }

    /// Pauses the exports, stops the read-ahead and waits until the services are let go. The bridge holds new
    /// requests until the returned gate is dropped, and has no routes until one is set.
    fn retire(&self, reason: PauseReason) -> ClosedBridge<'_> {
        let mut gate = self.bridge.close();
        let old = self.services.write().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(old) = &old {
            stop_work(old, reason);
        }
        gate.set(axum::Router::new());
        if let Some(old) = old {
            release(old);
        }
        gate
    }
}

fn stop_work(services: &Services, reason: PauseReason) {
    let ctx = RequestContext::new(RETIRE_REQUEST_ID);
    if let Some(exports) = &services.exports
        && let Err(error) = exports.pause_all.run(&ctx, reason)
    {
        warn!(service = SERVICE, reason = ?reason, error = %error, "Cannot pause the exports");
    }
    if let Some(speech) = &services.speech
        && let Err(error) = speech.stop_all_read_ahead.run(&ctx, ())
    {
        warn!(service = SERVICE, error = %error, "Cannot stop the read-ahead");
    }
}

/// Drops our copy and waits until requests still running have dropped theirs, so the old engine and the old export
/// runner are gone before the new ones start.
fn release(services: Services) {
    let library: Weak<_> = Arc::downgrade(&services.library);
    let speech = services.speech.as_ref().map(Arc::downgrade);
    let exports = services.exports.as_ref().map(Arc::downgrade);
    drop(services);
    let released = || {
        library.strong_count() == 0
            && speech.as_ref().is_none_or(|weak| weak.strong_count() == 0)
            && exports.as_ref().is_none_or(|weak| weak.strong_count() == 0)
    };
    let deadline = Instant::now() + RELEASE_TIMEOUT;
    while !released() {
        if Instant::now() >= deadline {
            warn!(service = SERVICE, timeout_s = RELEASE_TIMEOUT.as_secs(), "Old services still in use; loading the new engine anyway");
            return;
        }
        std::thread::sleep(RELEASE_POLL);
    }
}

/// Waits until the old engine is gone (a phone's item can still be made with it), so two models aren't loaded at once;
/// false when it still isn't.
fn wait_released(engine: Option<Weak<dyn SpeechEngine>>) -> bool {
    let Some(engine) = engine else { return true };
    let deadline = Instant::now() + RELEASE_TIMEOUT;
    while engine.strong_count() > 0 {
        if Instant::now() >= deadline {
            warn!(service = SERVICE, timeout_s = RELEASE_TIMEOUT.as_secs(), "Old engine still in use; going on anyway");
            return false;
        }
        std::thread::sleep(RELEASE_POLL);
    }
    true
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
