//! Linux: power supplies from `/sys/class/power_supply`, and the desktop service that keeps the computer awake.
//!
//! There is no single service. logind's `idle` lock isn't it: GNOME doesn't look at it, and KDE keeps the screen on for
//! it too. So the desktop's own service is asked first, and logind only where there is none (a bare window manager,
//! where logind's `IdleAction` is what puts the computer to sleep). All of them drop a hold when the connection that
//! asked for it closes, so a crash lets go as well.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lectrice_domain::AppResult;
use tracing::{debug, info, warn};
use zbus::blocking::Connection;
use zbus::proxy;
use zbus::zvariant::OwnedFd;

use super::desktop_bus::{Addresses, DesktopBus};
use crate::platform::power::{AwakeReason, PowerSource, PowerState, SleepHold, SleepInhibitor};

const SERVICE: &str = "sleep_inhibitor";
const APP_NAME: &str = "Lectrice";
/// `GSM_INHIBITOR_FLAG_SUSPEND`: no automatic suspend, while the screen may still turn off.
const GNOME_SUSPEND: u32 = 4;
const GNOME_NO_WINDOW: u32 = 0;
const LOGIND_IDLE: &str = "idle";
const LOGIND_BLOCK: &str = "block";

/// GNOME, and the desktops that kept its session service (Cinnamon, MATE, Budgie).
#[proxy(interface = "org.gnome.SessionManager", default_service = "org.gnome.SessionManager", default_path = "/org/gnome/SessionManager", gen_async = false)]
trait GnomeSession {
    fn inhibit(&self, app_id: &str, window: u32, reason: &str, flags: u32) -> zbus::Result<u32>;
    fn uninhibit(&self, cookie: u32) -> zbus::Result<()>;
}

