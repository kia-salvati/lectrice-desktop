//! How much memory Windows still gives this process (`GlobalMemoryStatusEx`). On other systems the crate is empty.
#![cfg(windows)]

use std::io;

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub struct Available {
    pub ram_bytes: u64,
    /// RAM and page file. Windows promises only memory it has, so an allocation beyond this number fails at once.
    pub commit_bytes: u64,
}

pub fn available() -> io::Result<Available> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a writable MEMORYSTATUSEX whose `dwLength` says its size, as the call asks.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Available { ram_bytes: status.ullAvailPhys, commit_bytes: status.ullAvailPageFile })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_says_how_much_is_left() {
        let available = available().unwrap();
        assert!(available.ram_bytes > 1_000_000 && available.commit_bytes > 1_000_000);
    }
}
