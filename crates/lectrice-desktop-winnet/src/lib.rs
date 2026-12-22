//! What Windows knows about the network adapters (`GetAdaptersAddresses`) and the MAC address of a neighbour it has
//! already talked to (`GetIpNetEntry2`). Read-only: nothing is sent on the network and nothing is changed.
//!
//! With `lectrice-desktop-dpapi`, `lectrice-desktop-winmem` and `lectrice-desktop-winpower`, the only crates in the
//! workspace with `unsafe` (the others forbid it). Windows answers with linked lists inside a buffer we own; every
//! pointer is checked to lie inside that buffer before it is read, so a wrong answer can give wrong facts but never a
//! read outside the buffer. On other systems the crate is empty.
#![cfg(windows)]

use std::io;
use std::net::Ipv4Addr;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GetAdaptersAddresses, GetIpNetEntry2,
    IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, IP_ADAPTER_ADDRESSES_LH, IP_ADAPTER_GATEWAY_ADDRESS_LH, IP_ADAPTER_UNICAST_ADDRESS_LH, MIB_IPNET_ROW2,
};
use windows_sys::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
use windows_sys::Win32::Networking::WinSock::{AF_INET, IN_ADDR, IN_ADDR_0, NlnsIncomplete, NlnsUnreachable, SOCKADDR_IN, SOCKET_ADDRESS};

pub const MAC_BYTES: usize = 6;

/// Microsoft's advice for the first try; Windows says how much it needs when this is too small.
const FIRST_BUFFER_BYTES: u32 = 16 * 1024;
const MAX_BUFFER_BYTES: u32 = 1024 * 1024;
/// The adapter list can grow between the size answer and the next call.
const ATTEMPTS: usize = 3;
const WORD_BYTES: usize = size_of::<u64>();
/// Bounds for the walks, so a list that loops back on itself ends.
const MAX_ADAPTERS: usize = 256;
const MAX_ADDRESSES: usize = 64;
const MAX_NAME_UNITS: usize = 256;
const LIST_FLAGS: u32 = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;

/// A network adapter that isn't a loopback or a tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// The name Windows shows ("Wi-Fi", "Ethernet 2").
    pub name: String,
    /// Windows' own id for the adapter; [`neighbour_mac`] takes it.
    pub luid: u64,
    pub up: bool,
    /// Lower is preferred by Windows' routing.
    pub ipv4_metric: u32,
    pub addresses: Vec<Ipv4Addr>,
    pub gateways: Vec<Ipv4Addr>,
}

pub fn adapters() -> io::Result<Vec<Adapter>> {
    let mut bytes = FIRST_BUFFER_BYTES;
    for _ in 0..ATTEMPTS {
        if bytes > MAX_BUFFER_BYTES {
            break;
        }
        // Words, not bytes: the list's structs need 8-byte alignment.
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(WORD_BYTES)];
        bytes = (buffer.len() * WORD_BYTES) as u32;
        // SAFETY: `buffer` is writable for `bytes` bytes and aligned for IP_ADAPTER_ADDRESSES_LH; `bytes` is a valid
        // place for the size; the reserved pointer must be null. Windows writes at most `bytes` bytes.
        let status = unsafe { GetAdaptersAddresses(u32::from(AF_INET), LIST_FLAGS, ptr::null(), buffer.as_mut_ptr().cast(), &mut bytes) };
        match status {
            NO_ERROR => return Ok(read_adapters(&buffer)),
            ERROR_NO_DATA => return Ok(Vec::new()),
            // `bytes` now holds the size Windows asks for.
            ERROR_BUFFER_OVERFLOW => {}
            other => return Err(io::Error::from_raw_os_error(other as i32)),
        }
    }
    Err(io::Error::other("the adapter list didn't fit"))
}

/// The MAC address Windows has for `address` on that adapter, when it has talked to it and the entry is usable.
/// `None` otherwise; nothing is sent to find out.
pub fn neighbour_mac(luid: u64, address: Ipv4Addr) -> Option<[u8; MAC_BYTES]> {
    let mut row = MIB_IPNET_ROW2::default();
    // Writing one field of the zeroed union leaves its other bytes zero.
    row.Address.Ipv4 = SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: 0,
        sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(address.octets()) } },
        sin_zero: [0; 8],
    };
    row.InterfaceLuid = NET_LUID_LH { Value: luid };
    // SAFETY: `row` is a complete MIB_IPNET_ROW2 that lives across the call; Windows reads the address and the
    // adapter id from it and fills in the rest.
    let status = unsafe { GetIpNetEntry2(&mut row) };
    if status != NO_ERROR || row.State == NlnsUnreachable || row.State == NlnsIncomplete || row.PhysicalAddressLength as usize != MAC_BYTES {
        return None;
    }
    let mac: [u8; MAC_BYTES] = row.PhysicalAddress[..MAC_BYTES].try_into().ok()?;
    (mac != [0; MAC_BYTES]).then_some(mac)
}

/// True when a whole `T` at `pointer` lies inside `buffer` and is aligned for `T`.
fn inside<T>(buffer: &[u64], pointer: *const T) -> bool {
    let start = buffer.as_ptr() as usize;
    let end = start + size_of_val(buffer);
    let address = pointer as usize;
    !pointer.is_null() && pointer.is_aligned() && address >= start && address.checked_add(size_of::<T>()).is_some_and(|last| last <= end)
}

