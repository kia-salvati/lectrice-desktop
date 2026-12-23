//! What the phone helper asks of the OS: which network the computer is on, whether a firewall would block phones,
//! memory, and this computer's name. The per-OS adapters are in `linux/` and `windows/`; only the composition root
//! picks them.

use std::net::Ipv4Addr;

use lectrice_domain::clean_name;
use lectrice_link::limits::MAX_NAME_CHARS;

/// Starts the id of a network known by its default gateway's MAC address.
pub const GATEWAY_ID_PREFIX: &str = "gw-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurrentNetwork {
    /// Stable for the network: how the helper knows it is on one the user allowed. Both OS adapters use the default
    /// gateway's MAC address; a network they can't identify is no network (`NetworkIdentity::current` gives `None`).
    pub id: String,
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
    /// Copy-paste commands that open the port (nothing is changed automatically).
    LinuxFirewall { commands: Vec<String> },
}

pub trait FirewallCheck: Send + Sync {
    /// Runs OS tools (tens of milliseconds): call it when the helper starts listening, not on every status.
    fn check(&self, port: u16, interface: &str, first_listen: bool) -> Option<FirewallNotice>;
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
    clean_name(raw, MAX_NAME_CHARS)
}

/// A name the user typed: trimmed, 1–`MAX_NAME_CHARS` characters, none of them hidden or direction-changing.
pub fn typed_computer_name(typed: &str) -> Option<String> {
    let name = typed.trim();
    let fits = (1..=MAX_NAME_CHARS).contains(&name.chars().count());
    (fits && name.chars().all(is_shown)).then(|| name.to_string())
}

/// The core's rule for names decides which characters hide or turn text.
fn is_shown(character: char) -> bool {
    character == ' ' || clean_name(character.encode_utf8(&mut [0; 4]), 1).is_some()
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
        assert_eq!(clean_computer_name("a\u{ad}b\u{61c}c\u{180e}d").as_deref(), Some("abcd"));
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
        assert_eq!(typed_computer_name("soft\u{ad}hyphen"), None);
    }
}
