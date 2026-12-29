//! The helper end to end over loopback: the real lifecycle, server, stores and status, with fake OS adapters and a
//! fake engine; the phone is `lectrice_link::client`. Sentences are invented, never book text.

use std::io::Write;
use std::net::SocketAddr;
use std::sync::atomic::AtomicUsize;
use std::sync::{Condvar, Mutex, OnceLock};

use lectrice_app::speech::{SpeechPriority, SynthesisGate};
use lectrice_desktop_infra::CpuGateTurns;
use lectrice_domain::{Audio, SpeechEngine, SpeechRequest, Voice, VoiceId};
use lectrice_infra::SystemClock;
use lectrice_link::client::{ClientConfig, ClientEvent, ClosedReason, Session, pair};
use lectrice_link::server::{ClipEngine, SessionEnd};
use lectrice_link::testing::{Faults, FaultyLink, RawPhone};
use lectrice_link::{ClientMessage, EngineOffer, Item, ItemError, LinkError, Make, Open, PairingCode, PairingFailure, ServerMessage, StaticKeys};
use tempfile::TempDir;

use super::*;
use crate::test_support::FakeSleep;

const ENGINE_ID: &str = "kokoro-v1.0-lectrice-fast-v1";
const MISSING_ENGINE_ID: &str = "kokoro-v1.0";
const MISSING_BUNDLE_ID: &str = "kokoro-en-v1_0-fp32";
const REVISION: &str = "sherpa-onnx-1.13.8/kokoro-1";
const SAMPLE_RATE: u32 = 24_000;
const VOICE: &str = "af_heart";
const HOME: &str = "gw-02:1a:2b:3c:4d:5e";
const CAFE: &str = "gw-02:00:00:00:00:01";
const COMPUTER_VERSION: &str = "0.4.0";
const PHONE_NAME: &str = "Test phone";
/// In every invented sentence, so the log check can look for it.
const SENTENCE_MARK: &str = "garden path";
const OWN_MARK: &str = "OWN";
const WAIT: Duration = Duration::from_secs(10);

fn sentence(item_id: u32) -> String {
    format!("Sentence number {item_id} is about a small {SENTENCE_MARK}.")
}

fn samples_for(text: &str) -> Vec<f32> {
    (0..2_400 + text.len() * 100).map(|index| (index as f32 * 0.05).sin() * 0.3).collect()
}

fn link_timing() -> Timing {
    Timing {
        handshake: Duration::from_secs(3),
        ping_every: Duration::from_millis(200),
        dead_after: Duration::from_secs(2),
        write_stall: Duration::from_secs(2),
    }
}

/// Every log line of the test process (set once), to prove no sentence text, name or code reaches the log.
fn captured_logs() -> &'static Arc<Mutex<Vec<u8>>> {
    static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = Arc::new(Mutex::new(Vec::new()));
        let writer = logs.clone();
        let subscriber =
            tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(move || LogWriter(writer.clone())).finish();
        tracing::subscriber::set_global_default(subscriber).expect("no other global subscriber in the tests");
        logs
    })
}

struct LogWriter(Arc<Mutex<Vec<u8>>>);

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn assert_logs_are_clean(code: Option<&str>) {
    let logs = String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned();
    assert!(logs.contains("Phone helper listening"), "the capture works");
    assert!(!logs.contains(SENTENCE_MARK), "sentence text in the log");
    assert!(!logs.contains(PHONE_NAME), "a device name in the log");
    if let Some(code) = code {
        assert!(!logs.contains(code), "the pairing code in the log");
    }
}

fn wait_until(condition: impl FnMut() -> bool) -> bool {
    wait_until_within(WAIT, condition)
}

fn wait_until_within(limit: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    condition()
}

/// The order things were made in, the phones' items and the desktop's own speech alike.
type MadeLog = Arc<Mutex<Vec<String>>>;

struct FakeClipEngine {
    delay: Duration,
    made: MadeLog,
}

impl ClipEngine for FakeClipEngine {
    fn engine_id(&self) -> String {
        ENGINE_ID.into()
    }

    fn revision(&self) -> String {
        REVISION.into()
    }

    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn voices(&self) -> Vec<String> {
        vec![VOICE.into()]
    }

    fn synthesize(&self, text: &str, _voice_id: &str) -> Result<Vec<f32>, ItemError> {
        thread::sleep(self.delay);
        self.made.lock().unwrap().push(text.to_string());
        Ok(samples_for(text))
    }
}

struct FakeEngines {
    engine: Arc<FakeClipEngine>,
    /// Housekeeping ticks that let the idle helper engine go.
    unloads: Arc<AtomicUsize>,
}

impl EngineProvider for FakeEngines {
    fn offers(&self) -> Vec<EngineOffer> {
        vec![EngineOffer { engine_id: ENGINE_ID.into(), revision: REVISION.into(), installed: true, sample_rate: SAMPLE_RATE }]
    }

    fn open(&self, engine_id: &str, revision: &str) -> Result<Arc<dyn ClipEngine>, Refusal> {
        match (engine_id, revision) {
            (ENGINE_ID, REVISION) => Ok(self.engine.clone()),
            (MISSING_ENGINE_ID, _) => Err(Refusal::ModelMissing { bundle_id: MISSING_BUNDLE_ID.into() }),
            _ => Err(Refusal::RevisionMismatch { revision: REVISION.into() }),
        }
    }
}

