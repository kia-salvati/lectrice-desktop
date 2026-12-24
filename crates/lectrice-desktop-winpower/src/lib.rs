//! What Windows says about the power supply (`GetSystemPowerStatus`), and a request to stay awake
//! (`PowerCreateRequest`). On other systems the crate is empty.
#![cfg(windows)]

use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, PowerCreateRequest, PowerRequestSystemRequired, PowerSetRequest, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows_sys::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};

/// The two fields of `SYSTEM_POWER_STATUS` as Windows gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerStatus {
    pub ac_line_status: u8,
    pub battery_flag: u8,
}

pub fn power_status() -> io::Result<PowerStatus> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: `status` is a writable SYSTEM_POWER_STATUS, which has no size field to fill in.
    let ok = unsafe { GetSystemPowerStatus(&mut status) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(PowerStatus { ac_line_status: status.ACLineStatus, battery_flag: status.BatteryFlag })
}

/// Until it is dropped, Windows doesn't sleep because nobody uses the computer; the screen may turn off, and "Sleep"
/// and the lid still work. Unlike `SetThreadExecutionState` it belongs to the process, not to a thread, and several
/// don't disturb each other. Windows drops it when the process ends.
pub struct StayAwake {
    _request: OwnedHandle,
}

impl StayAwake {
    /// `reason` is shown by `powercfg /requests`.
    pub fn new(reason: &str) -> io::Result<Self> {
        let mut reason: Vec<u16> = reason.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: reason.as_mut_ptr() },
        };
        // SAFETY: `context` and the zero-ended string it points at live until the call returns; Windows copies them.
        let handle = unsafe { PowerCreateRequest(&context) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a valid handle that nothing else owns; `CloseHandle` is the documented way to end it.
        let request = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: `request` is an open power request.
        let ok = unsafe { PowerSetRequest(request.as_raw_handle(), PowerRequestSystemRequired) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { _request: request })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_answers() {
        assert!(matches!(power_status().unwrap().ac_line_status, 0 | 1 | 255));
        let one = StayAwake::new("test one").unwrap();
        let two = StayAwake::new("test two").unwrap();
        drop(one);
        drop(two);
    }
}
