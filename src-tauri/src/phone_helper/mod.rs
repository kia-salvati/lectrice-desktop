//! "Let my phone use this computer": runs the `lectrice-link` server while the
//! setting is on and the computer is on a network the user allowed, advertises it there, keeps
//! the computer from idling to sleep while a phone's items are being made, and tells the window what is going on.
//!
//! Enabling is the consent for the current network; on any other network nothing listens or advertises until the
//! user picks "Use on this network too". The server binds only that network's addresses, never `0.0.0.0`. The
//! network is checked again every `network_check` (which also covers a resume from sleep). Logs carry ids, counts
//! and errors: never a device name, a code or sentence text.

mod engines;
pub mod status;

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use lectrice_desktop_infra::link::{Advertisement, Advertiser, Advertising, FsIdentityStore, FsPeerStore, HelperSettings, HelperSettingsStore};
use lectrice_desktop_infra::models::Manifest;
use lectrice_desktop_infra::platform::helper::{CurrentNetwork, FirewallCheck, FirewallNotice, NetworkIdentity, typed_computer_name};
use lectrice_desktop_infra::platform::power::{AwakeReason, SleepHold, SleepInhibitor};
use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_link::limits::Timing;
use lectrice_link::server::{CpuGate, EngineProvider, Server, ServerConfig, ServerDeps, ServerEvent, ServerObserver};
use lectrice_link::{ByeReason, LinkError, PeerId, Refusal};
use tracing::{info, warn};

pub use engines::{BundleEngineLoader, BundleEngineTraits, EngineLender, HELPER_ENGINE_IDLE, HelperEngines, HelperEnginesDeps};
use status::{Listening, ModelRequest, Network, Notice, PairedPhoneDto, Pairing, PhoneHelperStatus, PhoneState, UpdateSide, VersionMismatch, iso_time};

use crate::engine_host::EngineSwitchObserver;

const SERVICE: &str = "phone_helper";
/// Ports below this need root on Linux.
const MIN_PORT: u16 = 1024;
const NETWORK_CHECK: Duration = Duration::from_secs(10);
/// The idle-sleep hold outlives the last item by this much.
const SLEEP_RELEASE: Duration = Duration::from_secs(2 * 60);
/// At most 2 status events per second.
const MIN_PUBLISH_GAP: Duration = Duration::from_millis(500);
/// How often the status thread checks that the helper still exists.
const PUMP_CHECK: Duration = Duration::from_secs(1);
/// A server that was told to stop lets go of its port within a fraction of a second.
const PORT_RELEASE: Duration = Duration::from_secs(3);
const STOP_POLL: Duration = Duration::from_millis(10);

/// Where the status goes whenever it changes (the window, as the `phone-helper` event).
pub trait StatusSink: Send + Sync {
    fn publish(&self, status: &PhoneHelperStatus);
}

/// Starts a voice-model download the user agreed to ahead ("Download voices my phone needs").
pub trait PhoneModelDownloads: Send + Sync {
    fn download(&self, bundle_id: &str) -> AppResult<()>;
}

/// The engines phones may use. A phone's engine is loaded when its session opens (`EngineProvider::open`, before
/// `Ready`); the idle helper engine is let go on the housekeeping tick once no phone is connected.
pub trait PhoneEngines: EngineProvider {
    fn unload_idle(&self);
}

impl PhoneEngines for HelperEngines {
    fn unload_idle(&self) {
        HelperEngines::unload_idle(self);
    }
}

pub struct HelperPlatform {
    pub network: Arc<dyn NetworkIdentity>,
    pub firewall: Arc<dyn FirewallCheck>,
    pub sleep: Arc<dyn SleepInhibitor>,
    pub advertiser: Arc<dyn Advertiser>,
}

#[derive(Debug, Clone, Copy)]
pub struct HelperTimings {
    pub link: Timing,
    pub network_check: Duration,
    pub sleep_release: Duration,
    pub min_publish_gap: Duration,
}