/// KDE and Xfce. It holds off sleep and leaves the screen alone.
#[proxy(
    interface = "org.freedesktop.PowerManagement.Inhibit",
    default_service = "org.freedesktop.PowerManagement",
    default_path = "/org/freedesktop/PowerManagement/Inhibit",
    gen_async = false
)]
trait PowerManagement {
    fn inhibit(&self, application: &str, reason: &str) -> zbus::Result<u32>;
    fn un_inhibit(&self, cookie: u32) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.login1.Manager", default_service = "org.freedesktop.login1", default_path = "/org/freedesktop/login1", gen_async = false)]
trait Logind {
    fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> zbus::Result<OwnedFd>;
}

#[derive(Debug, Clone, Copy)]
enum AwakeService {
    GnomeSession,
    PowerManagement,
    Logind,
}

/// Asks the services in order.
fn take_hold(buses: &Addresses, reason: AwakeReason) -> zbus::Result<Box<dyn Send>> {
    match buses.session().and_then(|session| hold_in_session(session, reason)) {
        Ok(hold) => return Ok(Box::new(hold)),
        Err(error) => debug!(service = SERVICE, error = %error, "No hold from the desktop"),
    }
    // Closing the file lets go.
    let hold = LogindProxy::new(&buses.system()?)?.inhibit(LOGIND_IDLE, APP_NAME, reason.text(), LOGIND_BLOCK)?;
    info!(service = SERVICE, via = ?AwakeService::Logind, reason = ?reason, "Automatic sleep held off");
    Ok(Box::new(hold))
}

fn hold_in_session(connection: Connection, reason: AwakeReason) -> zbus::Result<DesktopHold> {
    let gnome = GnomeSessionProxy::new(&connection)?.inhibit(APP_NAME, GNOME_NO_WINDOW, reason.text(), GNOME_SUSPEND);
    let (service, cookie) = match gnome {
        Ok(cookie) => (AwakeService::GnomeSession, cookie),
        Err(error) => {
            debug!(service = SERVICE, via = ?AwakeService::GnomeSession, error = %error, "No hold from this service");
            (AwakeService::PowerManagement, PowerManagementProxy::new(&connection)?.inhibit(APP_NAME, reason.text())?)
        }
    };
    info!(service = SERVICE, via = ?service, reason = ?reason, "Automatic sleep held off");
    Ok(DesktopHold { service, connection: Some(connection), cookie })
}

struct DesktopHold {
    service: AwakeService,
    /// `None` only while dropping.
    connection: Option<Connection>,
    cookie: u32,
}

impl Drop for DesktopHold {
    fn drop(&mut self) {
        let Some(connection) = self.connection.take() else { return };
        let released = match self.service {
            AwakeService::PowerManagement => PowerManagementProxy::new(&connection).and_then(|service| service.un_inhibit(self.cookie)),
            _ => GnomeSessionProxy::new(&connection).and_then(|service| service.uninhibit(self.cookie)),
        };
        // Closing the connection lets go too.
        if let Err(error) = released.and_then(|()| connection.close()) {
            warn!(service = SERVICE, via = ?self.service, error = %error, "The desktop didn't take the hold back; it ends with the connection");
        }
    }
}

pub struct DesktopSleepInhibitor {
    bus: Arc<DesktopBus>,
}

impl DesktopSleepInhibitor {
    pub fn new(bus: Arc<DesktopBus>) -> Self {
        Self { bus }
    }
}

/// Letting go is a call to the desktop, too, so it happens on the bus's thread.
struct HeldOnBus {
    hold: Option<Box<dyn Send>>,
    bus: Arc<DesktopBus>,
}

impl Drop for HeldOnBus {
    fn drop(&mut self) {
        self.bus.drop_later(self.hold.take());
    }
}

impl SleepInhibitor for DesktopSleepInhibitor {
    fn hold(&self, reason: AwakeReason) -> AppResult<SleepHold> {
        let hold = self.bus.request("no service here keeps the computer awake", move |buses| take_hold(buses, reason))?;
        Ok(SleepHold::new(HeldOnBus { hold: Some(hold), bus: self.bus.clone() }))
    }
}

const POWER_SUPPLIES: &str = "/sys/class/power_supply";
const TYPE_FILE: &str = "type";
const ONLINE_FILE: &str = "online";
const STATUS_FILE: &str = "status";
const SCOPE_FILE: &str = "scope";
const MAINS_TYPE: &str = "Mains";
/// A charger on a USB-C port, on laptops that don't also show it as `Mains`.
const USB_TYPE: &str = "USB";
const BATTERY_TYPE: &str = "Battery";
/// The battery of a mouse, a keyboard or a headset.
const DEVICE_SCOPE: &str = "Device";
const IS_ONLINE: &str = "1";
const DISCHARGING: &str = "Discharging";

pub struct SysfsPower {
    supplies: PathBuf,
}

impl SysfsPower {
    pub fn new() -> Self {
        Self { supplies: POWER_SUPPLIES.into() }
    }

