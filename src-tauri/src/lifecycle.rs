//! Window and quit handling (spec §11.1, §11.6): a second launch focuses the window; closing during an export asks
//! first, and the export continues on the next start; only the app's page loads in the window.

use std::sync::Arc;

use lectrice_app::services::Services;
use lectrice_app::{RequestContext, UseCase};
use tauri::{AppHandle, Manager, Runtime, Url, Window, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tracing::{info, warn};

use crate::MAIN_WINDOW;
use crate::engine_host::EngineHost;

const SERVICE: &str = "lifecycle";
const QUIT_REQUEST_ID: &str = "quit";
const QUIT_TITLE: &str = "Quit Lectrice?";
const QUIT_MESSAGE: &str = "An export is running. It will continue the next time you open Lectrice.";
const QUIT_BUTTON: &str = "Quit";
const CANCEL_BUTTON: &str = "Cancel";
const EXIT_CODE: i32 = 0;

/// Only the app's own page loads in the window (spec §4.5); links elsewhere open through `open_link`. `origin` is
/// `scheme://host[:port]`, compared by hand because `tauri://` origins are opaque to the URL parser.
pub fn may_navigate(url: &Url, origin: &str) -> bool {
    let host = url.host_str().unwrap_or_default();
    let page_origin = match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    };
    let allowed = page_origin == origin;
    if !allowed {
        warn!(service = SERVICE, scheme = url.scheme(), "Navigation away from the app refused");
    }
    allowed
}

pub fn focus_main_window<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else { return };
    if let Err(error) = window.unminimize().and_then(|()| window.set_focus()) {
        warn!(service = SERVICE, error = %error, "Cannot focus the window");
    }
}

/// The window never closes by itself: the app quits once the core has let its engine go ([`quit`]).
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    api.prevent_close();
    let app = window.app_handle().clone();
    let host = app.state::<Arc<EngineHost>>().inner().clone();
    // No services only during an engine reload; the quit waits for it.
    let running = host.services().map_or(0, |services| active_exports(&services));
    info!(service = SERVICE, running_exports = running, "Window close requested");
    if running == 0 {
        quit(app, host);
        return;
    }
    app.dialog()
        .message(QUIT_MESSAGE)
        .title(QUIT_TITLE)
        .kind(MessageDialogKind::Warning)
        .parent(window)
        .buttons(MessageDialogButtons::OkCancelCustom(QUIT_BUTTON.into(), CANCEL_BUTTON.into()))
        .show(move |answer| {
            info!(service = SERVICE, quit = answer, "Quit during an export answered");
            if answer {
                quit(app, host);
            }
        });
}

/// Exits once the core is shut down: a process that exits while the engine speaks is aborted by the engine's
/// runtime. Off the main thread, so the window stays responsive meanwhile.
fn quit<R: Runtime>(app: AppHandle<R>, host: Arc<EngineHost>) {
    std::thread::spawn(move || {
        host.shut_down();
        app.exit(EXIT_CODE);
    });
}

fn active_exports(services: &Services) -> usize {
    match services.library.list_all_exports.run(&RequestContext::new(QUIT_REQUEST_ID), ()) {
        Ok(exports) => exports.iter().filter(|export| export.status.is_active()).count(),
        Err(error) => {
            warn!(service = SERVICE, error = %error, "Cannot list the exports; quitting without asking");
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(url: &str, origin: &str) -> bool {
        may_navigate(&Url::parse(url).unwrap(), origin)
    }

    #[test]
    fn only_the_app_page_may_load() {
        assert!(allowed("tauri://localhost/#/reader/abc", "tauri://localhost"));
        assert!(allowed("http://tauri.localhost/index.html", "http://tauri.localhost"));
        assert!(allowed("http://localhost:5173/", "http://localhost:5173"));

        assert!(!allowed("https://example.com/", "tauri://localhost"));
        assert!(!allowed("file:///home/someone/book.pdf", "tauri://localhost"));
        assert!(!allowed("http://localhost:5174/", "http://localhost:5173"));
        assert!(!allowed("tauri://localhost.example.com/", "tauri://localhost"));
    }
}