impl Default for HelperTimings {
    fn default() -> Self {
        Self { link: Timing::default(), network_check: NETWORK_CHECK, sleep_release: SLEEP_RELEASE, min_publish_gap: MIN_PUBLISH_GAP }
    }
}

pub struct PhoneHelperDeps {
    pub settings: HelperSettingsStore,
    pub peers: Arc<FsPeerStore>,
    pub identity: FsIdentityStore,
    pub engines: Arc<dyn PhoneEngines>,
    pub gate: Arc<CpuGate>,
    pub platform: HelperPlatform,
    pub manifest: Manifest,
    pub downloads: Arc<dyn PhoneModelDownloads>,
    pub sink: Arc<dyn StatusSink>,
    pub app_version: String,
    /// The cleaned OS host name, until the user names the computer.
    pub default_computer_name: String,
    pub timings: HelperTimings,
    /// Tests only: phones on this machine (the app refuses loopback peers).
    pub allow_loopback: bool,
}

struct Running {
    server: Server,
    advertising: Option<Box<dyn Advertising>>,
    /// This computer's, as advertised.
    peer_id: PeerId,
    network: CurrentNetwork,
    /// The port setting it was started with (the real port differs when that one was taken).
    port_setting: u16,
    port_moved: bool,
    addresses: Vec<SocketAddr>,
}

/// What a failed start was tried with, so it isn't retried every tick for nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StartKey {
    addresses: Vec<Ipv4Addr>,
    port: u16,
}

#[derive(Debug, Default, Clone, Copy)]
struct Activity {
    queued: usize,
    making: bool,
}

impl Activity {
    const fn busy(self) -> bool {
        self.queued > 0 || self.making
    }
}

#[derive(Default)]
struct HelperState {
    network: Option<CurrentNetwork>,
    starting: bool,
    failed: Option<StartKey>,
    firewall: Option<FirewallNotice>,
    /// Counts the servers: this is the one that `sessions` is about.
    server: u64,
    /// Phones with a session now.
    sessions: HashMap<PeerId, Activity>,
    model_request: Option<ModelRequest>,
    /// "Not now", until the app restarts.
    dismissed_models: HashSet<String>,
    version_mismatch: Option<VersionMismatch>,
    busy: bool,
    sleep: Option<SleepHold>,
    /// The hold was asked for; the desktop hasn't answered yet.
    asking_for_hold: bool,
    idle_since: Option<Instant>,
}

/// Wakes the status thread; it sends the latest status, then waits `min_publish_gap` (so changes coalesce).
#[derive(Default)]
struct Pump {
    dirty: Mutex<bool>,
    wake: Condvar,
}

impl Pump {
    fn mark(&self) {
        *lock(&self.dirty) = true;
        self.wake.notify_one();
    }
}

pub struct PhoneHelper {
    settings: HelperSettingsStore,
    peers: Arc<FsPeerStore>,
    identity: FsIdentityStore,
    engines: Arc<dyn PhoneEngines>,
    gate: Arc<CpuGate>,
    platform: HelperPlatform,
    manifest: Manifest,
    downloads: Arc<dyn PhoneModelDownloads>,
    sink: Arc<dyn StatusSink>,
    app_version: String,
    default_computer_name: String,
    timings: HelperTimings,
    allow_loopback: bool,
    me: Weak<PhoneHelper>,
    /// One start or stop at a time.
    lifecycle: Mutex<()>,
    running: Mutex<Option<Running>>,
    /// Servers that were told to stop and wait for the sentence that is being made for a phone. Nobody gets it any more.
    ending: Mutex<Vec<JoinHandle<()>>>,
    state: Mutex<HelperState>,
    pump: Arc<Pump>,
    quitting: AtomicBool,
    /// Housekeeping rounds done, so a test can wait for rounds instead of guessing a time.
    #[cfg(test)]
    ticks: std::sync::atomic::AtomicUsize,
}

