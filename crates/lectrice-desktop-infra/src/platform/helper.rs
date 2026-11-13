//! What the phone helper asks of the OS (desktop phone-helper spec D24): which network the computer is on, whether a
//! firewall would block phones, the idle-sleep inhibitor, memory, and this computer's name. The per-OS adapters are
//! in `linux/` and `windows/`; only the composition root picks them.

use std::net::Ipv4Addr;

use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_link::limits::MAX_NAME_CHARS;
use tracing::info;

const SERVICE: &str = "sleep_inhibitor";
const APP_NAME: &str = "Lectrice";
/// The app identifier (`tauri.conf.json`).
const APP_REVERSE_DOMAIN: &str = "app.lectrice.desktop";
const SLEEP_REASON: &str = "Making speech for a phone";

/// How the helper knows it is on a network the user allowed (security review S5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkId {
    /// Stable for the network (Linux: the default gateway's MAC address).
    Known(String),
    /// The OS adapter can't tell networks apart yet (Windows, until the network-profile GUID is read); there the
    /// firewall's Public profile is the guard.
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentNetwork {
    pub id: NetworkId,
    pub interface: String,
    /// The interface's home-range IPv4 addresses: the only ones the helper listens on.
    pub addresses: Vec<Ipv4Addr>,
}

pub trait NetworkIdentity: Send + Sync {
    /// `None`: no usable home network (offline, only VPNs or virtual bridges, or not identifiable yet).
    fn current(&self) -> Option<CurrentNetwork>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirewallNotice {
    /// Windows will ask whether Lectrice may use the network: answer "Private networks".
    WindowsFirstListen,
    WindowsPublicNetwork,
    /// Copy-paste commands that open the port (nothing is changed automatically).
    LinuxFirewall {
        commands: Vec<String>,
    },
}

pub trait FirewallCheck: Send + Sync {
    /// Runs OS tools (tens of milliseconds): call it when the helper starts listening, not on every status.
    fn check(&self, port: u16, interface: &str, first_listen: bool) -> Option<FirewallNotice>;
}

/// While held, the computer doesn't go to sleep by itself (idle only: the display may still turn off, and a sleep
/// the user asks for is never blocked).
pub struct SleepHold {
    _held: Box<dyn Send>,
}

impl SleepHold {
    pub fn new(held: impl Send + 'static) -> Self {
        Self { _held: Box::new(held) }
    }
}

pub trait SleepInhibitor: Send + Sync {
    fn hold(&self) -> AppResult<SleepHold>;
}

/// `keepawake`: logind's idle inhibitor on Linux, `SetThreadExecutionState` on Windows.
pub struct KeepAwakeInhibitor;

impl SleepInhibitor for KeepAwakeInhibitor {
    fn hold(&self) -> AppResult<SleepHold> {
        let awake = keepawake::Builder::default()
            .idle(true)
            .display(false)
            .sleep(false)
            .app_name(APP_NAME)
            .app_reverse_domain(APP_REVERSE_DOMAIN)
            .reason(SLEEP_REASON)
            .create()
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot keep the computer awake").with_source(error))?;
        info!(service = SERVICE, "Idle sleep held");
        Ok(SleepHold::new(awake))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryInfo {
    pub total_bytes: u64,
    pub available_bytes: u64,
}

pub trait SystemMemory: Send + Sync {
    /// `None` when the OS adapter can't tell.
    fn read(&self) -> Option<MemoryInfo>;
}

/// A secret key read back from its file (`platform::open_key`).
#[derive(Clone, PartialEq, Eq)]
pub struct OpenedKey<const N: usize> {
    pub private: [u8; N],
    /// False when the file held it in an older, weaker form than `platform::seal_key` writes now: save it again.
    pub sealed: bool,
}

/// The OS host name made fit to show on a phone: no control or direction-changing characters, at most
/// `MAX_NAME_CHARS` characters. `None` when nothing is left.
pub fn clean_computer_name(raw: &str) -> Option<String> {
    let kept: String = raw.chars().filter(|character| !is_disguising(*character)).collect();
    let name: String = kept.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim_end().to_string();
    (!name.is_empty()).then_some(name)
}

/// A name the user typed: trimmed, 1–`MAX_NAME_CHARS` characters, none of them hidden or direction-changing.
pub fn typed_computer_name(typed: &str) -> Option<String> {
    let name = typed.trim();
    let fits = (1..=MAX_NAME_CHARS).contains(&name.chars().count());
    (fits && !name.chars().any(is_disguising)).then(|| name.to_string())
}

/// Control characters, bidi overrides and marks, zero-width characters.
fn is_disguising(character: char) -> bool {
    character.is_control() || matches!(character, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_are_cleaned_and_shortened() {
        assert_eq!(clean_computer_name("  kia-laptop\n").as_deref(), Some("kia-laptop"));
        assert_eq!(clean_computer_name("evil\u{202e}gnp.exe").as_deref(), Some("evilgnp.exe"));
        assert_eq!(clean_computer_name("a\u{200b}b\u{7}c").as_deref(), Some("abc"));
        assert_eq!(clean_computer_name(&"x".repeat(60)).unwrap().chars().count(), MAX_NAME_CHARS);
        assert_eq!(clean_computer_name(" \u{200b}\t"), None);
    }

    #[test]
    fn typed_names_are_checked_not_changed() {
        assert_eq!(typed_computer_name("  Kia's laptop ").as_deref(), Some("Kia's laptop"));
        assert_eq!(typed_computer_name(&"é".repeat(MAX_NAME_CHARS)).map(|name| name.chars().count()), Some(MAX_NAME_CHARS));
        assert_eq!(typed_computer_name(&"x".repeat(MAX_NAME_CHARS + 1)), None);
        assert_eq!(typed_computer_name("   "), None);
        assert_eq!(typed_computer_name("bad\u{202e}name"), None);
        assert_eq!(typed_computer_name("tab\there"), None);
    }
}
