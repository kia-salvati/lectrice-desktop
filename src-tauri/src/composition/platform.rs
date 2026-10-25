//! The adapter table: the only place that picks an OS's adapters.

use std::path::Path;

use lectrice_desktop_infra::FfmpegLocator;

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

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("Lectrice desktop builds for Linux and Windows only.");