impl PhoneEngines for FakeEngines {
    fn unload_idle(&self) {
        self.unloads.fetch_add(1, Ordering::SeqCst);
    }
}

/// The desktop's own engine, behind the same gate as in the app.
struct OwnEngine {
    made: MadeLog,
}

impl SpeechEngine for OwnEngine {
    fn id(&self) -> &str {
        ENGINE_ID
    }

    fn voices(&self) -> Vec<Voice> {
        Vec::new()
    }

    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn synthesize(&self, _request: SpeechRequest) -> AppResult<Audio> {
        self.made.lock().unwrap().push(OWN_MARK.into());
        Ok(Audio { samples: vec![0.0; 10], sample_rate: SAMPLE_RATE })
    }

    fn revision(&self) -> &str {
        REVISION
    }
}

struct FakeNetwork(Mutex<Option<CurrentNetwork>>);

impl FakeNetwork {
    fn on(id: &str) -> Option<CurrentNetwork> {
        Some(CurrentNetwork { id: id.into(), interface: "lo".into(), addresses: vec![Ipv4Addr::LOCALHOST] })
    }
}

impl NetworkIdentity for FakeNetwork {
    fn current(&self) -> Option<CurrentNetwork> {
        self.0.lock().unwrap().clone()
    }
}

struct OpenFirewall;

impl FirewallCheck for OpenFirewall {
    fn check(&self, _port: u16, _interface: &str, _first_listen: bool) -> Option<FirewallNotice> {
        None
    }
}

#[derive(Default)]
struct FakeAdvertiser {
    started: Mutex<Vec<Advertisement>>,
    live: Arc<AtomicUsize>,
    /// While true, a start waits: the helper stays in `Starting`.
    stalled: Mutex<bool>,
    unstalled: Condvar,
}

impl FakeAdvertiser {
    fn stall(&self, stalled: bool) {
        *self.stalled.lock().unwrap() = stalled;
        self.unstalled.notify_all();
    }
}

struct FakeAdvertising(Arc<AtomicUsize>);

impl Advertising for FakeAdvertising {
    fn stop(self: Box<Self>) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Advertiser for FakeAdvertiser {
    fn start(&self, advertisement: &Advertisement) -> AppResult<Box<dyn Advertising>> {
        drop(self.unstalled.wait_while(self.stalled.lock().unwrap(), |stalled| *stalled).unwrap());
        self.started.lock().unwrap().push(advertisement.clone());
        self.live.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeAdvertising(self.live.clone())))
    }
}

#[derive(Default)]
struct FakeDownloads(Mutex<Vec<String>>);

impl PhoneModelDownloads for FakeDownloads {
    fn download(&self, bundle_id: &str) -> AppResult<()> {
        self.0.lock().unwrap().push(bundle_id.into());
        Ok(())
    }
}

#[derive(Default)]
struct Sink(Mutex<usize>);

impl StatusSink for Sink {
    fn publish(&self, _status: &PhoneHelperStatus) {
        *self.0.lock().unwrap() += 1;
    }
}

pub(crate) struct Desk {
    pub(crate) helper: Arc<PhoneHelper>,
    _root: TempDir,
    made: MadeLog,
    unloads: Arc<AtomicUsize>,
    gate: Arc<CpuGate>,
    network: Arc<FakeNetwork>,
    sleep: Arc<FakeSleep>,
    advertiser: Arc<FakeAdvertiser>,
    downloads: Arc<FakeDownloads>,
    sink: Arc<Sink>,
}

impl Desk {
    fn start(item_delay: Duration) -> Self {
        let made: MadeLog = Arc::default();
        let unloads = Arc::new(AtomicUsize::new(0));
        let engine = Arc::new(FakeClipEngine { delay: item_delay, made: made.clone() });
        let engines = Arc::new(FakeEngines { engine, unloads: unloads.clone() });
        Self { made, unloads, ..Self::with_engines(engines, Arc::new(CpuGate::new())) }
    }

    /// Whose clips aren't in `made`.
    pub(crate) fn with_engines(engines: Arc<dyn PhoneEngines>, gate: Arc<CpuGate>) -> Self {
        captured_logs();
        let root = tempfile::tempdir().unwrap();
        let link_dir = root.path().join("link");
        let settings = HelperSettingsStore::open(&link_dir);
        // Any free port, so the tests can run side by side.
        settings.update(|settings| settings.port = 0).unwrap();
        let network = Arc::new(FakeNetwork(Mutex::new(FakeNetwork::on(HOME))));
        let sleep = Arc::new(FakeSleep::default());
        let advertiser = Arc::new(FakeAdvertiser::default());
        let downloads = Arc::new(FakeDownloads::default());
        let sink = Arc::new(Sink::default());
        let helper = PhoneHelper::start(PhoneHelperDeps {
            settings,
            peers: Arc::new(FsPeerStore::open(&link_dir, Arc::new(SystemClock))),
            identity: FsIdentityStore::new(&link_dir),
            engines,
            gate: gate.clone(),
            platform: HelperPlatform { network: network.clone(), firewall: Arc::new(OpenFirewall), sleep: sleep.clone(), advertiser: advertiser.clone() },
            manifest: Manifest::builtin().unwrap(),
            downloads: downloads.clone(),
            sink: sink.clone(),
            app_version: COMPUTER_VERSION.into(),
            default_computer_name: "Test laptop".into(),
            timings: HelperTimings {
                link: link_timing(),
                network_check: Duration::from_millis(50),
                sleep_release: Duration::from_millis(100),
                min_publish_gap: Duration::from_millis(10),
            },
            allow_loopback: true,
        })
        .unwrap();
        Self { helper, _root: root, made: Arc::default(), unloads: Arc::default(), gate, network, sleep, advertiser, downloads, sink }
    }

