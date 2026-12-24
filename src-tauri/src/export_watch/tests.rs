//! The rules with fake exports, power, sleep, window and notifications. Titles are invented.

use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use lectrice_desktop_infra::platform::power::{AwakeReason, PowerState};
use serde_json::json;

use super::*;
use crate::test_support::{self, FakePower, FakeSleep, wait_until};

/// Short, so a pulled cable is seen at once in the tests.
const POWER_CHECK: Duration = Duration::from_millis(20);
const WAIT: Duration = Duration::from_secs(5);
const TITLE: &str = "The Garden Path";
const LENGTH_SECONDS: u32 = 8 * 3600 + 10 * 60;

fn export(id: &str, status: ExportStatus) -> AudioExport {
    let done = status == ExportStatus::Done;
    serde_json::from_value(json!({
        "id": id, "documentId": "a".repeat(64), "voiceId": "af_heart", "format": "m4b", "title": TITLE, "status": status,
        "sentencesDone": 1, "sentencesTotal": 4, "durationSeconds": done.then_some(LENGTH_SECONDS)
    }))
    .unwrap()
}

fn paused(id: &str, reason: PauseReason) -> AudioExport {
    AudioExport { paused_by: Some(reason), ..export(id, ExportStatus::Paused) }
}

#[derive(Default)]
struct FakeExports {
    list: Mutex<Option<Vec<AudioExport>>>,
    looks: AtomicUsize,
}

impl ExportList for FakeExports {
    fn exports(&self) -> Option<Vec<AudioExport>> {
        self.looks.fetch_add(1, Ordering::SeqCst);
        lock(&self.list).clone()
    }
}

#[derive(Default)]
struct FakeNotifier {
    shown: Mutex<Vec<Notice>>,
    missing: AtomicBool,
}

impl Notifier for FakeNotifier {
    fn show(&self, notice: &Notice) -> AppResult<()> {
        if self.missing.load(Ordering::SeqCst) {
            return Err(AppError::new(ErrorName::Internal));
        }
        lock(&self.shown).push(notice.clone());
        Ok(())
    }
}

#[derive(Default)]
struct FakeWindow(AtomicBool);