fn read_adapters(buffer: &[u64]) -> Vec<Adapter> {
    let mut found = Vec::new();
    let mut next: *const IP_ADAPTER_ADDRESSES_LH = buffer.as_ptr().cast();
    for _ in 0..MAX_ADAPTERS {
        if !inside(buffer, next) {
            break;
        }
        // SAFETY: `inside` proved a whole, aligned IP_ADAPTER_ADDRESSES_LH lies in `buffer`, which is initialised
        // (zeroed, then written by Windows), borrowed for this function and not written to meanwhile. The struct is
        // plain integers and raw pointers, so any bytes are a valid value.
        let adapter = unsafe { &*next };
        if adapter.IfType != IF_TYPE_SOFTWARE_LOOPBACK && adapter.IfType != IF_TYPE_TUNNEL {
            found.push(Adapter {
                name: wide_string(buffer, adapter.FriendlyName),
                // SAFETY: both views of this union are 64 bits of plain integer data.
                luid: unsafe { adapter.Luid.Value },
                up: adapter.OperStatus == IfOperStatusUp,
                ipv4_metric: adapter.Ipv4Metric,
                addresses: unicast_addresses(buffer, adapter.FirstUnicastAddress),
                gateways: gateway_addresses(buffer, adapter.FirstGatewayAddress),
            });
        }
        next = adapter.Next;
    }
    found
}

fn unicast_addresses(buffer: &[u64], first: *const IP_ADAPTER_UNICAST_ADDRESS_LH) -> Vec<Ipv4Addr> {
    let mut found = Vec::new();
    let mut next = first;
    for _ in 0..MAX_ADDRESSES {
        if !inside(buffer, next) {
            break;
        }
        // SAFETY: as in `read_adapters`: a whole, aligned struct of plain data inside the borrowed buffer.
        let entry = unsafe { &*next };
        found.extend(ipv4(buffer, &entry.Address));
        next = entry.Next;
    }
    found
}

fn gateway_addresses(buffer: &[u64], first: *const IP_ADAPTER_GATEWAY_ADDRESS_LH) -> Vec<Ipv4Addr> {
    let mut found = Vec::new();
    let mut next = first;
    for _ in 0..MAX_ADDRESSES {
        if !inside(buffer, next) {
            break;
        }
        // SAFETY: as in `read_adapters`: a whole, aligned struct of plain data inside the borrowed buffer.
        let entry = unsafe { &*next };
        found.extend(ipv4(buffer, &entry.Address));
        next = entry.Next;
    }
    found
}

fn ipv4(buffer: &[u64], address: &SOCKET_ADDRESS) -> Option<Ipv4Addr> {
    let pointer: *const SOCKADDR_IN = address.lpSockaddr.cast();
    let long_enough = usize::try_from(address.iSockaddrLength).is_ok_and(|length| length >= size_of::<SOCKADDR_IN>());
    if !long_enough || !inside(buffer, pointer) {
        return None;
    }
    // SAFETY: `inside` proved a whole, aligned SOCKADDR_IN of plain data lies in the borrowed buffer.
    let socket = unsafe { &*pointer };
    if socket.sin_family != AF_INET {
        return None;
    }
    // SAFETY: every view of this union is plain integer data; for AF_INET it is the address in network byte order.
    let raw = unsafe { socket.sin_addr.S_un.S_addr };
    Some(Ipv4Addr::from(raw.to_ne_bytes()))
}

/// The NUL-ended UTF-16 text at `start`, as far as it lies inside `buffer`.
fn wide_string(buffer: &[u64], start: *const u16) -> String {
    let mut units = Vec::new();
    let mut next = start;
    while units.len() < MAX_NAME_UNITS && inside(buffer, next) {
        // SAFETY: `inside` proved an aligned u16 lies in the borrowed, initialised buffer.
        let unit = unsafe { *next };
        if unit == 0 {
            break;
        }
        units.push(unit);
        next = next.wrapping_add(1);
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointers_outside_the_buffer_or_misaligned_are_refused() {
        let buffer = [0u64; 4];
        let start: *const u64 = buffer.as_ptr();

        assert!(inside(&buffer, start));
        assert!(inside(&buffer, start.wrapping_add(3)));
        assert!(!inside(&buffer, start.wrapping_add(4)));
        assert!(!inside(&buffer, start.wrapping_sub(1)));
        assert!(!inside(&buffer, ptr::null::<u64>()));
        assert!(!inside(&buffer, start.cast::<u8>().wrapping_add(1).cast::<u64>()));
        assert!(!inside(&buffer, start.wrapping_add(3).cast::<[u64; 2]>()));
    }

    /// Four UTF-16 units as they lie in memory.
    fn word(text: &str) -> u64 {
        let mut bytes = [0u8; WORD_BYTES];
        for (place, unit) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(text.encode_utf16()) {
            *place = unit.to_ne_bytes();
        }
        u64::from_ne_bytes(bytes)
    }

    #[test]
    fn text_ends_at_the_nul_or_the_buffer() {
        let ended = [word("Wi-F"), word("i\0xx")];
        let unended = [word("abcd")];

        assert_eq!(wide_string(&ended, ended.as_ptr().cast()), "Wi-Fi");
        assert_eq!(wide_string(&unended, unended.as_ptr().cast()), "abcd");
        assert_eq!(wide_string(&ended, ptr::null()), "");
    }

    #[test]
    fn this_computers_adapters_can_be_listed() {
        let adapters = adapters().unwrap();

        // A machine that runs tests has at least one adapter with a name; an unknown neighbour has no MAC.
        assert!(adapters.iter().all(|adapter| !adapter.name.is_empty()));
        if let Some(adapter) = adapters.first() {
            assert_eq!(neighbour_mac(adapter.luid, Ipv4Addr::new(203, 0, 113, 1)), None);
        }
    }
}
