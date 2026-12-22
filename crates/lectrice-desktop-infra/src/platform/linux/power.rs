//! Linux: power supplies from `/sys/class/power_supply`, and the desktop service that keeps the computer awake.
//!
//! There is no single service. logind's `idle` lock isn't it: GNOME doesn't look at it, and KDE keeps the screen on for
//! it too. So the desktop's own service is asked first, and logind only where there is none (a bare window manager,
//! where logind's `IdleAction` is what puts the computer to sleep). All of them drop a hold when the connection that
//! asked for it closes, so a crash lets go as well.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use lectrice_domain::{AppError, AppResult, ErrorName};
use tracing::{debug, info, warn};
use zbus::blocking::{Connection, connection};
use zbus::proxy;
use zbus::zvariant::OwnedFd;

use crate::platform::power::{AwakeReason, PowerSource, PowerState, SleepHold, SleepInhibitor};

const SERVICE: &str = "sleep_inhibitor";
const APP_NAME: &str = "Lectrice";
/// These services answer in milliseconds; one that hangs mustn't hold up quitting.
pub(super) const DBUS_TIMEOUT: Duration = Duration::from_secs(5);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AwakeService {
    GnomeSession,
    PowerManagement,
    Logind,
}

impl AwakeService {
    const IN_ORDER: [Self; 3] = [Self::GnomeSession, Self::PowerManagement, Self::Logind];

    fn hold(self, reason: AwakeReason) -> zbus::Result<SleepHold> {
        let reason = reason.text();
        match self {
            Self::GnomeSession => {
                let connection = session_bus()?;
                let cookie = GnomeSessionProxy::new(&connection)?.inhibit(APP_NAME, GNOME_NO_WINDOW, reason, GNOME_SUSPEND)?;
                Ok(SleepHold::new(DesktopHold { service: self, connection: Some(connection), cookie }))
            }
            Self::PowerManagement => {
                let connection = session_bus()?;
                let cookie = PowerManagementProxy::new(&connection)?.inhibit(APP_NAME, reason)?;
                Ok(SleepHold::new(DesktopHold { service: self, connection: Some(connection), cookie }))
            }
            // Closing the file lets go.
            Self::Logind => {
                let connection = connection::Builder::system()?.method_timeout(DBUS_TIMEOUT).build()?;
                Ok(SleepHold::new(LogindProxy::new(&connection)?.inhibit(LOGIND_IDLE, APP_NAME, reason, LOGIND_BLOCK)?))
            }
        }
    }
}

pub(super) fn session_bus() -> zbus::Result<Connection> {
    connection::Builder::session()?.method_timeout(DBUS_TIMEOUT).build()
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

pub struct DesktopSleepInhibitor;

impl SleepInhibitor for DesktopSleepInhibitor {
    fn hold(&self, reason: AwakeReason) -> AppResult<SleepHold> {
        for via in AwakeService::IN_ORDER {
            match via.hold(reason) {
                Ok(hold) => {
                    info!(service = SERVICE, via = ?via, reason = ?reason, "Automatic sleep held off");
                    return Ok(hold);
                }
                Err(error) => debug!(service = SERVICE, via = ?via, error = %error, "No hold from this service"),
            }
        }
        Err(AppError::new(ErrorName::Internal).with_detail("no service here keeps the computer awake"))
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

    /// For a look at a real desktop: `cargo test -p lectrice-desktop-infra real_desktop -- --ignored --nocapture`, and
    /// meanwhile `systemd-inhibit --list`, KDE's battery menu or `gnome-session-inhibit --list`.
    #[test]
    #[ignore = "asks the real desktop and waits for someone to look"]
    fn the_real_desktop_is_asked() {
        let _hold = DesktopSleepInhibitor.hold(AwakeReason::Export).unwrap();
        println!("held for 30 s, power: {:?}", SysfsPower::new().state());
        std::thread::sleep(Duration::from_secs(30));
    }
}
