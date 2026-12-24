use super::*;
use crate::test_support::{FakePower, FakeSleep, wait_until};

/// Long for a computer, short for a test; the linger is well below the silence.
const TIMES: ListeningTimes =
    ListeningTimes { silence: Duration::from_millis(600), linger: Duration::from_millis(150), power_check: Duration::from_millis(20) };

struct Desk {
    sleep: Arc<FakeSleep>,
    power: Arc<FakePower>,
    watch: Arc<ListeningWatch>,
}

impl Desk {
    fn start() -> Self {
        let sleep = Arc::<FakeSleep>::default();
        let power = Arc::new(FakePower::new(PowerState::Mains));
        let watch = ListeningWatch::start(PoweredHold::new(AwakeReason::Listening, sleep.clone(), power.clone()), TIMES).unwrap();
        Self { sleep, power, watch }
    }

    /// With a book playing.
    fn listening() -> Self {
        let desk = Self::start();
        desk.watch.report(true, true);
        desk.wait_held(1);
        desk
    }

    #[track_caller]
    fn wait_held(&self, holds: usize) {
        wait_until(|| self.sleep.held() == holds);
    }

    /// How long until it lets go.
    fn released_after(&self) -> Duration {
        let started = Instant::now();
        self.wait_held(0);
        started.elapsed()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.watch.stop();
    }
}

#[test]
fn a_playing_book_keeps_the_computer_awake_as_long_as_the_page_repeats_it() {
    let desk = Desk::listening();

    let until = Instant::now() + TIMES.silence * 2;
    while Instant::now() < until {
        thread::sleep(TIMES.silence / 6);
        desk.watch.report(true, true);
        assert_eq!(desk.sleep.held(), 1);
    }

    assert_eq!(desk.sleep.asked(), 1, "one hold all the time");
}

#[test]
fn a_stop_lets_go_after_the_linger() {
    let desk = Desk::listening();

    desk.watch.report(false, true);

    let after = desk.released_after();
    assert!(after >= TIMES.linger / 2 && after < TIMES.silence, "{after:?}");
}

#[test]
fn short_stops_dont_let_go() {
    let desk = Desk::listening();

    for _ in 0..20 {
        desk.watch.report(false, true);
        thread::sleep(Duration::from_millis(10));
        desk.watch.report(true, true);
        thread::sleep(Duration::from_millis(10));
        assert_eq!(desk.sleep.held(), 1);
    }

    assert_eq!(desk.sleep.asked(), 1);
}

/// A dead or hanging page says nothing more.
#[test]
fn a_silent_page_loses_the_hold() {
    let desk = Desk::listening();

    let after = desk.released_after();

    assert!(after > TIMES.linger, "{after:?}");
}

#[test]
fn a_page_that_starts_anew_loses_it_at_once_and_can_get_it_again() {
    let desk = Desk::listening();

    desk.watch.page_started();
    assert!(desk.released_after() < TIMES.linger);

    desk.watch.report(true, true);
    desk.wait_held(1);
}

#[test]
fn the_switch_decides_and_works_at_once() {
    let desk = Desk::start();
    desk.watch.report(true, false);
    thread::sleep(TIMES.power_check * 2);
    assert_eq!(desk.sleep.asked(), 0);

    desk.watch.report(true, true);
    desk.wait_held(1);
    desk.watch.report(true, false);
    assert!(desk.released_after() < TIMES.linger);
}

#[test]
fn stopping_without_playing_holds_nothing() {
    let desk = Desk::start();

    desk.watch.report(false, true);
    thread::sleep(TIMES.power_check * 2);

    assert_eq!(desk.sleep.asked(), 0);
}

#[test]
fn a_pulled_cable_lets_go_and_plugging_in_holds_again() {
    let desk = Desk::listening();
    let playing = |holds| {
        wait_until(|| {
            desk.watch.report(true, true);
            desk.sleep.held() == holds
        });
    };

    desk.power.set(PowerState::Battery);
    playing(0);
    desk.power.set(PowerState::Mains);
    playing(1);
}

#[test]
fn quitting_lets_go() {
    let desk = Desk::listening();

    desk.watch.stop();

    desk.wait_held(0);
}

#[test]
fn a_desktop_that_hangs_holds_up_neither_the_page_nor_quitting() {
    let desk = Desk::start();
    let hangs = desk.sleep.answers.lock().unwrap();
    desk.watch.report(true, true);
    wait_until(|| desk.sleep.asked() == 1);
    let started = Instant::now();

    desk.watch.report(true, true);
    desk.watch.stop();

    assert!(started.elapsed() < Duration::from_secs(1));
    drop(hangs);
    desk.wait_held(0);
}

#[test]
fn listening_and_an_export_hold_on_their_own() {
    let desk = Desk::listening();
    let mut export = PoweredHold::new(AwakeReason::Export, desk.sleep.clone(), desk.power.clone());
    assert_eq!(export.want(true), Some(AwakeStatus::Awake));
    assert_eq!(desk.sleep.held(), 2);

    desk.watch.report(true, false);
    desk.wait_held(1);
    assert_eq!(export.want(true), None, "the export's hold is still there");

    desk.watch.report(true, true);
    desk.wait_held(2);
    assert_eq!(export.want(false), Some(AwakeStatus::NotNeeded));
    assert_eq!(desk.sleep.held(), 1, "and listening goes on without the export");
}

#[test]
fn a_system_without_the_service_is_asked_again_and_nothing_breaks() {
    let desk = Desk::start();
    desk.sleep.missing.store(true, std::sync::atomic::Ordering::SeqCst);
    desk.watch.report(true, true);
    wait_until(|| desk.sleep.asked() > 1);

    desk.sleep.missing.store(false, std::sync::atomic::Ordering::SeqCst);
    desk.watch.report(true, true);

    desk.wait_held(1);
}