    /// Turns the helper on and returns where it listens.
    pub(crate) fn enable(&self) -> SocketAddr {
        self.helper.set_enabled(true).unwrap();
        assert!(wait_until(|| self.helper.status().listening == Listening::Ready));
        self.helper.status().addresses[0].parse().unwrap()
    }

    /// Waits until the housekeeping loop has run `rounds` more times.
    fn wait_ticks(&self, rounds: usize) {
        let target = self.helper.ticks.load(Ordering::SeqCst) + rounds;
        assert!(wait_until(|| self.helper.ticks.load(Ordering::SeqCst) >= target), "the housekeeping loop stopped");
    }

    /// Whether a sentence is being made for a phone now.
    pub(crate) fn is_making(&self) -> bool {
        lock(&self.helper.running).as_ref().is_some_and(|running| running.server.sessions().iter().any(|session| session.making))
    }

    fn phone_state(&self) -> PhoneState {
        self.helper.status().phones[0].state
    }

    fn code(&self) -> String {
        self.helper.pair_start().unwrap();
        match self.helper.status().pairing {
            Pairing::Showing { code, .. } => code,
            other => panic!("no code showing: {other:?}"),
        }
    }
}

pub(crate) struct Phone {
    keys: StaticKeys,
    config: ClientConfig,
    computer_key: [u8; 32],
}

impl Phone {
    pub(crate) fn pair(desk: &Desk, address: SocketAddr, app_version: &str) -> (Self, String) {
        let keys = StaticKeys::generate().unwrap();
        let config = ClientConfig { device_name: PHONE_NAME.into(), app_version: app_version.into(), timing: link_timing(), allow_loopback: true };
        let code = desk.code();
        let paired = pair(address, &PairingCode::parse(&code).unwrap(), &keys, &config).unwrap();
        (Self { keys, config, computer_key: paired.peer.static_public }, code)
    }

    fn connect(&self, address: SocketAddr) -> Session {
        Session::connect(address, &self.keys, &self.computer_key, &self.config).unwrap()
    }

    pub(crate) fn open_session(&self, address: SocketAddr) -> Session {
        let session = self.connect(address);
        session.open(open_request(ENGINE_ID, REVISION), WAIT).unwrap();
        session
    }
}

fn open_request(engine_id: &str, revision: &str) -> Open {
    Open { engine_id: engine_id.into(), revision: revision.into(), voice_ids: vec![VOICE.into()] }
}

fn make(session: &Session, batch_id: u32, item_ids: impl IntoIterator<Item = u32>) {
    let items = item_ids.into_iter().map(|item_id| Item { item_id, voice_id: VOICE.into(), text: sentence(item_id), urgent: false }).collect();
    session.make(Make { batch_id, items }).unwrap();
}

fn closed_reason(session: &Session) -> ClosedReason {
    last_events(session).1
}

/// What the phone still heard, and how the session ended.
pub(crate) fn last_events(session: &Session) -> (Vec<ClientEvent>, ClosedReason) {
    let deadline = Instant::now() + WAIT;
    let mut heard = Vec::new();
    while Instant::now() < deadline {
        match session.next_event(deadline.saturating_duration_since(Instant::now())) {
            Some(ClientEvent::Closed(reason)) => return (heard, reason),
            Some(ClientEvent::Load(_)) | None => {}
            Some(event) => heard.push(event),
        }
    }
    panic!("the session didn't close");
}

