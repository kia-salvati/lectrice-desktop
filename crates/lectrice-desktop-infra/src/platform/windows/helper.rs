//! Windows parts of the phone helper. Several are first versions (checked on the user's PC in H5):
//! - the network can't be identified yet (TODO: the network-profile GUID through `INetworkListManager`); until then
//!   Windows Defender Firewall's Public profile is the guard: on a Public network it blocks inbound connections;
//! - the Public-network notice isn't detected yet (same interface, TODO);
//! - memory is unknown (TODO: `GlobalMemoryStatusEx`), so no second engine is loaded for a phone;
//! - the identity key is a plain file in the user's `%LOCALAPPDATA%` (TODO: wrap it with DPAPI `CryptProtectData`,
//!   user scope, as H0 recommends). All three need Win32 calls, which this workspace's `unsafe_code = "forbid"` rules
//!   out in our own crates; they wait for a safe wrapper or a reviewed exception.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::net::IpAddr;
use std::path::Path;

use crate::link::interfaces::is_usable;
use crate::platform::helper::{CurrentNetwork, FirewallCheck, FirewallNotice, MemoryInfo, NetworkId, NetworkIdentity, SystemMemory};

const COMPUTER_NAME_VARIABLE: &str = "COMPUTERNAME";
const TEMP_EXTENSION: &str = "tmp";

/// Every usable adapter's home-range IPv4 addresses (Windows has no single "default route" file to read).
pub struct AdapterNetworkIdentity;

impl NetworkIdentity for AdapterNetworkIdentity {
    fn current(&self) -> Option<CurrentNetwork> {
        let usable: Vec<(String, std::net::Ipv4Addr)> = if_addrs::get_if_addrs()
            .ok()?
            .into_iter()
            .filter(|interface| interface.is_oper_up())
            .filter_map(|interface| match interface.ip() {
                IpAddr::V4(address) if is_usable(&interface.name, address) => Some((interface.name, address)),
                _ => None,
            })
            .collect();
        let interface = usable.first()?.0.clone();
        let addresses = usable.into_iter().map(|(_, address)| address).collect();
        Some(CurrentNetwork { id: NetworkId::Unverified, interface, addresses })
    }
}

pub struct WindowsFirewall;

impl FirewallCheck for WindowsFirewall {
    fn check(&self, _port: u16, _interface: &str, first_listen: bool) -> Option<FirewallNotice> {
        first_listen.then_some(FirewallNotice::WindowsFirstListen)
    }
}

pub struct UnknownMemory;

impl SystemMemory for UnknownMemory {
    fn read(&self) -> Option<MemoryInfo> {
        None
    }
}

pub fn host_name() -> Option<String> {
    env::var(COMPUTER_NAME_VARIABLE).ok()
}

/// `%LOCALAPPDATA%` is the user's own by its default ACL.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

pub fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(TEMP_EXTENSION);
    let mut file = fs::File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}
