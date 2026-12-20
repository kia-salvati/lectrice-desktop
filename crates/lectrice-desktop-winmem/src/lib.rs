//! How much memory Windows still gives this process (`GlobalMemoryStatusEx`). Windows promises only memory it has (RAM
//! and page file), so an allocation beyond this number fails at once. On other systems the crate is empty.
#![cfg(windows)]

use std::io;

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub fn available_bytes() -> io::Result<u64> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is a writable MEMORYSTATUSEX whose `dwLength` says its size, as the call asks.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(status.ullAvailPageFile)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_says_how_much_is_left() {
        assert!(available_bytes().unwrap() > 1_000_000);
    }
}