    fn read(&self) -> io::Result<PowerState> {
        let mut mains = Vec::new();
        let mut usb = Vec::new();
        let mut batteries = Vec::new();
        for entry in fs::read_dir(&self.supplies)? {
            let supply = entry?.path();
            if read_line(&supply, SCOPE_FILE).as_deref() == Some(DEVICE_SCOPE) {
                continue;
            }
            match read_line(&supply, TYPE_FILE).as_deref() {
                Some(MAINS_TYPE) => mains.push(read_line(&supply, ONLINE_FILE)),
                Some(USB_TYPE) => usb.push(read_line(&supply, ONLINE_FILE)),
                Some(BATTERY_TYPE) => batteries.push(read_line(&supply, STATUS_FILE)),
                _ => {}
            }
        }
        if batteries.is_empty() {
            return Ok(PowerState::NoBattery);
        }
        let lines = if mains.is_empty() { usb } else { mains };
        Ok(if lines.iter().any(|online| online.as_deref() == Some(IS_ONLINE)) {
            PowerState::Mains
        } else if lines.iter().any(Option::is_some) || batteries.iter().any(|status| status.as_deref() == Some(DISCHARGING)) {
            PowerState::Battery
        } else {
            PowerState::Unknown
        })
    }
}

impl Default for SysfsPower {
    fn default() -> Self {
        Self::new()
    }
}

impl PowerSource for SysfsPower {
    fn state(&self) -> PowerState {
        self.read().unwrap_or_else(|error| {
            debug!(service = SERVICE, error = %error, "Cannot read the power supplies");
            PowerState::Unknown
        })
    }
}

fn read_line(supply: &Path, file: &str) -> Option<String> {
    Some(fs::read_to_string(supply.join(file)).ok()?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `(folder, [(file, content)])` per supply.
    type Supply<'a> = (&'a str, &'a [(&'a str, &'a str)]);

    fn state(supplies: &[Supply]) -> PowerState {
        let root = tempfile::tempdir().unwrap();
        for (name, files) in supplies {
            let dir = root.path().join(name);
            fs::create_dir(&dir).unwrap();
            for (file, content) in *files {
                fs::write(dir.join(file), format!("{content}\n")).unwrap();
            }
        }
        SysfsPower { supplies: root.path().into() }.state()
    }

    const LAPTOP_BATTERY: Supply = ("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
    const MOUSE: Supply = ("hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("status", "Discharging")]);

    #[test]
    fn a_laptop_is_plugged_in_when_its_adapter_is_online() {
        assert_eq!(state(&[("AC0", &[("type", "Mains"), ("online", "1")]), LAPTOP_BATTERY]), PowerState::Mains);
        assert_eq!(state(&[("AC0", &[("type", "Mains"), ("online", "0")]), LAPTOP_BATTERY]), PowerState::Battery);
    }

    #[test]
    fn a_usb_c_charger_counts_only_without_an_adapter_entry() {
        const CHARGER: Supply = ("ucsi", &[("type", "USB"), ("online", "1")]);
        assert_eq!(state(&[CHARGER, LAPTOP_BATTERY]), PowerState::Mains);
        assert_eq!(state(&[CHARGER, ("AC0", &[("type", "Mains"), ("online", "0")]), LAPTOP_BATTERY]), PowerState::Battery);
    }

    #[test]
    fn a_mouse_battery_doesnt_make_a_desktop_a_laptop() {
        assert_eq!(state(&[]), PowerState::NoBattery);
        assert_eq!(state(&[MOUSE]), PowerState::NoBattery);
        assert_eq!(state(&[("AC0", &[("type", "Mains"), ("online", "1")]), MOUSE]), PowerState::NoBattery);
    }

    #[test]
    fn a_battery_without_a_known_line_is_unknown_unless_it_empties() {
        assert_eq!(state(&[("BAT0", &[("type", "Battery"), ("status", "Full")])]), PowerState::Unknown);
        assert_eq!(state(&[LAPTOP_BATTERY]), PowerState::Battery);
        assert_eq!(state(&[("AC0", &[("type", "Mains")]), ("BAT0", &[("type", "Battery"), ("status", "Full")])]), PowerState::Unknown);
    }

    #[test]
    fn unreadable_power_is_unknown() {
        assert_eq!(SysfsPower { supplies: "/nonexistent".into() }.state(), PowerState::Unknown);
    }

    mod services {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        use futures_lite::future;

        use super::super::super::desktop_bus::testing::{PrivateBus, silent_bus, wait_until};
        use super::*;

        const A_FROZEN_DESKTOP_COSTS_AT_MOST: Duration = Duration::from_secs(8);

        #[derive(Default, Clone)]
        struct Desktop {
            held: Arc<AtomicUsize>,
            asked: Arc<AtomicUsize>,
            hangs: bool,
        }

        impl Desktop {
            async fn answer(&self) -> u32 {
                self.asked.fetch_add(1, Ordering::SeqCst);
                if self.hangs {
                    future::pending::<()>().await;
                }
                self.held.fetch_add(1, Ordering::SeqCst);
                7
            }

            fn let_go(&self, cookie: u32) {
                assert_eq!(cookie, 7);
                self.held.fetch_sub(1, Ordering::SeqCst);
            }
        }

        struct FakeGnome(Desktop);

        #[zbus::interface(name = "org.gnome.SessionManager")]
        impl FakeGnome {
            async fn inhibit(&self, _app: String, _window: u32, _reason: String, _flags: u32) -> u32 {
                self.0.answer().await
            }

            fn uninhibit(&self, cookie: u32) {
                self.0.let_go(cookie);
            }
        }

        struct FakePowerManagement(Desktop);

        #[zbus::interface(name = "org.freedesktop.PowerManagement.Inhibit")]
        impl FakePowerManagement {
            async fn inhibit(&self, _app: String, _reason: String) -> u32 {
                self.0.answer().await
            }

            fn un_inhibit(&self, cookie: u32) {
                self.0.let_go(cookie);
            }
        }

        struct FakeLogind;

        #[zbus::interface(name = "org.freedesktop.login1.Manager")]
        impl FakeLogind {
            fn inhibit(&self, _what: String, _who: String, _why: String, _mode: String) -> zbus::zvariant::OwnedFd {
                std::os::fd::OwnedFd::from(fs::File::open("/dev/null").unwrap()).into()
            }
        }

        fn serve(bus: &PrivateBus, name: &str, path: &str, service: impl zbus::object_server::Interface) -> Connection {
            let connection = bus.connect();
            connection.object_server().at(path, service).unwrap();
            connection.request_name(name).unwrap();
            connection
        }

        fn serve_gnome(bus: &PrivateBus, desktop: &Desktop) -> Connection {
            serve(bus, "org.gnome.SessionManager", "/org/gnome/SessionManager", FakeGnome(desktop.clone()))
        }

        fn serve_power_management(bus: &PrivateBus, desktop: &Desktop) -> Connection {
            serve(bus, "org.freedesktop.PowerManagement", "/org/freedesktop/PowerManagement/Inhibit", FakePowerManagement(desktop.clone()))
        }

        #[test]
        fn each_desktop_is_asked_and_told_when_the_hold_ends() {
            for serve in [serve_gnome, serve_power_management] {
                let Some(bus) = PrivateBus::start() else { return };
                let desktop = Desktop::default();
                let _service = serve(&bus, &desktop);
                let inhibitor = DesktopSleepInhibitor::new(bus.client());

                let holds = [AwakeReason::Export, AwakeReason::Listening].map(|reason| inhibitor.hold(reason).unwrap());
                assert_eq!(desktop.held.load(Ordering::SeqCst), 2);
                drop(holds);

                wait_until(|| desktop.held.load(Ordering::SeqCst) == 0 && bus.programs() == 1);
            }
        }

        #[test]
        fn services_that_hang_are_passed_over_and_letting_go_waits_for_nobody() {
            let Some(bus) = PrivateBus::start() else { return };
            let frozen = Desktop { hangs: true, ..Desktop::default() };
            let _services = (
                serve_gnome(&bus, &frozen),
                serve_power_management(&bus, &frozen),
                serve(&bus, "org.freedesktop.login1", "/org/freedesktop/login1", FakeLogind),
            );
            let started = Instant::now();

            let hold = DesktopSleepInhibitor::new(bus.client()).hold(AwakeReason::Export).unwrap();

            assert_eq!(frozen.asked.load(Ordering::SeqCst), 2);
            assert!(started.elapsed() < A_FROZEN_DESKTOP_COSTS_AT_MOST, "{:?}", started.elapsed());
            let letting_go = Instant::now();
            drop(hold);
            assert!(letting_go.elapsed() < Duration::from_secs(1));
        }

        #[test]
        fn a_bus_that_says_nothing_costs_seconds_not_for_ever() {
            let folder = tempfile::tempdir().unwrap();
            let (_listener, bus) = silent_bus(folder.path());
            let started = Instant::now();

            assert!(DesktopSleepInhibitor::new(bus).hold(AwakeReason::Export).is_err());

            assert!(started.elapsed() < A_FROZEN_DESKTOP_COSTS_AT_MOST, "{:?}", started.elapsed());
        }
    }

    /// For a look at a real desktop: `cargo test -p lectrice-desktop-infra real_desktop -- --ignored --nocapture`, and
    /// meanwhile `systemd-inhibit --list`, KDE's battery menu or `gnome-session-inhibit --list`.
    #[test]
    #[ignore = "asks the real desktop and waits for someone to look"]
    fn the_real_desktop_is_asked() {
        let _hold = DesktopSleepInhibitor::new(DesktopBus::start().unwrap()).hold(AwakeReason::Export).unwrap();
        println!("held for 30 s, power: {:?}", SysfsPower::new().state());
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}
