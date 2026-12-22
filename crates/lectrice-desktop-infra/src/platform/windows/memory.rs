//! How much memory Windows still gives this process and the ones it starts.

use lectrice_domain::{FreeMemory, MemoryProbe};
use tracing::warn;

const SERVICE: &str = "windows_memory";

pub struct WindowsMemory;

impl MemoryProbe for WindowsMemory {
    fn free_memory(&self) -> Option<FreeMemory> {
        let available = lectrice_desktop_winmem::available().inspect_err(|error| warn!(service = SERVICE, error = %error, "Free memory unknown")).ok()?;
        Some(FreeMemory { ram_bytes: available.ram_bytes.min(available.commit_bytes), with_swap_bytes: available.commit_bytes })
    }
}