#[test]
fn a_paired_phone_gets_all_100_clips() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let status = desk.helper.status();
    assert!(status.enabled && status.notice.is_none());
    assert_eq!(status.network, Network::Allowed { name: None });
    let advertised = desk.advertiser.started.lock().unwrap().clone();
    assert_eq!(advertised.len(), 1);
    assert_eq!((advertised[0].instance_name.as_str(), advertised[0].port, advertised[0].peer_id.len()), ("Test laptop", address.port(), 16));

    let (phone, code) = Phone::pair(&desk, address, "0.4.0");
    assert!(wait_until(|| matches!(desk.helper.status().pairing, Pairing::Paired { .. })));
    let session = phone.open_session(address);
    assert!(wait_until(|| desk.helper.status().phones.first().is_some_and(|phone| phone.state == PhoneState::Connected)));

    for (batch_id, first) in (1..=100).step_by(32).enumerate() {
        make(&session, u32::try_from(batch_id).unwrap(), first..=(first + 31).min(100));
    }
    let mut clips = Vec::new();
    while clips.len() < 100 {
        match session.next_event(WAIT).expect("a clip within the wait") {
            ClientEvent::Clip { item_id, samples, sample_rate, .. } => {
                assert_eq!((sample_rate, samples.len()), (SAMPLE_RATE, samples_for(&sentence(item_id)).len()));
                clips.push(item_id);
            }
            ClientEvent::Load(_) => {}
            other => panic!("{other:?}"),
        }
    }
    clips.sort_unstable();
    assert_eq!(clips, (1..=100).collect::<Vec<_>>());
    assert_eq!(desk.sleep.held(), 1, "idle sleep held while making");
    assert!(wait_until(|| !desk.helper.holds_sleep()), "and let go after the queue emptied");

    session.close(ByeReason::Idle);
    assert!(wait_until(|| desk.helper.status().phones[0].state == PhoneState::Offline));
    let phones = desk.helper.status().phones;
    assert_eq!(phones[0].name, PHONE_NAME);
    assert!(phones[0].last_seen_at.is_some());
    assert!(*desk.sink.0.lock().unwrap() > 0, "the window was told");
    desk.helper.quit();
    assert_logs_are_clean(Some(&code));
}

#[test]
fn a_desktop_that_hangs_holds_up_neither_a_phones_sentence_nor_the_status_nor_quitting() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);
    let hangs = desk.sleep.answers.lock().unwrap();

    make(&session, 1, [1]);
    let clip = (0..10).find_map(|_| match session.next_event(WAIT) {
        Some(ClientEvent::Clip { item_id, .. }) => Some(item_id),
        _ => None,
    });

    assert_eq!(clip, Some(1));
    assert!(wait_until(|| desk.sleep.asked() == 1));
    let started = Instant::now();
    assert_eq!(desk.helper.status().phones.len(), 1);
    desk.helper.quit();
    assert!(started.elapsed() < WAIT);
    drop(hangs);
    assert!(wait_until(|| desk.sleep.held() == 0 && !desk.helper.holds_sleep()), "a hold that comes too late is given back");
}

#[test]
fn the_desktops_own_speech_goes_before_queued_phone_items() {
    let desk = Desk::start(Duration::from_millis(30));
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);
    let own = OwnEngine { made: desk.made.clone() };
    let turns = CpuGateTurns::new(desk.gate.clone());

    make(&session, 1, 1..=20);
    assert!(wait_until(|| !desk.made.lock().unwrap().is_empty()));
    let made_before = desk.made.lock().unwrap().len();
    turns.with_turn(SpeechPriority::Now, &mut || {
        own.synthesize(SpeechRequest { text: "The desktop's own sentence.".into(), voice_id: VoiceId::new(VOICE) }).unwrap();
    });

    let made = desk.made.lock().unwrap().clone();
    let own_turn = made.iter().position(|text| text == OWN_MARK).unwrap();
    assert!(own_turn <= made_before + 1, "only the item being made went first: {own_turn} vs {made_before}");
    assert!(own_turn < 20, "phone items were still queued");
    desk.helper.quit();
}

#[test]
fn a_model_switch_ends_the_phones_session_on_that_engine() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);

    desk.helper.engine_leaving(ENGINE_ID);

    assert_eq!(closed_reason(&session), ClosedReason::Bye(ByeReason::EngineSwitch));
    desk.helper.quit();
}

/// A phone's engine is loaded when its session opens and isn't let go while the phone stays connected (a long
/// pause would otherwise make the next sentence a cold load); without a phone it idles out as before.
#[test]
fn a_connected_phone_keeps_its_engine_loaded() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    assert!(wait_until(|| desk.unloads.load(Ordering::SeqCst) > 0), "with no phone connected the idle engine may go");

    let session = phone.open_session(address);
    assert!(wait_until(|| desk.helper.has_active_session()));
    desk.wait_ticks(1);
    let before = desk.unloads.load(Ordering::SeqCst);
    desk.wait_ticks(3);

    assert_eq!(desk.unloads.load(Ordering::SeqCst), before, "no idle unload while the phone is connected");
    session.close(ByeReason::Idle);
    assert!(wait_until(|| desk.unloads.load(Ordering::SeqCst) > before), "idle unloads again once the phone has gone");
    desk.helper.quit();
}

#[test]
fn the_status_shows_starting_while_the_server_starts() {
    let desk = Arc::new(Desk::start(Duration::ZERO));
    desk.advertiser.stall(true);
    let enabling = {
        let desk = desk.clone();
        thread::spawn(move || desk.helper.set_enabled(true))
    };

    assert!(wait_until(|| desk.helper.status().listening == Listening::Starting), "the status isn't blocked by the start");
    desk.advertiser.stall(false);
    enabling.join().unwrap().unwrap();
    assert!(wait_until(|| desk.helper.status().listening == Listening::Ready));
    desk.helper.quit();
}