impl PhoneHelper {
    /// Starts the housekeeping and status threads; the first network check (and the server, when the setting is on)
    /// follows at once on the housekeeping thread.
    pub fn start(deps: PhoneHelperDeps) -> AppResult<Arc<Self>> {
        let PhoneHelperDeps {
            settings,
            peers,
            identity,
            engines,
            gate,
            platform,
            manifest,
            downloads,
            sink,
            app_version,
            default_computer_name,
            timings,
            allow_loopback,
        } = deps;
        let helper = Arc::new_cyclic(|me| Self {
            settings,
            peers,
            identity,
            engines,
            gate,
            platform,
            manifest,
            downloads,
            sink,
            app_version,
            default_computer_name,
            timings,
            allow_loopback,
            me: me.clone(),
            lifecycle: Mutex::new(()),
            running: Mutex::new(None),
            ending: Mutex::default(),
            state: Mutex::new(HelperState::default()),
            pump: Arc::new(Pump::default()),
            quitting: AtomicBool::new(false),
            #[cfg(test)]
            ticks: std::sync::atomic::AtomicUsize::new(0),
        });
        spawn("phone-helper-tick", housekeeping_loop(Arc::downgrade(&helper)))?;
        spawn("phone-helper-status", status_loop(Arc::downgrade(&helper), helper.pump.clone()))?;
        Ok(helper)
    }

    pub fn status(&self) -> PhoneHelperStatus {
        let settings = self.settings.get();
        let enabled = settings.phone_helper_enabled;
        let (network, starting, failed, firewall, sessions, model_request, version_mismatch) = {
            let state = lock(&self.state);
            (
                state.network.clone(),
                state.starting,
                state.failed.is_some(),
                state.firewall.clone(),
                state.sessions.clone(),
                state.model_request.clone(),
                state.version_mismatch.clone(),
            )
        };
        let (listening, addresses, pairing, port_moved) = match lock(&self.running).as_ref() {
            Some(running) => (
                Listening::Ready,
                running.addresses.iter().map(ToString::to_string).collect(),
                Pairing::from_status(running.server.pairing_status(), SystemTime::now()),
                running.port_moved,
            ),
            None if starting => (Listening::Starting, Vec::new(), Pairing::None, false),
            None if enabled && failed => (Listening::Failed, Vec::new(), Pairing::None, false),
            None => (Listening::Off, Vec::new(), Pairing::None, false),
        };
        let notice = match &network {
            _ if !enabled => None,
            None => Some(Notice::NoNetwork),
            Some(_) if port_moved => Some(Notice::PortInUse { port: settings.port }),
            Some(_) => firewall.map(Notice::from),
        };
        let network = match &network {
            None => Network::None,
            Some(current) if is_allowed(current, &settings) => Network::Allowed { name: None },
            Some(_) => Network::Other { name: None },
        };
        let phones = self
            .peers
            .list()
            .into_iter()
            .map(|phone| {
                let state = match sessions.get(&phone.record.peer_id) {
                    Some(activity) if activity.busy() => PhoneState::Making,
                    Some(_) => PhoneState::Connected,
                    None => PhoneState::Offline,
                };
                PairedPhoneDto {
                    peer_id: phone.record.peer_id.to_string(),
                    name: phone.record.name,
                    state,
                    last_seen_at: phone.last_seen_at.and_then(iso_time),
                }
            })
            .collect();
        PhoneHelperStatus {
            enabled,
            listening,
            computer_name: self.computer_name(&settings),
            addresses,
            notice,
            network,
            phones,
            pairing,
            model_request,
            version_mismatch,
            download_voices_for_phone: settings.download_voices_for_phone,
            port: settings.port,
        }
    }