impl WindowFocus for FakeWindow {
    fn is_in_front(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct Published(Mutex<Vec<AwakeStatus>>);

impl AwakeSink for Published {
    fn publish(&self, status: AwakeStatus) {
        lock(&self.0).push(status);
    }
}

struct Desk {
    watch: Arc<ExportWatch>,
    exports: Arc<FakeExports>,
    changes: Arc<ExportChanges>,
    sleep: Arc<FakeSleep>,
    power: Arc<FakePower>,
    notifier: Arc<FakeNotifier>,
    window: Arc<FakeWindow>,
    published: Arc<Published>,
}

impl Desk {
    /// Plugged in, the window behind others.
    fn start(exports: Vec<AudioExport>) -> Self {
        Self::start_without(exports, false)
    }

    fn start_without(exports: Vec<AudioExport>, services_missing: bool) -> Self {
        let exports = Arc::new(FakeExports { list: Mutex::new(Some(exports)), looks: AtomicUsize::new(0) });
        let changes = Arc::<ExportChanges>::default();
        let sleep = Arc::<FakeSleep>::default();
        sleep.missing.store(services_missing, Ordering::SeqCst);
        let power = Arc::new(FakePower::new(PowerState::Mains));
        let notifier = Arc::<FakeNotifier>::default();
        notifier.missing.store(services_missing, Ordering::SeqCst);
        let window = Arc::<FakeWindow>::default();
        let published = Arc::<Published>::default();
        let watch = ExportWatch::start(ExportWatchDeps {
            exports: exports.clone(),
            changes: changes.clone(),
            hold: PoweredHold::new(AwakeReason::Export, sleep.clone(), power.clone()),
            notifier: notifier.clone(),
            window: window.clone(),
            sink: published.clone(),
            power_check: POWER_CHECK,
        })
        .unwrap();
        let desk = Self { watch, exports, changes, sleep, power, notifier, window, published };
        desk.settle(0);
        desk
    }

    fn settle(&self, looks_before: usize) {
        // One more than the look that saw the change, so that one is finished.
        let wanted = looks_before + 1;
        wait_until(|| self.exports.looks.load(Ordering::SeqCst) >= wanted);
        self.changes.mark();
        wait_until(|| self.exports.looks.load(Ordering::SeqCst) > wanted);
    }

    fn change(&self, exports: Option<Vec<AudioExport>>) {
        *lock(&self.exports.list) = exports;
        let looks = self.exports.looks.load(Ordering::SeqCst);
        self.changes.mark();
        self.settle(looks);
    }

    /// Only the regular look sees it.
    fn set_power(&self, state: PowerState, held: usize) {
        self.power.set(state);
        wait_until(|| self.sleep.held() == held);
    }

    fn state(&self) -> (usize, AwakeStatus) {
        (self.sleep.held(), self.watch.status())
    }

    fn shown(&self) -> Vec<Notice> {
        lock(&self.notifier.shown).clone()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.watch.stop();
    }
}

const HELD: (usize, AwakeStatus) = (1, AwakeStatus::Awake);
const FREE: (usize, AwakeStatus) = (0, AwakeStatus::NotNeeded);

#[test]
fn a_running_export_keeps_the_computer_awake_until_it_ends_in_any_way() {
    let ends = [
        export("e1", ExportStatus::Done),
        export("e1", ExportStatus::Failed),
        export("e1", ExportStatus::Cancelled),
        paused("e1", PauseReason::User),
        paused("e1", PauseReason::StorageFull),
        paused("e1", PauseReason::System),
        export("e1", ExportStatus::Queued),
    ];
    for end in ends {
        let desk = Desk::start(vec![export("e1", ExportStatus::Queued)]);
        assert_eq!(desk.state(), FREE, "a waiting export needs nothing");
        desk.change(Some(vec![export("e1", ExportStatus::Running)]));
        assert_eq!(desk.state(), HELD);

        desk.change(Some(vec![end.clone()]));

        assert_eq!(desk.state(), FREE, "{:?} {:?}", end.status, end.paused_by);
        assert_eq!(*lock(&desk.published.0), [AwakeStatus::Awake, AwakeStatus::NotNeeded]);
    }
}

#[test]
fn a_deleted_export_lets_go() {
    let desk = Desk::start(vec![export("e1", ExportStatus::Running)]);
    assert_eq!(desk.state(), HELD);

    desk.change(Some(vec![]));

    assert_eq!(desk.state(), FREE);
}

#[test]
fn two_exports_share_one_hold_until_the_last_ends() {
    let desk = Desk::start(vec![export("e1", ExportStatus::Running), export("e2", ExportStatus::Running)]);
    assert_eq!(desk.state(), HELD);

    desk.change(Some(vec![export("e1", ExportStatus::Done), export("e2", ExportStatus::Running)]));
    assert_eq!((desk.state(), desk.sleep.asked()), (HELD, 1));

    desk.change(Some(vec![export("e1", ExportStatus::Done), export("e2", ExportStatus::Done)]));
    assert_eq!(desk.state(), FREE);
}

#[test]
fn a_pulled_cable_lets_go_and_plugging_in_holds_again() {
    let desk = Desk::start(vec![export("e1", ExportStatus::Running)]);
    assert_eq!(desk.state(), HELD);

    desk.set_power(PowerState::Battery, 0);
    wait_until(|| desk.watch.status() == AwakeStatus::OnBattery);
    desk.set_power(PowerState::Mains, 1);
    wait_until(|| desk.watch.status() == AwakeStatus::Awake);

    assert_eq!(*lock(&desk.published.0), [AwakeStatus::Awake, AwakeStatus::OnBattery, AwakeStatus::Awake]);
}

#[test]
fn unknown_power_holds_nothing_and_a_computer_without_a_battery_is_plugged_in() {
    let desk = Desk::start(vec![export("e1", ExportStatus::Running)]);

    desk.set_power(PowerState::Unknown, 0);
    wait_until(|| desk.watch.status() == AwakeStatus::Unavailable);
    desk.set_power(PowerState::NoBattery, 1);
}

#[test]
fn an_engine_reload_lets_go_and_the_resumed_export_holds_again() {
    let desk = Desk::start(vec![export("e1", ExportStatus::Running)]);

    desk.change(None);
    assert_eq!(desk.state(), FREE);
    desk.change(Some(vec![export("e1", ExportStatus::Running)]));
    assert_eq!(desk.state(), HELD);

    desk.change(Some(vec![export("e1", ExportStatus::Done)]));
    assert_eq!(desk.shown().len(), 1, "the export is still known after the reload");
}

#[test]
fn quitting_lets_go_and_tells_nothing_more() {
    let desk = Desk::start(vec![export("e1", ExportStatus::Running)]);
    assert_eq!(desk.state(), HELD);

    desk.watch.stop();
    *lock(&desk.exports.list) = Some(vec![export("e1", ExportStatus::Done)]);
    desk.changes.mark();

    wait_until(|| desk.state() == FREE);
    assert!(desk.shown().is_empty());
}

#[test]
fn a_desktop_that_hangs_doesnt_hold_up_quitting() {
    let desk = Desk::start(vec![]);
    let hangs = desk.sleep.answers.lock().unwrap();
    *lock(&desk.exports.list) = Some(vec![export("e1", ExportStatus::Running)]);
    desk.changes.mark();
    wait_until(|| desk.sleep.asked() == 1);
    let started = Instant::now();

    desk.watch.stop();

    assert!(started.elapsed() < Duration::from_secs(1));
    drop(hangs);
    wait_until(|| desk.state() == FREE);
}

#[test]
fn every_end_the_user_didnt_choose_is_told_once() {
    let desk = Desk::start(vec![
        export("e1", ExportStatus::Running),
        export("e2", ExportStatus::Queued),
        export("e3", ExportStatus::Queued),
        export("e4", ExportStatus::Queued),
    ]);

    let ended = vec![
        export("e1", ExportStatus::Done),
        export("e2", ExportStatus::Failed),
        paused("e3", PauseReason::StorageFull),
        paused("e4", PauseReason::User),
        export("e5", ExportStatus::Done),
        export("e6", ExportStatus::Cancelled),
    ];
    desk.change(Some(ended.clone()));
    desk.change(Some(ended));

    let notice = |title: &str, body: &str| Notice { title: title.into(), body: body.into(), button: "Open Lectrice" };
    assert_eq!(
        desk.shown(),
        [
            notice("Audiobook ready", "The Garden Path · 8 h 10 min"),
            notice("Export stopped", "The Garden Path · the export couldn't continue"),
            notice("Export stopped", "The Garden Path · the disk is full"),
            notice("Audiobook ready", "The Garden Path · 8 h 10 min"),
        ]
    );
}

#[test]
fn nothing_is_told_with_the_window_in_front_or_about_old_exports() {
    let desk = Desk::start(vec![export("old", ExportStatus::Done), export("e1", ExportStatus::Running)]);
    desk.window.0.store(true, Ordering::SeqCst);

    desk.change(Some(vec![export("old", ExportStatus::Done), export("e1", ExportStatus::Done)]));
    desk.window.0.store(false, Ordering::SeqCst);
    desk.change(Some(vec![export("old", ExportStatus::Done), export("e1", ExportStatus::Done)]));

    assert!(desk.shown().is_empty());
}

#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Without the thread, so this test's log lines are its own.
#[test]
fn a_system_without_the_services_is_logged_once_and_no_title_reaches_the_log() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(move || writer.clone()).finish();
    let sleep = Arc::<FakeSleep>::default();
    sleep.missing.store(true, Ordering::SeqCst);
    let notifier = Arc::<FakeNotifier>::default();
    notifier.missing.store(true, Ordering::SeqCst);
    let mut watcher = Watcher {
        deps: ExportWatchDeps {
            exports: Arc::<FakeExports>::default(),
            changes: Arc::default(),
            hold: PoweredHold::new(AwakeReason::Export, sleep.clone(), Arc::new(FakePower::new(PowerState::Mains))),
            notifier,
            window: Arc::<FakeWindow>::default(),
            sink: Arc::<Published>::default(),
            power_check: POWER_CHECK,
        },
        status: Arc::default(),
        known: None,
        told_no_notice: false,
    };

    tracing::subscriber::with_default(subscriber, || {
        for _ in 0..3 {
            watcher.keep_awake(1);
            watcher.tell_ended(&[export("e1", ExportStatus::Running), export("e2", ExportStatus::Running)]);
        }
        watcher.tell_ended(&[export("e1", ExportStatus::Done), export("e2", ExportStatus::Done)]);
    });

    assert_eq!((*lock(&watcher.status), sleep.asked()), (AwakeStatus::Unavailable, 3));
    let logs = String::from_utf8(lock(&logs.0).clone()).unwrap();
    assert_eq!(logs.matches("can't be kept awake").count(), 1, "{logs}");
    assert_eq!(logs.matches("takes no notifications").count(), 1, "{logs}");
    assert!(logs.contains("e1") && !logs.contains(TITLE), "{logs}");
}

#[test]
fn without_the_services_the_watch_goes_on() {
    let desk = Desk::start_without(vec![export("e1", ExportStatus::Running)], true);
    assert_eq!(desk.state(), (0, AwakeStatus::Unavailable));

    desk.change(Some(vec![export("e1", ExportStatus::Done)]));

    assert_eq!(desk.state(), FREE);
}

/// The real core: a saved record wakes the watch, and the list comes from the real registry.
#[test]
fn the_core_tells_about_its_records() {
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, None, None);
    let changes = host.storage().export_changes().clone();
    assert_eq!(ExportList::exports(host.as_ref()).map(|exports| exports.len()), Some(0));
    changes.wait(Some(Duration::ZERO));
    let record: ExportRecord =
        serde_json::from_value(json!({ "export": export("e1", ExportStatus::Queued), "readSkipped": false, "createdAt": "2026-12-23T10:00:00Z" })).unwrap();

    let store = WatchedExportRecords::new(lectrice_infra::FsExportRecordStore::new(&test_support::folders(&root).library), changes.clone());
    store.save(&record).unwrap();

    let started = Instant::now();
    assert!(changes.wait(Some(WAIT)) && started.elapsed() < WAIT, "a save is told at once");
    host.shut_down();
    assert_eq!(ExportList::exports(host.as_ref()).map(|exports| exports.len()), None);
}

#[test]
fn lengths_read_like_on_the_page() {
    let cases = [(1, "1 min"), (60, "1 min"), (2_700, "45 min"), (28_800, "8 h"), (29_341, "8 h 10 min")];
    for (seconds, text) in cases {
        assert_eq!(duration_text(seconds), text);
    }
}
