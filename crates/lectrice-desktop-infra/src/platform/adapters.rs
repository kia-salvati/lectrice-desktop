//! Which network the computer is on, from the OS's adapter list (Windows). The network is known by its gateway's MAC
//! address, like on Linux (`linux/network.rs`). Only the choice is here, so it is tested on every OS; reading the
//! list is the Windows adapter's job.

use std::net::Ipv4Addr;

use crate::link::interfaces::{is_home_address, is_skipped_interface};
use crate::platform::helper::{CurrentNetwork, GATEWAY_ID_PREFIX};

const MAC_SEPARATOR: &str = ":";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterFacts {
    /// The OS's own id for the adapter; the MAC lookup takes it.
    pub id: u64,
    pub name: String,
    pub up: bool,
    /// Lower is preferred by the OS's routing.
    pub metric: u32,
    pub addresses: Vec<Ipv4Addr>,
    pub gateways: Vec<Ipv4Addr>,
}

/// The preferred adapter that is up, isn't a VPN or a virtual bridge, has a home-range address and a gateway whose
/// MAC address `gateway_mac` knows. `None` otherwise: an unidentified network is never taken for an allowed one.
pub fn current_network<const N: usize>(adapters: &[AdapterFacts], gateway_mac: impl Fn(&AdapterFacts, Ipv4Addr) -> Option<[u8; N]>) -> Option<CurrentNetwork> {
    let mut candidates: Vec<&AdapterFacts> = adapters.iter().filter(|adapter| adapter.up && !is_skipped_interface(&adapter.name)).collect();
    candidates.sort_by_key(|adapter| adapter.metric);
    candidates.into_iter().find_map(|adapter| {
        let own: Vec<Ipv4Addr> = adapter.addresses.iter().copied().filter(|address| is_home_address(*address)).collect();
        if own.is_empty() {
            return None;
        }
        let mac = adapter.gateways.iter().find_map(|gateway| gateway_mac(adapter, *gateway))?;
        let mac = mac.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(MAC_SEPARATOR);
        Some(CurrentNetwork { id: format!("{GATEWAY_ID_PREFIX}{mac}"), interface: adapter.name.clone(), addresses: own })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 1);
    const ROUTER_MAC: [u8; 6] = [0x02, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e];

    fn wifi() -> AdapterFacts {
        AdapterFacts { id: 1, name: "Wi-Fi".into(), up: true, metric: 35, addresses: vec![Ipv4Addr::new(192, 168, 7, 20)], gateways: vec![ROUTER] }
    }

    fn known_router(_: &AdapterFacts, gateway: Ipv4Addr) -> Option<[u8; 6]> {
        (gateway == ROUTER).then_some(ROUTER_MAC)
    }

    #[test]
    fn the_network_is_the_gateways_mac_address() {
        let network = current_network(&[wifi()], known_router).unwrap();

        assert_eq!(network.id, "gw-02:1a:2b:3c:4d:5e");
        assert_eq!(network.interface, "Wi-Fi");
        assert_eq!(network.addresses, [Ipv4Addr::new(192, 168, 7, 20)]);
    }

    #[test]
    fn no_network_until_the_gateways_mac_is_known() {
        assert_eq!(current_network(&[wifi()], |_, _| None::<[u8; 6]>), None);
        assert_eq!(current_network(&[AdapterFacts { gateways: Vec::new(), ..wifi() }], known_router), None);
    }

    #[test]
    fn adapters_that_are_down_virtual_or_without_a_home_address_are_skipped() {
        let down = AdapterFacts { up: false, ..wifi() };
        let vpn = AdapterFacts { name: "Tailscale".into(), metric: 5, ..wifi() };
        let hyper_v = AdapterFacts { name: "vEthernet (WSL)".into(), metric: 5, ..wifi() };
        let public_address = AdapterFacts { addresses: vec![Ipv4Addr::new(100, 64, 0, 9)], ..wifi() };

        assert_eq!(current_network(&[down, vpn, hyper_v, public_address], known_router), None);
    }

    #[test]
    fn the_lowest_metric_wins_and_only_its_home_addresses_are_used() {
        let cable =
            AdapterFacts { name: "Ethernet".into(), metric: 25, addresses: vec![Ipv4Addr::new(169, 254, 3, 4), Ipv4Addr::new(192, 168, 7, 30)], ..wifi() };

        let network = current_network(&[wifi(), cable], known_router).unwrap();

        assert_eq!(network.interface, "Ethernet");
        assert_eq!(network.addresses, [Ipv4Addr::new(192, 168, 7, 30)]);
    }
}
