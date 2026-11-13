//! Which network interfaces and addresses the helper may use (H0 §5): never loopback, VPN overlays, containers or
//! virtual machines' bridges, and only RFC 1918 IPv4 (the phone dials IPv4; IPv6 is off in v1).

use std::net::Ipv4Addr;

const LOOPBACK: &str = "lo";
/// Interface names that are never the home network (Linux names, then Windows' friendly-name prefix for WSL and
/// Hyper-V). Case-sensitive, so Windows' "Local Area Connection" isn't taken for `lo`.
const SKIPPED_PREFIXES: &[&str] = &[
    "docker",
    "br-",
    "virbr",
    "veth",
    "vnet",
    "vmnet",
    "vboxnet",
    "tailscale",
    "wg",
    "tun",
    "tap",
    "zt",
    "lxc",
    "lxd",
    "cni",
    "flannel",
    "podman",
    "utun",
    "vEthernet",
];
/// Windows names these adapters after the product, anywhere in the name (any case).
const SKIPPED_WORDS: &[&str] = &["virtualbox", "vmware", "tailscale", "zerotier", "wireguard", "loopback"];

const DOCKER_DEFAULT: (Ipv4Addr, u8) = (Ipv4Addr::new(172, 17, 0, 0), 16);
const LIBVIRT_DEFAULT: (Ipv4Addr, u8) = (Ipv4Addr::new(192, 168, 122, 0), 24);

pub fn is_skipped_interface(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name == LOOPBACK || SKIPPED_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) || SKIPPED_WORDS.iter().any(|word| lower.contains(word))
}

/// A private home-network address: RFC 1918, minus the Docker and libvirt default ranges. CGNAT (100.64/10, used by
/// Tailscale) and link-local (169.254/16) are not private in this sense.
pub fn is_home_address(address: Ipv4Addr) -> bool {
    address.is_private() && !in_range(address, DOCKER_DEFAULT) && !in_range(address, LIBVIRT_DEFAULT)
}

pub fn is_usable(name: &str, address: Ipv4Addr) -> bool {
    !is_skipped_interface(name) && is_home_address(address)
}

fn in_range(address: Ipv4Addr, (network, prefix): (Ipv4Addr, u8)) -> bool {
    let mask = u32::MAX << (32 - u32::from(prefix));
    u32::from(address) & mask == u32::from(network) & mask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_and_overlay_interfaces_are_skipped() {
        for name in
            ["lo", "docker0", "br-1a2b", "virbr0", "veth12", "tailscale0", "wg0", "tun0", "zt7nnig26", "vEthernet (WSL)", "VirtualBox Host-Only", "Tailscale"]
        {
            assert!(is_skipped_interface(name), "{name}");
        }
        assert!(is_skipped_interface("Loopback Pseudo-Interface 1"));
        for name in ["wlp2s0", "eth0", "enp3s0", "Wi-Fi", "Ethernet", "Local Area Connection"] {
            assert!(!is_skipped_interface(name), "{name}");
        }
    }

    #[test]
    fn only_home_ranges_count() {
        for address in ["192.168.1.20", "10.0.0.5", "172.16.4.1", "172.31.255.1"] {
            assert!(is_home_address(address.parse().unwrap()), "{address}");
        }
        for address in ["172.17.0.2", "192.168.122.1", "100.64.0.1", "169.254.3.4", "127.0.0.1", "8.8.8.8", "172.32.0.1"] {
            assert!(!is_home_address(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn both_rules_apply() {
        assert!(is_usable("wlp2s0", Ipv4Addr::new(192, 168, 50, 187)));
        assert!(!is_usable("docker0", Ipv4Addr::new(192, 168, 50, 187)));
        assert!(!is_usable("wlp2s0", Ipv4Addr::new(100, 100, 1, 1)));
    }
}
