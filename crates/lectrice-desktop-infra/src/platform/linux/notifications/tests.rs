//! Against a bus of its own with a pretend notification service.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use super::super::desktop_bus::testing::{PrivateBus, silent_bus, wait_until};
use super::*;

const A_MOMENT: Duration = Duration::from_millis(300);

#[derive(Default)]
struct FakeService {
    last_id: Arc<AtomicU32>,
    refuses: Arc<AtomicBool>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl FakeService {
    fn get_capabilities(&self) -> Vec<String> {
        vec![MARKUP_CAPABILITY.into()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        _app: String,
        _replaces: u32,
        _icon: String,
        _title: String,
        _body: String,
        _actions: Vec<String>,
        _hints: HashMap<String, Value<'_>>,
        _timeout: i32,
    ) -> zbus::fdo::Result<u32> {
        if self.refuses.load(Ordering::SeqCst) {
            return Err(zbus::fdo::Error::LimitsExceeded("too many".into()));
        }
        Ok(self.last_id.fetch_add(1, Ordering::SeqCst) + 1)
    }
}

fn serve(bus: &PrivateBus, service: FakeService) -> Connection {
    let connection = bus.connect();
    connection.object_server().at(PATH, service).unwrap();
    connection.request_name(INTERFACE).unwrap();
    connection
}

/// The program at `from` says that notice `id` was pressed: to everyone, or straight to `to`.
fn press(from: &Connection, to: Option<&str>, id: u32) {
    from.emit_signal(to, PATH, INTERFACE, TOKEN_SIGNAL, &(id, "a token")).unwrap();
    from.emit_signal(to, PATH, INTERFACE, PRESSED_SIGNAL, &(id, OPEN_ACTION)).unwrap();
}

type Presses = Arc<Mutex<Vec<Option<ActivationToken>>>>;

fn notifier(bus: &PrivateBus) -> (DesktopNotifier, Presses) {
    let presses = Presses::default();
    let heard = presses.clone();
    (DesktopNotifier::new(bus.client(), Arc::new(move |token| lock(&heard).push(token))), presses)
}

fn count(presses: &Presses) -> usize {
    lock(presses).len()
}

fn notice() -> Notice {
    Notice::new("Audiobook ready", "The Garden Path", "Open Lectrice")
}

/// The name the bus gave the notifier's connection.
fn own_name(notifier: &DesktopNotifier) -> String {
    lock(&notifier.session).as_ref().unwrap().connection.unique_name().unwrap().to_string()
}

#[test]
fn only_the_service_that_showed_a_notice_can_say_that_it_was_pressed() {
    let Some(bus) = PrivateBus::start() else { return };
    let service = serve(&bus, FakeService::default());
    let (notifier, presses) = notifier(&bus);
    notifier.show(&notice()).unwrap();
    let us = own_name(&notifier);
    let other = bus.connect();

    press(&other, None, 1);
    press(&other, Some(&us), 1);
    std::thread::sleep(A_MOMENT);
    assert_eq!(count(&presses), 0, "another program");

    press(&service, None, 2);
    press(&service, None, 1);
    wait_until(|| count(&presses) > 0);
    assert_eq!(*lock(&presses), [Some(ActivationToken("a token".into()))], "the service, and not about another program's notice");
}

#[test]
fn a_closed_notice_and_those_of_a_service_that_was_started_again_are_forgotten() {
    let Some(bus) = PrivateBus::start() else { return };
    let service = serve(&bus, FakeService::default());
    let (notifier, presses) = notifier(&bus);
    for _ in 0..3 {
        notifier.show(&notice()).unwrap();
    }
    service.emit_signal(None::<&str>, PATH, INTERFACE, CLOSED_SIGNAL, &(3_u32, 1_u32)).unwrap();
    wait_until(|| !lock(&lock(&notifier.session).as_ref().unwrap().shown).ids.contains(&3));
    service.close().unwrap();
    wait_until(|| bus.programs() == 1);

    let again = serve(&bus, FakeService::default());
    press(&again, None, 1);
    std::thread::sleep(A_MOMENT);
    assert_eq!(count(&presses), 0, "number 1 is another program's now");

    notifier.show(&notice()).unwrap();
    press(&again, None, 2);
    press(&again, None, 1);
    wait_until(|| count(&presses) > 0);
    std::thread::sleep(A_MOMENT);
    assert_eq!(count(&presses), 1, "number 1 is ours again, number 2 is not");
}

/// The thread that listens for presses has the connection, so a closed connection means that it ended.
#[test]
fn refused_notices_leave_no_connection_behind() {
    let Some(bus) = PrivateBus::start() else { return };
    let fake = FakeService::default();
    let refuses = fake.refuses.clone();
    let _service = serve(&bus, fake);
    let (notifier, _presses) = notifier(&bus);
    refuses.store(true, Ordering::SeqCst);

    for _ in 0..20 {
        assert!(notifier.show(&notice()).is_err());
    }

    wait_until(|| bus.programs() == 1);
    refuses.store(false, Ordering::SeqCst);
    notifier.show(&notice()).unwrap();
    assert_eq!(bus.programs(), 2);
}

#[test]
fn a_bus_that_says_nothing_costs_seconds_not_for_ever() {
    let folder = tempfile::tempdir().unwrap();
    let (_listener, bus) = silent_bus(folder.path());
    let started = std::time::Instant::now();

    assert!(DesktopNotifier::new(bus, Arc::new(|_| {})).show(&notice()).is_err());

    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
}
