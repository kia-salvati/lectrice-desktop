//! Windows parts of the phone helper. Several are first versions (checked on the user's PC):
//! - Windows' own Public / Private mark for the network isn't read (TODO: `INetworkListManager`), so there is no
//!   Public-network notice; the helper's own allow-list and Windows Defender Firewall are the guards;
//! - memory is reported as unknown, so no second engine is loaded for a phone.
//!
//! Win32 calls are ruled out in our own crates by this workspace's `unsafe_code = "forbid"`. The four reviewed
//! exceptions are small crates of their own: `lectrice-desktop-winnet` reads the adapters and the gateway's MAC
//! address ([`GatewayNetworkIdentity`]), `lectrice-desktop-dpapi` wraps the identity key ([`seal_key`], [`open_key`]),
//! `lectrice-desktop-winmem` asks how much memory is left ([`super::memory`]), `lectrice-desktop-winpower` asks about
//! the power supply and holds off sleep ([`super::power`]).

use std::env;
use std::fs;
use std::io;
use std::path::{Component, Path, Prefix};

use tracing::warn;

use crate::platform::adapters::{AdapterFacts, current_network};
use crate::platform::device_names::is_device_name;
use crate::platform::helper::{CurrentNetwork, FirewallCheck, FirewallNotice, MemoryInfo, NetworkIdentity, OpenedKey, SystemMemory};
use crate::platform::write_beside;

const SERVICE: &str = "windows_key";
const NETWORK_SERVICE: &str = "windows_network";
const COMPUTER_NAME_VARIABLE: &str = "COMPUTERNAME";
/// Shares Windows answers on without files behind them.
const NOT_FILE_SHARES: [&str; 3] = ["pipe", "mailslot", "IPC$"];
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;
/// Also answered while a deleted file inside is still open somewhere.
const ERROR_DIR_NOT_EMPTY: i32 = 145;
/// Starts a key file wrapped with DPAPI ("Lectrice key, DPAPI, format 1").
const SEALED_MAGIC: &[u8] = b"LKD1";
/// Mixed into the wrapping, so the blob only unwraps as this key.
const KEY_PURPOSE: &[u8] = b"lectrice-link identity key v1";

/// The network is known by its default gateway's MAC address, as Windows' neighbour table has it.
pub struct GatewayNetworkIdentity;

impl NetworkIdentity for GatewayNetworkIdentity {
    fn current(&self) -> Option<CurrentNetwork> {
        let adapters = lectrice_desktop_winnet::adapters()
            .inspect_err(|error| warn!(service = NETWORK_SERVICE, error = %error, "Cannot list the network adapters"))
            .ok()?;
        let facts: Vec<AdapterFacts> = adapters
            .into_iter()
            .map(|adapter| AdapterFacts {
                id: adapter.luid,
                name: adapter.name,
                up: adapter.up,
                metric: adapter.ipv4_metric,
                addresses: adapter.addresses,
                gateways: adapter.gateways,
            })
            .collect();
        current_network(&facts, |adapter, gateway| lectrice_desktop_winnet::neighbour_mac(adapter.id, gateway))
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

/// What Windows answers while another program has the file, or one inside the folder, open: a virus scanner reading
/// files just written, the search indexer, a backup. It passes within seconds.
pub fn is_file_in_use(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_DIR_NOT_EMPTY))
}

/// Whether looking at `path` is harmless: a drive or a share, not a device (`\\.\…`, or `COM1` in any folder) or a pipe of any
/// computer, which Windows opens like a file.
pub fn may_name_a_file(path: &Path) -> bool {
    if path.components().any(|part| matches!(part, Component::Normal(name) if is_device_name(&name.to_string_lossy()))) {
        return false;
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
    match prefix.kind() {
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => true,
        Prefix::UNC(_, share) | Prefix::VerbatimUNC(_, share) => !NOT_FILE_SHARES.iter().any(|name| share.eq_ignore_ascii_case(name)),
        _ => false,
    }
}

/// For reading.
pub fn open_without_waiting(path: &Path) -> io::Result<fs::File> {
    fs::File::open(path)
}

/// `%LOCALAPPDATA%` is the user's own by its default ACL.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

pub fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_beside(path, bytes, |temp| fs::File::create(temp))
}

/// A saved file keeps the access rules of the folder the user picked.
pub fn make_private_file(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// The key as it goes into its file: wrapped with the Windows user's DPAPI key, so a copy of the file is useless to
/// another account or on another machine. The wrapping is checked by unwrapping it at once; if Windows can't do it
/// the key is stored as it is (as before DPAPI, protected by the folder's access rules) and the log says so.
pub fn seal_key<const N: usize>(private: &[u8; N]) -> Vec<u8> {
    let wrapped = lectrice_desktop_dpapi::protect(private, KEY_PURPOSE).and_then(|wrapped| match lectrice_desktop_dpapi::unprotect(&wrapped, KEY_PURPOSE) {
        Ok(back) if back == private => Ok(wrapped),
        Ok(_) => Err(io::Error::other("the wrapped key didn't unwrap to itself")),
        Err(error) => Err(error),
    });
    match wrapped {
        Ok(wrapped) => [SEALED_MAGIC, wrapped.as_slice()].concat(),
        Err(error) => {
            warn!(service = SERVICE, error = %error, "Cannot wrap the key with DPAPI; storing it unwrapped");
            private.to_vec()
        }
    }
}

/// The key from its file: a DPAPI-wrapped one, or the plain key an older version wrote (`sealed: false`, so the
/// caller writes it again wrapped). `None` when it is neither, or it was wrapped by another user or machine.
pub fn open_key<const N: usize>(stored: &[u8]) -> Option<OpenedKey<N>> {
    match stored.strip_prefix(SEALED_MAGIC) {
        Some(wrapped) => {
            let plain = lectrice_desktop_dpapi::unprotect(wrapped, KEY_PURPOSE)
                .inspect_err(|error| warn!(service = SERVICE, error = %error, "Cannot unwrap the key with DPAPI"))
                .ok()?;
            Some(OpenedKey { private: plain.as_slice().try_into().ok()?, sealed: true })
        }
        None => Some(OpenedKey { private: stored.try_into().ok()?, sealed: false }),
    }
}
