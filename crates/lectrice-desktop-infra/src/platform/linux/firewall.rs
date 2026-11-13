//! Would the Linux firewall block phones (desktop phone-helper spec §5.3)? `firewalld`: the interface's zone must allow
//! the TCP port and mDNS (Fedora Workstation's zone allows 1025–65535). `ufw`: its rules are readable by root only,
//! so while it is on the hint is shown. Nothing is changed: the user gets the commands to copy.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::platform::helper::{FirewallCheck, FirewallNotice};

const FIREWALL_CMD: &str = "firewall-cmd";
const STATE_FLAG: &str = "--state";
const RUNNING: &str = "running";
const DEFAULT_ZONE_FLAG: &str = "--get-default-zone";
const LIST_PORTS_FLAG: &str = "--list-ports";
const LIST_SERVICES_FLAG: &str = "--list-services";
const UFW_CONF: &str = "/etc/ufw/ufw.conf";
const UFW_ENABLED_KEY: &str = "ENABLED";
const UFW_YES: &str = "yes";
const MDNS_SERVICE: &str = "mdns";
const MDNS_PORT: u16 = 5353;
const MAX_ZONE_NAME_BYTES: usize = 32;
const TCP: &str = "tcp";
const UDP: &str = "udp";

pub struct LinuxFirewall {
    ufw_conf: PathBuf,
}

impl LinuxFirewall {
    pub fn new() -> Self {
        Self { ufw_conf: UFW_CONF.into() }
    }
}

impl Default for LinuxFirewall {
    fn default() -> Self {
        Self::new()
    }
}

impl FirewallCheck for LinuxFirewall {
    fn check(&self, port: u16, interface: &str, _first_listen: bool) -> Option<FirewallNotice> {
        if firewall_cmd(&[STATE_FLAG]).is_some_and(|state| state.trim() == RUNNING) {
            let zone = firewall_cmd(&[&format!("--get-zone-of-interface={interface}")]).or_else(|| firewall_cmd(&[DEFAULT_ZONE_FLAG]))?;
            let zone = zone.trim();
            // The zone name ends up in a command the user pastes into a shell: only a plain name gets there.
            if !is_zone_name(zone) {
                return None;
            }
            let zone_flag = format!("--zone={zone}");
            let ports = firewall_cmd(&[&zone_flag, LIST_PORTS_FLAG]).unwrap_or_default();
            let services = firewall_cmd(&[&zone_flag, LIST_SERVICES_FLAG]).unwrap_or_default();
            return (!firewalld_allows(port, &ports, &services)).then(|| FirewallNotice::LinuxFirewall { commands: vec![firewalld_command(port, zone)] });
        }
        let ufw_on = fs::read_to_string(&self.ufw_conf).is_ok_and(|conf| ufw_enabled(&conf));
        ufw_on.then(|| FirewallNotice::LinuxFirewall { commands: vec![ufw_command(port)] })
    }
}

/// firewalld's own rule for zone names, minus `/`: letters, digits, `-` and `_`.
pub fn is_zone_name(zone: &str) -> bool {
    !zone.is_empty() && zone.len() <= MAX_ZONE_NAME_BYTES && zone.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// stdout of a successful `firewall-cmd` (read-only queries need no root); `None` when it fails or isn't installed.
fn firewall_cmd(args: &[&str]) -> Option<String> {
    let output = Command::new(FIREWALL_CMD).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `ports` and `services` as `firewall-cmd --list-ports` / `--list-services` print them.
pub fn firewalld_allows(port: u16, ports: &str, services: &str) -> bool {
    let mdns = services.split_whitespace().any(|service| service == MDNS_SERVICE) || ports_allow(ports, MDNS_PORT, UDP);
    ports_allow(ports, port, TCP) && mdns
}

/// Entries like `47878/tcp` or `1025-65535/udp`.
fn ports_allow(ports: &str, port: u16, protocol: &str) -> bool {
    ports.split_whitespace().any(|entry| {
        let Some((range, entry_protocol)) = entry.split_once('/') else { return false };
        let (low, high) = range.split_once('-').unwrap_or((range, range));
        let covers = matches!((low.parse::<u16>(), high.parse::<u16>()), (Ok(low), Ok(high)) if (low..=high).contains(&port));
        entry_protocol == protocol && covers
    })
}

pub fn ufw_enabled(conf: &str) -> bool {
    conf.lines().filter_map(|line| line.trim().split_once('=')).any(|(key, value)| key.trim() == UFW_ENABLED_KEY && value.trim().trim_matches('"') == UFW_YES)
}

pub fn firewalld_command(port: u16, zone: &str) -> String {
    format!("sudo firewall-cmd --zone={zone} --add-port={port}/tcp --add-service=mdns --permanent && sudo firewall-cmd --reload")
}

pub fn ufw_command(port: u16) -> String {
    format!("sudo ufw allow {port}/tcp && sudo ufw allow {MDNS_PORT}/udp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fedora_workstation_allows_the_helper() {
        assert!(firewalld_allows(47878, "1025-65535/tcp 1025-65535/udp\n", "dhcpv6-client samba-client ssh\n"));
    }

    #[test]
    fn a_strict_zone_needs_the_port_and_mdns() {
        assert!(!firewalld_allows(47878, "", "dhcpv6-client ssh"));
        assert!(!firewalld_allows(47878, "47878/tcp", "ssh"), "mDNS still blocked");
        assert!(!firewalld_allows(47878, "47878/udp", "mdns"), "wrong protocol");
        assert!(!firewalld_allows(47878, "1025-40000/tcp", "mdns"));
        assert!(firewalld_allows(47878, "47878/tcp", "mdns ssh"));
        assert!(firewalld_allows(47878, "47878/tcp 5353/udp", ""));
        assert!(!firewalld_allows(47878, "oops/tcp 1-x/tcp", "mdns"));
    }

    #[test]
    fn ufw_is_on_only_when_enabled_says_yes() {
        assert!(ufw_enabled("# comment\nENABLED=yes\nLOGLEVEL=low\n"));
        assert!(ufw_enabled("ENABLED=\"yes\""));
        assert!(!ufw_enabled("ENABLED=no\n"));
        assert!(!ufw_enabled("# ENABLED=yes is the switch\n"));
    }

    #[test]
    fn only_plain_zone_names_reach_the_command() {
        for zone in ["public", "FedoraWorkstation", "home-lan", "my_zone1"] {
            assert!(is_zone_name(zone), "{zone}");
        }
        for zone in ["", "public; rm -rf ~", "a b", "$(id)", "zone`id`", "pub/lic", "é", &"z".repeat(MAX_ZONE_NAME_BYTES + 1)] {
            assert!(!is_zone_name(zone), "{zone}");
        }
    }

    #[test]
    fn the_commands_name_the_port_and_zone() {
        assert_eq!(
            firewalld_command(47878, "public"),
            "sudo firewall-cmd --zone=public --add-port=47878/tcp --add-service=mdns --permanent && sudo firewall-cmd --reload"
        );
        assert_eq!(ufw_command(47900), "sudo ufw allow 47900/tcp && sudo ufw allow 5353/udp");
    }
}