    /// Turning it on allows the current network (the user's consent).
    pub fn set_enabled(&self, enabled: bool) -> AppResult<()> {
        let network = self.platform.network.current();
        self.settings.update(|settings| {
            settings.phone_helper_enabled = enabled;
            if enabled && let Some(current) = &network {
                allow(settings, &current.id);
            }
        })?;
        info!(service = SERVICE, enabled, "Phone helper switched");
        self.refresh();
        Ok(())
    }

    /// "Use on this network too".
    pub fn allow_this_network(&self) -> AppResult<()> {
        match self.platform.network.current() {
            Some(current) => {
                self.settings.update(|settings| allow(settings, &current.id))?;
                info!(service = SERVICE, "Network allowed for the phone helper");
            }
            None => return Err(AppError::new(ErrorName::RequestInvalid).with_detail("no network to allow")),
        }
        self.refresh();
        Ok(())
    }

    /// "Pair a phone", also "New code".
    pub fn pair_start(&self) -> AppResult<()> {
        match lock(&self.running).as_ref() {
            Some(running) => running.server.start_pairing().map_err(link_error)?,
            None => return Err(AppError::new(ErrorName::RequestInvalid).with_detail("the phone helper isn't listening")),
        };
        self.pump.mark();
        Ok(())
    }

    pub fn pair_cancel(&self) {
        if let Some(running) = lock(&self.running).as_ref() {
            running.server.cancel_pairing();
        }
        self.pump.mark();
    }

    /// Unknown ids are ignored (the list may have changed meanwhile).
    pub fn forget(&self, peer_id: &str) -> AppResult<()> {
        let Some(phone) = self.peers.find_by_id(peer_id) else { return Ok(()) };
        let peer_id = phone.record.peer_id;
        match lock(&self.running).as_ref() {
            Some(running) => running.server.forget(&peer_id).map(drop),
            None => lectrice_link::PeerStore::remove(self.peers.as_ref(), &peer_id).map(drop),
        }
        .map_err(link_error)?;
        lock(&self.state).sessions.remove(&peer_id);
        info!(service = SERVICE, peer = peer_id.short(), "Phone forgotten");
        self.pump.mark();
        Ok(())
    }

    /// `RequestInvalid` unless 1–40 characters with nothing hidden.
    pub fn rename(&self, name: &str) -> AppResult<()> {
        let name = typed_computer_name(name).ok_or_else(|| AppError::new(ErrorName::RequestInvalid).with_detail("not a computer name"))?;
        let settings = self.settings.update(|settings| settings.computer_name = Some(name.clone()))?;
        if let Some(running) = lock(&self.running).as_mut() {
            running.server.set_computer_name(name.clone());
            if let Some(advertising) = running.advertising.take() {
                advertising.stop();
            }
            let port = running.addresses.first().map_or(settings.port, SocketAddr::port);
            running.advertising = self.advertise(&name, &running.peer_id, &running.network, port);
        }
        info!(service = SERVICE, "Computer renamed for phones");
        self.pump.mark();
        Ok(())
    }

    pub fn set_download_voices(&self, on: bool) -> AppResult<()> {
        self.settings.update(|settings| settings.download_voices_for_phone = on)?;
        self.pump.mark();
        Ok(())
    }

    /// `RequestInvalid` outside 1024–65535. A running helper moves to the new port.
    pub fn set_port(&self, port: u16) -> AppResult<()> {
        if port < MIN_PORT {
            return Err(AppError::new(ErrorName::RequestInvalid).with_detail(format!("port {port} is reserved")));
        }
        self.settings.update(|settings| settings.port = port)?;
        info!(service = SERVICE, port, "Phone helper port set");
        self.refresh();
        Ok(())
    }

    /// "Not now": hidden until the app restarts.
    pub fn dismiss_model_request(&self) {
        let mut state = lock(&self.state);
        if let Some(request) = state.model_request.take() {
            state.dismissed_models.insert(request.bundle_id);
        }
        drop(state);
        self.pump.mark();
    }

