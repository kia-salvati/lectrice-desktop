//! The adapter table: the only place that picks an OS's adapters.

use std::path::Path;
use std::sync::Arc;

use lectrice_desktop_infra::FfmpegLocator;
use lectrice_desktop_infra::link::MdnsAdvertiser;
use lectrice_desktop_infra::platform::helper::SystemMemory;
use lectrice_desktop_infra::platform::notice::{ActivationToken, NoticePressed, Notifier};
use lectrice_desktop_infra::platform::power::{AwakeReason, PowerSource, SleepInhibitor};
use lectrice_domain::MemoryProbe;
use tauri::{Runtime, Theme, WebviewWindow};

use crate::keep_awake::PoweredHold;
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
        sleep: sleep_inhibitor(),
        advertiser: Arc::new(MdnsAdvertiser),
    }
}

#[cfg(target_os = "windows")]
pub fn helper_platform() -> HelperPlatform {
    use lectrice_desktop_infra::platform::windows::helper::{GatewayNetworkIdentity, WindowsFirewall};
    HelperPlatform {
        network: Arc::new(GatewayNetworkIdentity),
        firewall: Arc::new(WindowsFirewall),
        sleep: sleep_inhibitor(),
        advertiser: Arc::new(MdnsAdvertiser),
    }
}

#[cfg(target_os = "linux")]
pub fn sleep_inhibitor() -> Arc<dyn SleepInhibitor> {
    Arc::new(lectrice_desktop_infra::platform::linux::power::DesktopSleepInhibitor)
}

#[cfg(target_os = "windows")]
pub fn sleep_inhibitor() -> Arc<dyn SleepInhibitor> {
    Arc::new(lectrice_desktop_infra::platform::windows::power::PowerRequestInhibitor)
}

#[cfg(target_os = "linux")]
pub fn power_source() -> Arc<dyn PowerSource> {
    Arc::new(lectrice_desktop_infra::platform::linux::power::SysfsPower::new())
}

#[cfg(target_os = "windows")]
pub fn power_source() -> Arc<dyn PowerSource> {
    Arc::new(lectrice_desktop_infra::platform::windows::power::WindowsPower)
}

pub fn powered_hold(reason: AwakeReason) -> PoweredHold {
    PoweredHold::new(reason, sleep_inhibitor(), power_source())
}

/// `app_id`: the identifier in `tauri.conf.json`, by which Windows knows an installed app.
#[cfg(target_os = "linux")]
pub fn notifier(_app_id: &str, pressed: NoticePressed) -> Arc<dyn Notifier> {
    Arc::new(lectrice_desktop_infra::platform::linux::notifications::DesktopNotifier::new(pressed))
}

#[cfg(target_os = "windows")]
pub fn notifier(app_id: &str, pressed: NoticePressed) -> Arc<dyn Notifier> {
    Arc::new(lectrice_desktop_infra::platform::windows::notifications::ToastNotifier::new(app_id, pressed))
}

/// Lets the window use the press on a notice to come to the front; without it Wayland only marks the window. Call it on
/// the main thread.
#[cfg(target_os = "linux")]
pub fn allow_activation<R: Runtime>(window: &WebviewWindow<R>, token: &ActivationToken) {
    use gtk::prelude::GtkWindowExt;
    match window.gtk_window() {
        Ok(window) => window.set_startup_id(&token.0),
        Err(error) => tracing::warn!(service = "platform", error = %error, "Cannot use the activation token"),
    }
}

/// Windows lets the program whose notification was pressed come to the front.
#[cfg(target_os = "windows")]
pub fn allow_activation<R: Runtime>(_window: &WebviewWindow<R>, _token: &ActivationToken) {}

/// Gives the window back to the system's theme and says which one that is. Linux takes "no theme of its own" for the
/// light one until the system's changes the next time, so it is told what it is now.
#[cfg(target_os = "linux")]
pub fn follow_system_theme<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<Theme> {
    window.set_theme(None)?;
    let theme = window.theme()?;
    window.set_theme(Some(theme))?;
    Ok(theme)
}

#[cfg(target_os = "windows")]
pub fn follow_system_theme<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<Theme> {
    window.set_theme(None)?;
    window.theme()
}

#[cfg(target_os = "linux")]
pub fn system_memory() -> Arc<dyn SystemMemory> {
    Arc::new(lectrice_desktop_infra::platform::linux::system::ProcMemory::new())
}

#[cfg(target_os = "windows")]
pub fn system_memory() -> Arc<dyn SystemMemory> {
    Arc::new(lectrice_desktop_infra::platform::windows::helper::UnknownMemory)
}

/// What the desktop's own voice engine and the PDF worker may still take.
#[cfg(target_os = "linux")]
pub fn memory_probe() -> Arc<dyn MemoryProbe> {
    Arc::new(lectrice_infra::LinuxMemory)
}

#[cfg(target_os = "windows")]
pub fn memory_probe() -> Arc<dyn MemoryProbe> {
    Arc::new(lectrice_desktop_infra::platform::windows::memory::WindowsMemory)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("Lectrice desktop builds for Linux and Windows only.");
