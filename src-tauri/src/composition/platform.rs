//! The adapter table: the only place that picks an OS's adapters.

#[cfg(target_os = "linux")]
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use lectrice_desktop_infra::FfmpegLocator;
use lectrice_desktop_infra::link::MdnsAdvertiser;
use lectrice_desktop_infra::platform::helper::SystemMemory;
use lectrice_desktop_infra::platform::notice::{ActivationToken, NoticePressed, Notifier};
use lectrice_desktop_infra::platform::power::{AwakeReason, PowerSource, SleepInhibitor};
use lectrice_desktop_infra::voice::OnStarted;
use lectrice_domain::{AppResult, MemoryProbe};
use tauri::{Runtime, Theme, WebviewWindow};

use crate::keep_awake::PoweredHold;
use crate::phone_helper::HelperPlatform;

/// The origin of the bundled page (Tauri's rule per OS); the router's CORS layer allows it.
#[cfg(target_os = "linux")]
pub const APP_ORIGIN: &str = "tauri://localhost";
#[cfg(target_os = "windows")]
pub const APP_ORIGIN: &str = "http://tauri.localhost";

#[cfg(target_os = "linux")]
const URI_LIST: &str = "text/uri-list";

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
pub fn helper_platform(services: &DesktopServices) -> HelperPlatform {
    use lectrice_desktop_infra::platform::linux::{firewall::LinuxFirewall, network::ProcNetworkIdentity};
    HelperPlatform {
        network: Arc::new(ProcNetworkIdentity::new()),
        firewall: Arc::new(LinuxFirewall::new()),
        sleep: services.sleep.clone(),
        advertiser: Arc::new(MdnsAdvertiser),
    }
}

#[cfg(target_os = "windows")]
pub fn helper_platform(services: &DesktopServices) -> HelperPlatform {
    use lectrice_desktop_infra::platform::windows::helper::{GatewayNetworkIdentity, WindowsFirewall};
    HelperPlatform {
        network: Arc::new(GatewayNetworkIdentity),
        firewall: Arc::new(WindowsFirewall),
        sleep: services.sleep.clone(),
        advertiser: Arc::new(MdnsAdvertiser),
    }
}

/// What the desktop does for the app: holding off sleep and showing notifications. One for the whole app, so that all its calls
/// to a desktop that hangs wait on the same single thread.
pub struct DesktopServices {
    pub sleep: Arc<dyn SleepInhibitor>,
    #[cfg(target_os = "linux")]
    bus: Arc<lectrice_desktop_infra::platform::linux::desktop_bus::DesktopBus>,
}

#[cfg(target_os = "linux")]
impl DesktopServices {
    pub fn start() -> AppResult<Self> {
        use lectrice_desktop_infra::platform::linux::{desktop_bus::DesktopBus, power::DesktopSleepInhibitor};
        let bus = DesktopBus::start()?;
        Ok(Self { sleep: Arc::new(DesktopSleepInhibitor::new(bus.clone())), bus })
    }

    /// A program of ours that uses much memory must not take the app along when the system ends it.
    pub fn separate_from_app(&self, name: &'static str) -> Option<OnStarted> {
        let units = lectrice_desktop_infra::platform::linux::own_unit::OwnUnits::new(self.bus.clone());
        Some(Box::new(move |process| units.move_there(name, process)))
    }

    /// `app_id`: the identifier in `tauri.conf.json`, by which Windows knows an installed app.
    pub fn notifier(&self, _app_id: &str, pressed: NoticePressed) -> Arc<dyn Notifier> {
        Arc::new(lectrice_desktop_infra::platform::linux::notifications::DesktopNotifier::new(self.bus.clone(), pressed))
    }
}

#[cfg(target_os = "windows")]
impl DesktopServices {
    pub fn start() -> AppResult<Self> {
        Ok(Self { sleep: Arc::new(lectrice_desktop_infra::platform::windows::power::PowerRequestInhibitor) })
    }

    /// Windows ends no process because another one ran out of memory.
    pub fn separate_from_app(&self, _name: &'static str) -> Option<OnStarted> {
        None
    }

    pub fn notifier(&self, app_id: &str, pressed: NoticePressed) -> Arc<dyn Notifier> {
        Arc::new(lectrice_desktop_infra::platform::windows::notifications::ToastNotifier::new(app_id, pressed))
    }
}

impl DesktopServices {
    pub fn powered_hold(&self, reason: AwakeReason) -> PoweredHold {
        PoweredHold::new(reason, self.sleep.clone(), power_source())
    }
}

#[cfg(target_os = "linux")]
pub fn power_source() -> Arc<dyn PowerSource> {
    Arc::new(lectrice_desktop_infra::platform::linux::power::SysfsPower::new())
}