    pub fn dismiss_version_mismatch(&self) {
        lock(&self.state).version_mismatch = None;
        self.pump.mark();
    }

    /// Whether a phone has a session now (the close dialog says so).
    pub fn has_active_session(&self) -> bool {
        !lock(&self.state).sessions.is_empty()
    }

    /// Before the app exits: `Bye(quit)` to every phone, then nothing starts again. Doesn't wait for a phone's sentence, see [`Self::wait_ended`].
    pub fn quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        let _one_at_a_time = lock(&self.lifecycle);
        if let Some(running) = lock(&self.running).take() {
            self.stop_running(running, ByeReason::Quit);
        }
    }

    /// Waits until the stopped servers have ended: at once when no sentence is being made, so end the voice first. False when one still
    /// runs after `limit`.
    pub fn wait_ended(&self, limit: Duration) -> bool {
        let ending = std::mem::take(&mut *lock(&self.ending));
        wait_for(limit, || ending.iter().all(JoinHandle::is_finished))
    }

    /// Starts, keeps or stops the server for the current setting and network. Blocks while it starts or stops.
    fn refresh(&self) {
        let _one_at_a_time = lock(&self.lifecycle);
        if self.quitting.load(Ordering::SeqCst) {
            return;
        }
        let settings = self.settings.get();
        let network = self.platform.network.current();
        lock(&self.state).network = network.clone();
        let wanted = network.filter(|current| settings.phone_helper_enabled && is_allowed(current, &settings));

        // `running` is only held for quick looks: `status()` needs it, and a start or stop takes seconds. The
        // lifecycle lock keeps this the only start or stop.
        let old = {
            let mut running = lock(&self.running);
            let unchanged = matches!((running.as_ref(), wanted.as_ref()), (Some(now), Some(next)) if now.network == *next && now.port_setting == settings.port);
            if unchanged {
                return;
            }
            running.take()
        };
        if let Some(old) = old {
            self.stop_running(old, ByeReason::HelperOff);
        }
        let Some(network) = wanted else {
            lock(&self.state).failed = None;
            self.pump.mark();
            return;
        };
        let key = StartKey { addresses: network.addresses.clone(), port: settings.port };
        if lock(&self.state).failed.as_ref() == Some(&key) {
            return;
        }
        lock(&self.state).starting = true;
        self.pump.mark();
        let started = self.start_running(&settings, &network);
        let interface = network.interface.clone();
        let first_listen = !settings.listened_before;
        let port = match started {
            Ok(started) => {
                let port = started.addresses.first().map(SocketAddr::port);
                *lock(&self.running) = Some(started);
                lock(&self.state).failed = None;
                port
            }
            Err(error) => {
                warn!(service = SERVICE, error = %error, "Phone helper failed to start");
                lock(&self.state).failed = Some(key);
                None
            }
        };
        lock(&self.state).starting = false;
        self.pump.mark();

        if let Some(port) = port {
            if first_listen && let Err(error) = self.settings.update(|settings| settings.listened_before = true) {
                warn!(service = SERVICE, error = %error, "Cannot save the helper's first listen");
            }
            // Runs OS tools: after the start, outside the locks the status needs.
            let firewall = self.platform.firewall.check(port, &interface, first_listen);
            lock(&self.state).firewall = firewall;
            self.pump.mark();
        }
    }

    fn start_running(&self, settings: &HelperSettings, network: &CurrentNetwork) -> AppResult<Running> {
        let keys = self.identity.load_or_create()?;
        let peer_id = keys.peer_id();
        let (listeners, port_moved) = bind(&network.addresses, settings.port)
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot listen for phones").with_source(error))?;
        let computer_name = self.computer_name(settings);
        let observer: Arc<dyn ServerObserver> = Arc::new(Observer { helper: self.me.clone(), server: lock(&self.state).server });
        let engines: Arc<dyn EngineProvider> = self.engines.clone();
        let deps = ServerDeps { keys, peers: self.peers.clone(), engines, gate: self.gate.clone(), observer };
        let config = ServerConfig {
            computer_name: computer_name.clone(),
            app_version: self.app_version.clone(),
            timing: self.timings.link,
            allow_loopback: self.allow_loopback,
        };
        let server = Server::start(listeners, deps, config).map_err(link_error)?;
        let addresses = server.local_addresses().to_vec();
        let port = addresses.first().map_or(settings.port, SocketAddr::port);
        let advertising = self.advertise(&computer_name, &peer_id, network, port);
        info!(service = SERVICE, port, port_moved, addresses = addresses.len(), "Phone helper listening");
        Ok(Running { server, advertising, peer_id, network: network.clone(), port_setting: settings.port, port_moved, addresses })
    }

    /// A failure here only costs discovery: the phone can still use the address the tab shows.
    fn advertise(&self, computer_name: &str, peer_id: &PeerId, network: &CurrentNetwork, port: u16) -> Option<Box<dyn Advertising>> {
        let advertisement =
            Advertisement { instance_name: computer_name.to_string(), peer_id: peer_id.to_string(), port, addresses: network.addresses.clone() };
        self.platform.advertiser.start(&advertisement).inspect_err(|error| warn!(service = SERVICE, error = %error, "Cannot advertise to phones")).ok()
    }

    /// Says goodbye to the phones and frees the port. The server itself ends on a thread of its own: it waits for the sentence that is
    /// being made, which can take most of a minute.
    fn stop_running(&self, running: Running, reason: ByeReason) {
        let Running { server, advertising, addresses, .. } = running;
        if let Some(advertising) = advertising {
            advertising.stop();
        }
        {
            let mut state = lock(&self.state);
            state.server += 1;
            state.sessions.clear();
            state.firewall = None;
            state.busy = false;
            state.sleep = None;
            state.idle_since = None;
        }
        let stop = move || {
            server.shutdown(reason);
            info!(service = SERVICE, reason = ?reason, "Phone helper stopped");
        };
        match thread::Builder::new().name("phone-helper-stop".into()).spawn(stop) {
            Ok(thread) => {
                let mut ending = lock(&self.ending);
                ending.retain(|thread| !thread.is_finished());
                ending.push(thread);
            }
            // The server went with the closure, so it has ended.
            Err(error) => warn!(service = SERVICE, error = %error, "No thread to stop the phone helper on"),
        }
        if !wait_for(PORT_RELEASE, || !addresses.iter().any(is_in_use)) {
            warn!(service = SERVICE, "The phone helper's port isn't free yet");
        }
    }

    fn computer_name(&self, settings: &HelperSettings) -> String {
        settings.computer_name.clone().unwrap_or_else(|| self.default_computer_name.clone())
    }

    /// The state while it is about this server. One that was told to stop goes on for a moment, and its phones can be with the next one by then.
    fn state_of(&self, server: u64) -> Option<MutexGuard<'_, HelperState>> {
        Some(lock(&self.state)).filter(|state| state.server == server)
    }

    fn on_event(self: &Arc<Self>, server: u64, event: ServerEvent) {
        match event {
            ServerEvent::Pairing(_) => {}
            ServerEvent::SessionStarted { peer, .. } => {
                self.touch(&peer.peer_id);
                if let Some(mut state) = self.state_of(server) {
                    state.sessions.insert(peer.peer_id, Activity::default());
                }
            }
            ServerEvent::SessionEnded { peer_id, .. } => {
                self.touch(&peer_id);
                if let Some(mut state) = self.state_of(server) {
                    state.sessions.remove(&peer_id);
                }
            }
            ServerEvent::Activity { peer_id, queued, making } => {
                if let Some(mut state) = self.state_of(server)
                    && let Some(activity) = state.sessions.get_mut(&peer_id)
                {
                    *activity = Activity { queued, making };
                }
            }
            ServerEvent::Refused { peer_id, phone_app_version, refusal } => self.on_refused(&peer_id, &phone_app_version, refusal),
        }
        self.update_sleep();
        self.pump.mark();
    }

    fn touch(&self, peer_id: &PeerId) {
        if let Err(error) = self.peers.touch(peer_id) {
            warn!(service = SERVICE, peer = peer_id.short(), error = %error, "Cannot save when the phone was seen");
        }
    }

    fn on_refused(&self, peer_id: &PeerId, phone_app_version: &str, refusal: Refusal) {
        let phone_name = self.peers.find_by_id(peer_id.as_str()).map(|phone| phone.record.name).unwrap_or_default();
        match refusal {
            Refusal::ModelMissing { bundle_id } => {
                let Ok(bundle) = self.manifest.bundle(&bundle_id) else { return };
                if self.settings.get().download_voices_for_phone {
                    match self.downloads.download(&bundle.id) {
                        Ok(()) => info!(service = SERVICE, bundle_id = %bundle.id, "Downloading the voice a phone needs"),
                        Err(error) => warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "Cannot download the voice a phone needs"),
                    }
                    return;
                }
                let mut state = lock(&self.state);
                if !state.dismissed_models.contains(&bundle.id) {
                    state.model_request = Some(ModelRequest {
                        bundle_id: bundle.id.clone(),
                        display_name: bundle.name.clone(),
                        model_name: bundle.model_name.clone(),
                        download_bytes: bundle.archive_bytes,
                        phone_name,
                    });
                }
            }
            Refusal::RevisionMismatch { .. } => {
                let update = UpdateSide::for_versions(phone_app_version, &self.app_version);
                lock(&self.state).version_mismatch = Some(VersionMismatch { update, phone_name });
            }
            Refusal::Busy => {}
        }
    }

    /// Held from the first queued item; released `sleep_release` after the last one (on the housekeeping tick).
    fn update_sleep(self: &Arc<Self>) {
        let mut state = lock(&self.state);
        let busy = state.sessions.values().any(|activity| activity.busy());
        if busy && !state.busy {
            state.idle_since = None;
            if state.sleep.is_none() && !state.asking_for_hold {
                // The desktop may take seconds to answer. Neither the phone's sentence nor the status waits for it.
                let helper = self.clone();
                state.asking_for_hold = spawn("phone-awake", move || helper.hold_sleep())
                    .inspect_err(|error| warn!(service = SERVICE, error = %error, "Cannot hold off idle sleep"))
                    .is_ok();
            }
        } else if !busy && state.busy {
            state.idle_since = Some(Instant::now());
        }
        state.busy = busy;
    }

    fn hold_sleep(&self) {
        let hold = self.platform.sleep.hold(AwakeReason::PhoneSpeech);
        let mut state = lock(&self.state);
        state.asking_for_hold = false;
        match hold {
            // It may be over by now; then the hold ends here.
            Ok(hold) if state.busy || state.idle_since.is_some() => state.sleep = Some(hold),
            Ok(_) => {}
            Err(error) => warn!(service = SERVICE, error = %error, "Cannot hold off idle sleep"),
        }
    }

    fn release_sleep_when_idle(&self) {
        let mut state = lock(&self.state);
        if state.idle_since.is_some_and(|since| since.elapsed() >= self.timings.sleep_release) {
            state.idle_since = None;
            if state.sleep.take().is_some() {
                info!(service = SERVICE, "Idle sleep allowed again");
            }
        }
    }

    #[cfg(test)]
    fn holds_sleep(&self) -> bool {
        lock(&self.state).sleep.is_some()
    }
}

