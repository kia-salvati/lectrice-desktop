//! The adapter table: the only place that picks an OS's adapters.

use std::path::Path;
use std::sync::Arc;

use lectrice_desktop_infra::FfmpegLocator;
use lectrice_desktop_infra::link::MdnsAdvertiser;
use lectrice_desktop_infra::platform::helper::{KeepAwakeInhibitor, SystemMemory};
use lectrice_desktop_infra::platform::memory::AvailableMemory;

use crate::phone_helper::HelperPlatform;

/// The origin of the bundled page (Tauri's rule per OS); the router's CORS layer allows it.
#[cfg(target_os = "linux")]
pub const APP_ORIGIN: &str = "tauri://localhost";
#[cfg(target_os = "windows")]
pub const APP_ORIGIN: &str = "http://tauri.localhost";

/// Linux uses the system's ffmpeg, so it doesn't look in the app's resources.
#[cfg(target_os = "linux")]
pub fn ffmpeg_locator(_resource_dir: &Path) -> impl FfmpegLocator + use<> {
    lectrice_desktop_infra::platform::linux::SystemFfmpeg::from_env()
}

#[cfg(target_os = "windows")]
pub fn ffmpeg_locator(resource_dir: &Path) -> impl FfmpegLocator + use<> {
    lectrice_desktop_infra::platform::windows::BundledFfmpeg::new(resource_dir)
}

/// The phone helper's OS adapters: network identity, firewall hint, idle-sleep hold, mDNS.
#[cfg(target_os = "linux")]
pub fn helper_platform() -> HelperPlatform {
    use lectrice_desktop_infra::platform::linux::{firewall::LinuxFirewall, network::ProcNetworkIdentity};
    HelperPlatform {
        network: Arc::new(ProcNetworkIdentity::new()),
        firewall: Arc::new(LinuxFirewall::new()),
        sleep: Arc::new(KeepAwakeInhibitor),
        advertiser: Arc::new(MdnsAdvertiser),
    }
}

#[cfg(target_os = "windows")]
pub fn helper_platform() -> HelperPlatform {
    use lectrice_desktop_infra::platform::windows::helper::{GatewayNetworkIdentity, WindowsFirewall};
    HelperPlatform {
        network: Arc::new(GatewayNetworkIdentity),
        firewall: Arc::new(WindowsFirewall),
        sleep: Arc::new(KeepAwakeInhibitor),
        advertiser: Arc::new(MdnsAdvertiser),
    }
}

#[cfg(target_os = "linux")]
pub fn system_memory() -> Arc<dyn SystemMemory> {
    Arc::new(lectrice_desktop_infra::platform::linux::system::ProcMemory::new())
}

#[cfg(target_os = "windows")]
pub fn system_memory() -> Arc<dyn SystemMemory> {
    Arc::new(lectrice_desktop_infra::platform::windows::helper::UnknownMemory)
}

/// What the desktop's own voice engine may still take.
#[cfg(target_os = "linux")]
pub fn available_memory() -> Arc<dyn AvailableMemory> {
    Arc::new(lectrice_desktop_infra::platform::linux::memory::LinuxMemory)
}

#[cfg(target_os = "windows")]
pub fn available_memory() -> Arc<dyn AvailableMemory> {
    Arc::new(lectrice_desktop_infra::platform::windows::memory::WindowsMemory)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("Lectrice desktop builds for Linux and Windows only.");
