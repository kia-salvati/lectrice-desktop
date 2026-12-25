//! A systemd unit of its own for a program that the app started. Desktops start an app in a unit, and when the kernel ends one process
//! of it for lack of memory, systemd ends the rest, too (`OOMPolicy=stop`, its default): the app would go with the program that was
//! meant to go first. systemd-oomd takes whole units as well.

use std::sync::Arc;

use tracing::{debug, info};
use zbus::proxy;
use zbus::zvariant::{OwnedObjectPath, Value};

use super::desktop_bus::{Addresses, DesktopBus};

const SERVICE: &str = "own_unit";
const OWN_CGROUP: &str = "/proc/self/cgroup";
const SLICE_SUFFIX: &str = ".slice";
/// Below it are the units of the user's own systemd, the only ones it can put a program beside.
const USER_MANAGER: &str = "/user@";
const JOB_MODE: &str = "fail";

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1",
    gen_async = false
)]
trait Systemd {
    #[allow(clippy::type_complexity)]
    fn start_transient_unit(
        &self,
        name: &str,
        mode: &str,
        properties: &[(&str, Value<'_>)],
        aux: &[(&str, Vec<(&str, Value<'_>)>)],
    ) -> zbus::Result<OwnedObjectPath>;
}

pub struct OwnUnits {
    bus: Arc<DesktopBus>,
}

impl OwnUnits {
    pub fn new(bus: Arc<DesktopBus>) -> Self {
        Self { bus }
    }

    /// Nobody waits for it, and without systemd the program stays where it is.
    pub fn move_there(&self, name: &str, process: u32) {
        let unit = format!("{name}-{process}.scope");
        let slice = std::fs::read_to_string(OWN_CGROUP).ok().and_then(|cgroups| slice_of(&cgroups).map(str::to_string));
        self.bus.request_later(move |buses| match start_scope(buses, &unit, process, slice.as_deref()) {
            Ok(()) => info!(service = SERVICE, unit, "Program moved into a unit of its own"),
            Err(error) => debug!(service = SERVICE, unit, error = %error, "The program stays in the app's unit"),
        });
    }
}

fn start_scope(buses: &Addresses, unit: &str, process: u32, slice: Option<&str>) -> zbus::Result<()> {
    let mut properties = vec![("PIDs", Value::from(vec![process])), ("CollectMode", Value::from("inactive-or-failed"))];
    // Limits that someone gave to the slice go on counting for both.
    properties.extend(slice.map(|slice| ("Slice", Value::from(slice))));
    SystemdProxy::new(&buses.session()?)?.start_transient_unit(unit, JOB_MODE, &properties, &[]).map(drop)
}

/// The innermost slice the app is in, from the lines of `/proc/self/cgroup`.
fn slice_of(cgroups: &str) -> Option<&str> {
    let path = cgroups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let (_, below) = path.split_once(USER_MANAGER)?;
    below.split('/').rfind(|unit| unit.ends_with(SLICE_SUFFIX))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use zbus::zvariant::OwnedValue;

    use super::super::desktop_bus::testing::{PrivateBus, wait_until};
    use super::*;

    type Started = Arc<Mutex<Vec<(String, HashMap<String, OwnedValue>)>>>;

    struct FakeSystemd(Started);

    #[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
    impl FakeSystemd {
        #[allow(clippy::type_complexity)]
        fn start_transient_unit(
            &self,
            name: String,
            _mode: String,
            properties: Vec<(String, OwnedValue)>,
            _aux: Vec<(String, Vec<(String, OwnedValue)>)>,
        ) -> OwnedObjectPath {
            self.0.lock().unwrap().push((name, properties.into_iter().collect()));
            OwnedObjectPath::try_from("/org/freedesktop/systemd1/job/1").unwrap()
        }
    }

    #[test]
    fn a_program_gets_a_scope_named_after_it() {
        let Some(bus) = PrivateBus::start() else { return };
        let started = Started::default();
        let systemd = bus.connect();
        systemd.object_server().at("/org/freedesktop/systemd1", FakeSystemd(started.clone())).unwrap();
        systemd.request_name("org.freedesktop.systemd1").unwrap();

        OwnUnits::new(bus.client()).move_there("lectrice-voice", 4242);

        wait_until(|| !started.lock().unwrap().is_empty());
        let (name, properties) = started.lock().unwrap().remove(0);
        assert_eq!(name, "lectrice-voice-4242.scope");
        assert_eq!(Vec::<u32>::try_from(properties["PIDs"].try_clone().unwrap()).unwrap(), [4242]);
    }

    #[test]
    fn the_program_stays_in_the_apps_slice() {
        let slice = |path: &str| slice_of(&format!("12:cpu:/elsewhere.slice\n0::{path}\n")).map(str::to_string);
        assert_eq!(slice("/user.slice/user-1000.slice/user@1000.service/app.slice/app-lectrice-7.scope").as_deref(), Some("app.slice"));
        assert_eq!(slice("/user.slice/user-1000.slice/user@1000.service/app.slice/app-kde.slice/a.service/tab.scope").as_deref(), Some("app-kde.slice"));
        assert_eq!(slice("/user.slice/user-1000.slice/session-2.scope"), None, "not the user's own systemd");
        assert_eq!(slice("/"), None, "a container");
        assert_eq!(slice_of(""), None);
    }
}