impl EngineSwitchObserver for PhoneHelper {
    fn engine_leaving(&self, engine_id: &str) {
        if let Some(running) = lock(&self.running).as_ref() {
            running.server.close_sessions_using(engine_id, ByeReason::EngineSwitch);
        }
    }
}

struct Observer {
    helper: Weak<PhoneHelper>,
    server: u64,
}

impl ServerObserver for Observer {
    fn changed(&self, event: ServerEvent) {
        if let Some(helper) = self.helper.upgrade() {
            helper.on_event(self.server, event);
        }
    }
}

fn is_allowed(network: &CurrentNetwork, settings: &HelperSettings) -> bool {
    settings.allowed_networks.contains(&network.id)
}

fn allow(settings: &mut HelperSettings, network_id: &str) {
    if !settings.allowed_networks.iter().any(|id| id == network_id) {
        settings.allowed_networks.push(network_id.to_string());
    }
}

/// The same port on every address; a free one when the chosen port is taken (the status says so).
fn bind(addresses: &[Ipv4Addr], port: u16) -> io::Result<(Vec<TcpListener>, bool)> {
    let (&first, rest) = addresses.split_first().ok_or_else(|| io::Error::new(io::ErrorKind::AddrNotAvailable, "no address to listen on"))?;
    let (listener, moved) = match TcpListener::bind((first, port)) {
        Ok(listener) => (listener, false),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => (TcpListener::bind((first, 0))?, true),
        Err(error) => return Err(error),
    };
    let port = listener.local_addr()?.port();
    let mut listeners = vec![listener];
    for &address in rest {
        listeners.push(TcpListener::bind((address, port))?);
    }
    Ok((listeners, moved))
}

