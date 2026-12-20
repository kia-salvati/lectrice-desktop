//! How much memory Windows still gives this process.

use tracing::warn;

use crate::platform::memory::AvailableMemory;

const SERVICE: &str = "windows_memory";

pub struct WindowsMemory;

impl AvailableMemory for WindowsMemory {
    fn available_bytes(&self) -> Option<u64> {
        lectrice_desktop_winmem::available_bytes().inspect_err(|error| warn!(service = SERVICE, error = %error, "Free memory unknown")).ok()
    }
}