#[test]
fn a_start_that_cannot_listen_shows_failed_and_is_not_retried_for_nothing() {
    let desk = Desk::start(Duration::ZERO);
    // A documentation-only address: never this computer's, so nothing can listen on it.
    let unreachable = CurrentNetwork { id: HOME.into(), interface: "lo".into(), addresses: vec![Ipv4Addr::new(192, 0, 2, 1)] };
    *desk.network.0.lock().unwrap() = Some(unreachable);

    desk.helper.set_enabled(true).unwrap();

    assert_eq!(desk.helper.status().listening, Listening::Failed);
    desk.wait_ticks(2);
    assert_eq!(desk.helper.status().listening, Listening::Failed);
    assert!(desk.advertiser.started.lock().unwrap().is_empty());
    *desk.network.0.lock().unwrap() = FakeNetwork::on(HOME);
    assert!(wait_until(|| desk.helper.status().listening == Listening::Ready), "a new network is tried again");
    desk.helper.quit();
}

#[test]
fn link_errors_keep_their_registry_names() {
    assert_eq!(link_error(LinkError::PairingFailed(PairingFailure::WrongCode)).primary(), ErrorName::HelperPairingFailed);
    assert_eq!(link_error(LinkError::NotPaired).primary(), ErrorName::HelperNotPaired);
    assert_eq!(link_error(LinkError::Timeout("handshake")).primary(), ErrorName::HelperUnreachable);
    let full = AppError::new(ErrorName::StorageFull).with_detail("cannot write peers.json");
    assert_eq!(link_error(LinkError::Io(io::Error::other(full))).primary(), ErrorName::StorageFull, "a store's error keeps its name");
    assert_eq!(link_error(LinkError::Io(io::Error::from(io::ErrorKind::PermissionDenied))).primary(), ErrorName::Internal);
}

#[test]
fn quitting_says_bye_and_nothing_starts_again() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);
    assert!(wait_until(|| desk.helper.has_active_session()));

    desk.helper.quit();

    assert_eq!(closed_reason(&session), ClosedReason::Bye(ByeReason::Quit));
    desk.helper.refresh();
    assert_eq!(desk.helper.status().listening, Listening::Off);
    assert!(!desk.helper.has_active_session());
}

#[test]
fn turning_the_helper_off_says_bye_and_stops_advertising() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);

    desk.helper.set_enabled(false).unwrap();

    assert_eq!(closed_reason(&session), ClosedReason::Bye(ByeReason::HelperOff));
    let status = desk.helper.status();
    assert_eq!((status.enabled, status.listening, status.addresses.len()), (false, Listening::Off, 0));
    assert_eq!(desk.advertiser.live.load(Ordering::SeqCst), 0);
    assert!(Session::connect(address, &phone.keys, &phone.computer_key, &phone.config).is_err());
    assert!(matches!(desk.helper.pair_start().unwrap_err().primary(), ErrorName::RequestInvalid));
    desk.helper.quit();
}

/// How long the voice needs for a sentence, and how long a person waits for a switch.
const LONG_SENTENCE: Duration = Duration::from_secs(4);
const PROMPTLY: Duration = Duration::from_secs(2);

#[test]
fn turning_the_helper_off_doesnt_wait_for_a_phones_sentence_and_its_port_is_free_for_the_next_time() {
    let desk = Desk::start(LONG_SENTENCE);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    desk.helper.set_port(address.port()).unwrap();
    assert_eq!(desk.helper.status().notice, None, "its own old port is no port of somebody else");
    let session = phone.open_session(address);
    make(&session, 1, [1]);
    assert!(wait_until(|| desk.is_making()));

    let started = Instant::now();
    desk.helper.set_enabled(false).unwrap();

    assert!(started.elapsed() < PROMPTLY, "{:?}", started.elapsed());
    assert_eq!(last_events(&session), (Vec::new(), ClosedReason::Bye(ByeReason::HelperOff)));
    assert_eq!((desk.helper.status().listening, desk.phone_state()), (Listening::Off, PhoneState::Offline));

    desk.helper.set_enabled(true).unwrap();
    assert_eq!((desk.helper.status().listening, desk.helper.status().notice), (Listening::Ready, None));
    let session = phone.open_session(address);
    make(&session, 1, [2]);
    let clip = (0..10).find_map(|_| match session.next_event(WAIT) {
        Some(ClientEvent::Clip { item_id, .. }) => Some(item_id),
        _ => None,
    });
    assert_eq!(clip, Some(2), "one after the other: the sentence nobody wants any more is over");
    assert!(desk.helper.has_active_session());
    desk.helper.quit();
    assert!(desk.helper.wait_ended(WAIT));
}

/// A server that was told to stop goes on for a moment, and its phones can be with the next one by then.
#[test]
fn an_older_server_says_nothing_about_the_phones_of_the_next_one() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let older = lock(&desk.helper.state).server;
    desk.helper.set_enabled(false).unwrap();
    let address = desk.enable();
    let _session = phone.open_session(address);
    assert!(wait_until(|| desk.phone_state() == PhoneState::Connected));
    let peer_id = PeerId::of(phone.keys.public());

    desk.helper.on_event(older, ServerEvent::Activity { peer_id: peer_id.clone(), queued: 3, making: true });
    assert_eq!(desk.phone_state(), PhoneState::Connected);
    desk.helper.on_event(older, ServerEvent::SessionEnded { peer_id, end: SessionEnd::Silent });

    assert_eq!(desk.phone_state(), PhoneState::Connected);
    assert!(desk.helper.has_active_session());
    desk.helper.quit();
}