/// The registry name the link's error ends in (5001–5006). A failure of the desktop's own stores keeps the store's
/// name (a full disk stays `StorageFull`); other local I/O is `Internal`.
fn link_error(error: LinkError) -> AppError {
    let name = match &error {
        LinkError::Io(io) => io.get_ref().and_then(|inner| inner.downcast_ref::<AppError>()).map_or(ErrorName::Internal, AppError::primary),
        other => ErrorName::from_name(other.name().as_str()).unwrap_or(ErrorName::Internal),
    };
    AppError::new(name).with_detail("the helper link failed").with_source(error)
}

fn is_in_use(address: &SocketAddr) -> bool {
    TcpListener::bind(address).is_err_and(|error| error.kind() == io::ErrorKind::AddrInUse)
}

/// False when it isn't so after `limit`.
fn wait_for(limit: Duration, is_so: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while !is_so() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(STOP_POLL);
    }
    true
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> AppResult<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
        .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot start a phone helper thread").with_source(error))
}

fn housekeeping_loop(helper: Weak<PhoneHelper>) -> impl FnOnce() + Send + 'static {
    move || {
        loop {
            let Some(current) = helper.upgrade() else { return };
            if current.quitting.load(Ordering::SeqCst) {
                return;
            }
            current.refresh();
            // A connected phone (playing, or paused for a while) keeps its engine loaded, so the sentence it asks for
            // after a long pause or a jump isn't a cold load. Its own idle close ends the session first.
            if !current.has_active_session() {
                current.engines.unload_idle();
            }
            current.release_sleep_when_idle();
            #[cfg(test)]
            current.ticks.fetch_add(1, Ordering::SeqCst);
            let pause = current.timings.network_check;
            drop(current);
            thread::sleep(pause);
        }
    }
}

fn status_loop(helper: Weak<PhoneHelper>, pump: Arc<Pump>) -> impl FnOnce() + Send + 'static {
    move || {
        loop {
            let mut dirty = lock(&pump.dirty);
            while !*dirty {
                if helper.strong_count() == 0 {
                    return;
                }
                dirty = pump.wake.wait_timeout(dirty, PUMP_CHECK).unwrap_or_else(PoisonError::into_inner).0;
            }
            *dirty = false;
            drop(dirty);
            let Some(current) = helper.upgrade() else { return };
            current.sink.publish(&current.status());
            let gap = current.timings.min_publish_gap;
            drop(current);
            thread::sleep(gap);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
pub(crate) mod tests;