#[cfg(target_os = "windows")]
pub fn power_source() -> Arc<dyn PowerSource> {
    Arc::new(lectrice_desktop_infra::platform::windows::power::WindowsPower)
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

/// What the system's toolkit draws for the window. `theme` is the one the window has.
#[cfg(target_os = "linux")]
pub fn theme_toolkit<R: Runtime>(window: &WebviewWindow<R>, theme: Theme) -> tauri::Result<()> {
    window.run_on_main_thread(move || super::gtk_look::follow(theme))
}

/// The web view draws its lists itself, and the title bar follows the window.
#[cfg(target_os = "windows")]
pub fn theme_toolkit<R: Runtime>(_window: &WebviewWindow<R>, _theme: Theme) -> tauri::Result<()> {
    Ok(())
}

/// `lost` hears why the process that draws the page ended, and answers whether the page is loaded again. A page that answers neither
/// mouse nor keys for `patience` never will: its process is ended, so that it counts as lost, too.
#[cfg(target_os = "linux")]
pub fn on_page_process_lost<R: Runtime>(window: &WebviewWindow<R>, patience: Duration, lost: impl Fn(&str) -> bool + Send + 'static) -> tauri::Result<()> {
    use webkit2gtk::WebViewExt;
    window.with_webview(move |webview| {
        let view = webview.inner();
        view.connect_web_process_terminated(move |view, reason| {
            if lost(&format!("{reason:?}")) {
                view.reload();
            }
        });
        // WebKit says it when an event was not answered for some seconds, and again when the page is back.
        let changes = Rc::new(Cell::new(0_u32));
        view.connect_is_web_process_responsive_notify(move |view| {
            changes.set(changes.get().wrapping_add(1));
            if view.is_web_process_responsive() {
                return;
            }
            let (view, changes, silent_since) = (view.clone(), changes.clone(), changes.get());
            gtk::glib::timeout_add_local_once(patience, move || {
                if changes.get() == silent_since {
                    view.terminate_web_process();
                }
            });
        });
    })
}

/// WebView2 shows a page of its own then, which offers to load ours again. Not seen on a Windows PC.
#[cfg(target_os = "windows")]
pub fn on_page_process_lost<R: Runtime>(_window: &WebviewWindow<R>, _patience: Duration, _lost: impl Fn(&str) -> bool + Send + 'static) -> tauri::Result<()> {
    Ok(())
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

/// `dropped` hears of every drop of files on the page, before the page does. It only listens: the page sees the drag as ever.
///
/// WebKitGTK gives no page the files of a drop since its cure of CVE-2025-13947 (in 2.50; https://webkit.org/b/271957): the page is told
/// "some files", and gets none.
#[cfg(target_os = "linux")]
pub fn on_files_dropped<R: Runtime>(window: &WebviewWindow<R>, dropped: impl Fn(Vec<PathBuf>) + Send + 'static) -> tauri::Result<()> {
    use gtk::prelude::{DragContextExtManual, WidgetExt};
    window.with_webview(move |webview| {
        let view = webview.inner();
        // WebKit asks for the names as soon as a drag comes over the window.
        let over = Rc::new(RefCell::new(Vec::new()));
        view.connect_drag_data_received({
            let over = over.clone();
            move |_, drag, _, _, data, _, _| {
                if data.data_type().name() == URI_LIST {
                    let is_own = drag.drag_get_source_widget().is_some();
                    *over.borrow_mut() = if is_own { Vec::new() } else { local_files(&data.uris()) };
                }
            }
        });
        view.connect_drag_drop(move |_, _, _, _, _| {
            dropped(over.take());
            false
        });
    })
}

#[cfg(target_os = "linux")]
fn local_files(addresses: &[gtk::glib::GString]) -> Vec<PathBuf> {
    addresses.iter().filter_map(|address| gtk::glib::filename_from_uri(address).ok()).map(|(path, _)| path).collect()
}

/// WebView2 gives the page the files itself.
#[cfg(target_os = "windows")]
pub fn on_files_dropped<R: Runtime>(_window: &WebviewWindow<R>, _dropped: impl Fn(Vec<PathBuf>) + Send + 'static) -> tauri::Result<()> {
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("Lectrice desktop builds for Linux and Windows only.");

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_drag_names_files_as_addresses() {
        let addresses = ["file:///home/a/Garden%20Plans.pdf", "file:///b/%C3%BC%25.pdf", "https://example.com/c.pdf", "smb://server/d.pdf", "file://e.pdf", ""];
        assert_eq!(local_files(&addresses.map(Into::into)), ["/home/a/Garden Plans.pdf", "/b/ü%.pdf"].map(PathBuf::from));
    }
}