/// The Wi-Fi of a phone drops and comes back: it connects anew before the computer has noticed the end of the old connection.
#[test]
fn a_phone_that_comes_back_is_shown_kept_awake_for_and_asked_about_until_it_leaves() {
    let desk = Desk::start(Duration::from_millis(700));
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let line = FaultyLink::start(address).unwrap();
    let old = phone.open_session(line.address());
    make(&old, 1, [1]);
    assert!(wait_until(|| desk.is_making()));
    line.set(Faults { stall: true, ..Faults::default() });

    let session = phone.open_session(address);
    make(&session, 1, [2, 3]);

    assert!(wait_until(|| desk.made.lock().unwrap().contains(&sentence(2))));
    assert_eq!((desk.phone_state(), desk.helper.has_active_session()), (PhoneState::Making, true));
    assert_eq!(desk.sleep.held(), 1);
    assert!(wait_until(|| desk.phone_state() == PhoneState::Connected), "all three are made");
    // Longer than the old connection can stay unnoticed.
    assert!(!wait_until_within(link_timing().dead_after, || !desk.helper.has_active_session()), "it is connected and taken for gone");
    assert!(wait_until(|| !desk.helper.holds_sleep()), "it is connected and asks for nothing");

    session.close(ByeReason::Idle);
    assert!(wait_until(|| desk.phone_state() == PhoneState::Offline && !desk.helper.has_active_session()));
    desk.helper.quit();
}

#[test]
fn another_network_stops_the_helper_until_the_user_allows_it() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);

    *desk.network.0.lock().unwrap() = FakeNetwork::on(CAFE);

    assert_eq!(closed_reason(&session), ClosedReason::Bye(ByeReason::HelperOff));
    assert!(wait_until(|| desk.helper.status().network == Network::Other { name: None }));
    assert_eq!(desk.helper.status().listening, Listening::Off);
    assert_eq!(desk.advertiser.live.load(Ordering::SeqCst), 0, "nothing advertised on a network the user didn't allow");

    desk.helper.allow_this_network().unwrap();

    let status = desk.helper.status();
    assert_eq!((status.listening, status.network), (Listening::Ready, Network::Allowed { name: None }));
    assert_eq!(desk.helper.settings.get().allowed_networks, [HOME, CAFE]);

    *desk.network.0.lock().unwrap() = None;
    assert!(wait_until(|| desk.helper.status().notice == Some(Notice::NoNetwork)));
    desk.helper.quit();
}

#[test]
fn a_missing_model_and_an_older_computer_show_in_the_status() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.9.0");
    let session = phone.connect(address);

    let missing = session.open(open_request(MISSING_ENGINE_ID, REVISION), WAIT);
    assert!(matches!(missing, Err(LinkError::ModelMissing { ref bundle_id }) if bundle_id == MISSING_BUNDLE_ID), "{missing:?}");
    assert!(wait_until(|| desk.helper.status().model_request.is_some()));
    let request = desk.helper.status().model_request.unwrap();
    assert_eq!(
        (request.bundle_id.as_str(), request.display_name.as_str(), request.model_name.as_str(), request.download_bytes, request.phone_name.as_str()),
        (MISSING_BUNDLE_ID, "Full quality", "Kokoro 82M v1.0", 349_906_910, PHONE_NAME)
    );
    desk.helper.dismiss_model_request();
    let _ = session.open(open_request(MISSING_ENGINE_ID, REVISION), WAIT);

    // The session's refusals are handled in order: once this one shows, the second "model missing" was handled too.
    let _ = session.open(open_request(ENGINE_ID, "sherpa-onnx-2.0.0/kokoro-2"), WAIT);
    assert!(wait_until(|| desk.helper.status().version_mismatch.is_some()));
    assert_eq!(desk.helper.status().model_request, None, "\"Not now\" holds");
    assert_eq!(desk.helper.status().version_mismatch, Some(VersionMismatch { update: UpdateSide::Computer, phone_name: PHONE_NAME.into() }));
    desk.helper.dismiss_version_mismatch();
    assert_eq!(desk.helper.status().version_mismatch, None);

    desk.helper.set_download_voices(true).unwrap();
    let _ = session.open(open_request(MISSING_ENGINE_ID, REVISION), WAIT);
    assert!(wait_until(|| *desk.downloads.0.lock().unwrap() == [MISSING_BUNDLE_ID]));
    desk.helper.quit();
}

