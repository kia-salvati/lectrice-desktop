//! Which network the computer is on (security review S5): the default route's gateway, identified by its MAC address
//! (`/proc/net/route` + `/proc/net/arp`), and that interface's home-range IPv4 addresses.

use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;

use crate::link::interfaces::{is_home_address, is_skipped_interface};
use crate::platform::helper::{CurrentNetwork, NetworkId, NetworkIdentity};

const PROC_NET: &str = "/proc/net";
const ROUTE_FILE: &str = "route";
const ARP_FILE: &str = "arp";
const DEFAULT_DESTINATION: &str = "00000000";
const RTF_UP: u32 = 0x1;
const RTF_GATEWAY: u32 = 0x2;
/// `ATF_COM`: the entry's MAC address is known.
const ATF_COMPLETE: u32 = 0x2;
const EMPTY_MAC: &str = "00:00:00:00:00:00";
const NETWORK_ID_PREFIX: &str = "gw-";
const HEX: u32 = 16;

pub struct ProcNetworkIdentity {
    proc_net: PathBuf,
}

impl ProcNetworkIdentity {
    pub fn new() -> Self {
        Self { proc_net: PROC_NET.into() }
    }
}

impl Default for ProcNetworkIdentity {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkIdentity for ProcNetworkIdentity {
    fn current(&self) -> Option<CurrentNetwork> {
        let route = fs::read_to_string(self.proc_net.join(ROUTE_FILE)).ok()?;
        let arp = fs::read_to_string(self.proc_net.join(ARP_FILE)).ok()?;
        let addresses: Vec<(String, Ipv4Addr)> = if_addrs::get_if_addrs()
            .ok()?
            .into_iter()
            .filter_map(|interface| match interface.ip() {
                std::net::IpAddr::V4(address) => Some((interface.name, address)),
                std::net::IpAddr::V6(_) => None,
            })
            .collect();
        current_network(&route, &arp, &addresses)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultRoute {
    pub interface: String,
    pub gateway: Ipv4Addr,
    pub metric: u32,
}

/// The default routes through a gateway, lowest metric first.
pub fn default_routes(route_table: &str) -> Vec<DefaultRoute> {
    let mut routes: Vec<DefaultRoute> = route_table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let [interface, destination, gateway, flags, _refcnt, _use, metric, mask, ..] = fields.as_slice() else { return None };
            let flags = u32::from_str_radix(flags, HEX).ok()?;
            let is_default = *destination == DEFAULT_DESTINATION && *mask == DEFAULT_DESTINATION;
            (is_default && flags & (RTF_UP | RTF_GATEWAY) == RTF_UP | RTF_GATEWAY).then_some(())?;
            // The kernel prints the address as a host-order (little-endian) number.
            let gateway = Ipv4Addr::from(u32::from_str_radix(gateway, HEX).ok()?.swap_bytes());
            Some(DefaultRoute { interface: (*interface).to_string(), gateway, metric: metric.parse().ok()? })
        })
        .collect();
    routes.sort_by_key(|route| route.metric);
    routes
}

/// The gateway's MAC address on `interface`, when the neighbour table has a complete entry for it.
pub fn gateway_mac(arp_table: &str, gateway: Ipv4Addr, interface: &str) -> Option<String> {
    arp_table.lines().skip(1).find_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [address, _hw_type, flags, mac, _mask, device, ..] = fields.as_slice() else { return None };
        let complete = u32::from_str_radix(flags.trim_start_matches("0x"), HEX).ok()? & ATF_COMPLETE != 0;
        let matches = address.parse::<Ipv4Addr>().ok()? == gateway && *device == interface;
        (matches && complete && *mac != EMPTY_MAC).then(|| mac.to_ascii_lowercase())
    })
}

/// The first default route on a home interface with a home address. `None` until its gateway's MAC is known: an
/// unidentified network is never taken for an allowed one.
pub fn current_network(route_table: &str, arp_table: &str, addresses: &[(String, Ipv4Addr)]) -> Option<CurrentNetwork> {
    default_routes(route_table).into_iter().filter(|route| !is_skipped_interface(&route.interface)).find_map(|route| {
        let own: Vec<Ipv4Addr> =
            addresses.iter().filter(|(name, address)| *name == route.interface && is_home_address(*address)).map(|(_, address)| *address).collect();
        if own.is_empty() {
            return None;
        }
        let mac = gateway_mac(arp_table, route.gateway, &route.interface)?;
        Some(CurrentNetwork { id: NetworkId::Known(format!("{NETWORK_ID_PREFIX}{mac}")), interface: route.interface, addresses: own })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROUTE: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
        tailscale0\t00000000\t0100000A\t0003\t0\t0\t10\t00000000\t0\t0\t0\n\
        wlp2s0\t00000000\t0132A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
        wlp2s0\t0032A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n\
        eth0\t00000000\t0101A8C0\t0001\t0\t0\t100\t00000000\t0\t0\t0\n";
    const ARP: &str = "IP address       HW type     Flags       HW address            Mask     Device\n\
        192.168.50.1     0x1         0x2         02:1A:2B:3C:4D:5E     *        wlp2s0\n\
        192.168.50.154   0x1         0x2         02:11:22:33:44:55     *        wlp2s0\n\
        192.168.1.1      0x1         0x0         00:00:00:00:00:00     *        eth0\n";

    fn addresses() -> Vec<(String, Ipv4Addr)> {
        vec![("lo".into(), Ipv4Addr::LOCALHOST), ("tailscale0".into(), Ipv4Addr::new(100, 90, 1, 2)), ("wlp2s0".into(), Ipv4Addr::new(192, 168, 50, 187))]
    }

    #[test]
    fn default_routes_are_read_lowest_metric_first() {
        let routes = default_routes(ROUTE);

        // eth0's route has no gateway flag, the subnet route isn't a default route.
        assert_eq!(
            routes,
            [
                DefaultRoute { interface: "tailscale0".into(), gateway: Ipv4Addr::new(10, 0, 0, 1), metric: 10 },
                DefaultRoute { interface: "wlp2s0".into(), gateway: Ipv4Addr::new(192, 168, 50, 1), metric: 600 },
            ]
        );
    }

    #[test]
    fn the_gateway_mac_needs_a_complete_entry_on_that_interface() {
        assert_eq!(gateway_mac(ARP, Ipv4Addr::new(192, 168, 50, 1), "wlp2s0").as_deref(), Some("02:1a:2b:3c:4d:5e"));
        assert_eq!(gateway_mac(ARP, Ipv4Addr::new(192, 168, 50, 1), "eth0"), None);
        assert_eq!(gateway_mac(ARP, Ipv4Addr::new(192, 168, 1, 1), "eth0"), None);
    }

    #[test]
    fn the_home_network_skips_vpn_routes() {
        let network = current_network(ROUTE, ARP, &addresses()).unwrap();

        assert_eq!(network.id, NetworkId::Known("gw-02:1a:2b:3c:4d:5e".into()));
        assert_eq!(network.interface, "wlp2s0");
        assert_eq!(network.addresses, [Ipv4Addr::new(192, 168, 50, 187)]);
    }

    #[test]
    fn no_network_without_the_gateway_mac_or_a_home_address() {
        let header_only = ARP.lines().next().unwrap();
        assert_eq!(current_network(ROUTE, header_only, &addresses()), None);
        assert_eq!(current_network(ROUTE, ARP, &[("wlp2s0".into(), Ipv4Addr::new(100, 64, 0, 9))]), None);
        assert_eq!(current_network("Iface\tDestination\n", ARP, &addresses()), None);
    }
}