#[test]
fn forgetting_and_renaming_reach_the_server_and_the_store() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let session = phone.open_session(address);

    assert_eq!(desk.helper.rename("\u{202e}evil").unwrap_err().primary(), ErrorName::RequestInvalid);
    desk.helper.rename("  Sam's laptop ").unwrap();
    assert_eq!(desk.helper.status().computer_name, "Sam's laptop");
    assert_eq!(desk.advertiser.started.lock().unwrap().last().unwrap().instance_name, "Sam's laptop");
    assert_eq!(desk.advertiser.live.load(Ordering::SeqCst), 1);
    assert_eq!(desk.helper.set_port(80).unwrap_err().primary(), ErrorName::RequestInvalid);

    let peer_id = desk.helper.status().phones[0].peer_id.clone();
    desk.helper.forget(&peer_id).unwrap();

    assert_eq!(closed_reason(&session), ClosedReason::Bye(ByeReason::Unpaired));
    assert!(desk.helper.status().phones.is_empty());
    assert!(matches!(Session::connect(address, &phone.keys, &phone.computer_key, &phone.config), Err(LinkError::NotPaired)));
    desk.helper.quit();
}

// ---- Malicious peers ----

const STRANGER_NAME: &str = "Stranger phone";

fn raw_session(phone: &Phone, address: SocketAddr) -> RawPhone {
    let (raw, answer) = RawPhone::connect(address, &phone.keys, &phone.computer_key, PHONE_NAME).unwrap();
    assert!(matches!(answer, ServerMessage::Welcome(_)), "{answer:?}");
    raw
}

fn wrong_code(code: &str) -> PairingCode {
    PairingCode::parse(&format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000)).unwrap()
}

#[test]
fn a_stranger_on_the_network_gets_nothing_and_changes_nothing() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let stranger = StaticKeys::generate().unwrap();
    let stranger_config = ClientConfig { device_name: STRANGER_NAME.into(), app_version: "0.4.0".into(), timing: link_timing(), allow_loopback: true };

    // An unknown key is told "not paired" and nothing else: no engines, no name.
    let (_, answer) = RawPhone::connect(address, &stranger, &phone.computer_key, STRANGER_NAME).unwrap();
    assert!(matches!(answer, ServerMessage::Bye(ByeReason::Unpaired)), "{answer:?}");
    // Not Lectrice at all.
    let mut garbage = std::net::TcpStream::connect(address).unwrap();
    garbage.write_all(b"GET / HTTP/1.1\r\nHost: laptop\r\n\r\n").unwrap();
    // Pairing while no code is showing.
    assert!(pair(address, &PairingCode::parse("123456").unwrap(), &stranger, &stranger_config).is_err());

    // Three wrong codes close the window; the right code is then refused too, and no new code appears by itself.
    let code = desk.code();
    for _ in 0..3 {
        assert!(matches!(pair(address, &wrong_code(&code), &stranger, &stranger_config), Err(LinkError::PairingFailed(_))));
    }
    assert!(wait_until(|| matches!(desk.helper.status().pairing, Pairing::TooManyWrongCodes { .. })));
    assert!(pair(address, &PairingCode::parse(&code).unwrap(), &stranger, &stranger_config).is_err());
    desk.wait_ticks(3);
    assert!(matches!(desk.helper.status().pairing, Pairing::TooManyWrongCodes { .. }));

    let status = desk.helper.status();
    assert_eq!(status.phones.len(), 1, "only the phone the user paired");
    assert_eq!(status.phones[0].name, PHONE_NAME);
    assert!(!desk.helper.has_active_session());
    let logs = String::from_utf8_lossy(&captured_logs().lock().unwrap()).into_owned();
    assert!(!logs.contains(STRANGER_NAME), "a stranger's name in the log");
    assert_logs_are_clean(Some(&code));
    desk.helper.quit();
}

#[test]
fn a_phone_with_a_disguised_or_oversized_name_cannot_pair() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    for name in ["Sam's phone\u{202e}enohp", "line\nbreak", "tab\there", &"x".repeat(41), "   "] {
        let code = desk.code();
        let config = ClientConfig { device_name: name.into(), app_version: "0.4.0".into(), timing: link_timing(), allow_loopback: true };
        let result = pair(address, &PairingCode::parse(&code).unwrap(), &StaticKeys::generate().unwrap(), &config);
        assert!(result.is_err(), "{name:?} paired");
        desk.helper.pair_cancel();
    }
    assert!(desk.helper.status().phones.is_empty());
    assert!(desk.helper.peers.list().is_empty());
    desk.helper.quit();
}

/// Its messages are read slowly and its connection stays.
#[test]
fn a_paired_phone_that_floods_and_never_reads_costs_nobody_else_anything() {
    const FLOOD: Duration = Duration::from_secs(3);
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (flooding, _) = Phone::pair(&desk, address, "0.4.0");
    let (other, _) = Phone::pair(&desk, address, "0.4.0");
    let mut raw = raw_session(&flooding, address);
    assert!(wait_until(|| desk.helper.has_active_session()));
    let started = Instant::now();
    let flood = thread::spawn(move || {
        raw.stream().set_write_timeout(Some(Duration::from_millis(500))).unwrap();
        // Once a write has stalled, half a message is on its way: from there on it can only wait.
        while started.elapsed() < FLOOD && raw.send(&ClientMessage::Ping { t_ms: 0 }).is_ok() {}
        thread::sleep(FLOOD.saturating_sub(started.elapsed()));
        raw
    });

    let session = other.open_session(address);
    make(&session, 1, 1..=3);
    let mut clips = 0;
    while clips < 3 {
        match session.next_event(WAIT) {
            Some(ClientEvent::Clip { .. }) => clips += 1,
            Some(ClientEvent::Load(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    let own = OwnEngine { made: desk.made.clone() };
    CpuGateTurns::new(desk.gate.clone()).with_turn(SpeechPriority::Now, &mut || {
        own.synthesize(SpeechRequest { text: "The desktop's own sentence.".into(), voice_id: VoiceId::new(VOICE) }).unwrap();
    });

    assert!(started.elapsed() < FLOOD, "the others were served while it flooded");
    assert!(desk.helper.status().phones.iter().all(|phone| phone.state == PhoneState::Connected));
    let _raw = flood.join().unwrap();
    desk.helper.quit();
    assert!(desk.helper.wait_ended(WAIT));
}

#[test]
fn garbage_from_a_paired_phone_ends_its_session_only() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    let (other, _) = Phone::pair(&desk, address, "0.4.0");
    let healthy = other.open_session(address);

    let item = |text: String, voice: &str| Item { item_id: 1, voice_id: voice.into(), text, urgent: true };
    let attacks = [
        ClientMessage::Make(Make { batch_id: 1, items: vec![item("x".repeat(5_000), VOICE)] }),
        ClientMessage::Make(Make { batch_id: 1, items: (0..40).map(|_| item(sentence(1), VOICE)).collect() }),
        ClientMessage::Make(Make { batch_id: 1, items: vec![item(sentence(1), &"v".repeat(200))] }),
        ClientMessage::Open(Open { engine_id: "e".repeat(200), revision: REVISION.into(), voice_ids: Vec::new() }),
        ClientMessage::Open(Open { engine_id: ENGINE_ID.into(), revision: REVISION.into(), voice_ids: vec![VOICE.into(); 300] }),
    ];
    for attack in &attacks {
        let mut raw = raw_session(&phone, address);
        raw.send(attack).unwrap();
        assert!(raw.is_closed_within(WAIT), "an over-limit message ends the session");
    }
    let mut raw = raw_session(&phone, address);
    raw.send_raw_frame(&[0u8; 64]).unwrap();
    assert!(raw.is_closed_within(WAIT), "a forged frame ends the session");

    make(&healthy, 1, 1..=2);
    assert!(matches!(healthy.next_event(WAIT), Some(ClientEvent::Clip { .. } | ClientEvent::Load(_))), "the other phone is still served");
    assert_logs_are_clean(None);
    desk.helper.quit();
}

#[test]
fn a_phones_model_name_never_becomes_a_download_or_a_request() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();
    let (phone, _) = Phone::pair(&desk, address, "0.4.0");
    desk.helper.set_download_voices(true).unwrap();
    let session = phone.connect(address);

    // Names the manifest doesn't know: paths, URLs, shell text.
    for engine_id in ["../../../etc/passwd", "https://evil.example/model.tar.bz2", "kokoro; rm -rf ~", ""] {
        let refused = session.open(open_request(engine_id, REVISION), WAIT);
        assert!(refused.is_err(), "{engine_id:?}");
    }
    // Even if an engine provider named a bundle that isn't in the manifest, nothing is downloaded or shown.
    let server = lock(&desk.helper.state).server;
    let refused = |bundle_id: &str| ServerEvent::Refused {
        peer_id: PeerId::of(phone.keys.public()),
        phone_app_version: "0.4.0".into(),
        refusal: Refusal::ModelMissing { bundle_id: bundle_id.into() },
    };
    for bundle_id in ["https://evil.example/model.tar.bz2", "../outside", "no-such-bundle"] {
        desk.helper.on_event(server, refused(bundle_id));
    }
    desk.helper.set_download_voices(false).unwrap();
    desk.helper.on_event(server, refused("https://evil.example/model.tar.bz2"));

    assert!(desk.downloads.0.lock().unwrap().is_empty(), "nothing outside the manifest is downloaded");
    assert_eq!(desk.helper.status().model_request, None);
    desk.helper.quit();
}

#[test]
fn the_helper_listens_only_on_the_allowed_networks_addresses() {
    let desk = Desk::start(Duration::ZERO);
    let address = desk.enable();

    assert!(address.ip().is_loopback(), "the fake network's only address");
    assert_ne!(address.ip(), std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED), "never every interface");
    let advertised = desk.advertiser.started.lock().unwrap().last().unwrap().clone();
    assert_eq!(advertised.addresses, [Ipv4Addr::LOCALHOST]);
    assert_eq!(advertised.port, address.port());
    // What the network hears: a name and the key's id, nothing about pairing.
    assert_eq!(advertised.instance_name, "Test laptop");
    assert_eq!(advertised.peer_id.len(), 16);

    // The key and the phone list are the user's only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (phone, _) = Phone::pair(&desk, address, "0.4.0");
        drop(phone);
        let link = desk._root.path().join("link");
        assert_eq!(std::fs::metadata(&link).unwrap().permissions().mode() & 0o777, 0o700);
        for file in ["identity.key", "peers.json"] {
            assert_eq!(std::fs::metadata(link.join(file)).unwrap().permissions().mode() & 0o777, 0o600, "{file}");
        }
    }
    desk.helper.quit();
}
