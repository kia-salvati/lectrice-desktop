//! Window and quit handling: a second launch focuses the window; closing during an export or
//! while a phone uses this computer asks first (the export continues on the next start, the phone on its own); only
//! the app's page loads in the window. Quitting says goodbye to the phones before the engine goes.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use lectrice_app::services::Services;
use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::library_owner::{LibraryOwner, Opened};
use lectrice_desktop_infra::platform::notice::ActivationToken;
use lectrice_domain::{AppError, AppResult, ErrorName};
use tauri::{AppHandle, Emitter, Manager, Runtime, Url, WebviewWindow, Window, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tracing::{info, warn};

use crate::MAIN_WINDOW;
use crate::backups::Backups;
use crate::book_removal::BookRemoval;
use crate::commands::opened::OPENED_FILES_EVENT;
use crate::composition::platform;
use crate::engine_host::EngineHost;
use crate::export_watch::{ExportWatch, WindowFocus};
use crate::keep_awake::ListeningWatch;
use crate::open_files::OpenFiles;
use crate::phone_helper::PhoneHelper;
use crate::window_close::{ANSWER_LIMIT, WindowClose};
use crate::window_look::WindowLook;

const SERVICE: &str = "lifecycle";
const QUIT_REQUEST_ID: &str = "quit";
const WINDOW_CLOSING_EVENT: &str = "window-closing";
const QUIT_TITLE: &str = "Quit Lectrice?";
const EXPORT_MESSAGE: &str = "An export is running. It will continue the next time you open Lectrice.";
const PHONE_MESSAGE: &str = "Your phone is using this computer for speech. It will carry on by itself.";
const PARAGRAPH: &str = "\n\n";
const QUIT_BUTTON: &str = "Quit";
const CANCEL_BUTTON: &str = "Cancel";
const EXIT_CODE: i32 = 0;
/// Everything is saved by then.
const FAREWELL_LIMIT: Duration = Duration::from_secs(3);
const HANDOVER_THREAD_NAME: &str = "later-starts";
/// A later start waits this long at most. Looking is one folder listing.
const HANDOVER_POLL: Duration = Duration::from_millis(300);

/// Only the app's own page loads in the window; links elsewhere open through `open_link`. `origin` is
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

/// Files given to a start of the app, the first or a later one. Looking at them can take a while (a drive that sleeps, a
/// share), so it happens on a thread of its own; the page is told once they are there.
pub fn open_files<R: Runtime>(app: &AppHandle<R>, opened: Opened) {
    if opened.arguments.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if app.state::<Arc<OpenFiles>>().accept(opened.arguments, Path::new(&opened.folder))
            && let Err(error) = app.emit(OPENED_FILES_EVENT, ())
        {
            warn!(service = SERVICE, error = %error, "Cannot tell the window about opened files");
        }
    });
}

/// They are kept until the page asks for them. Without it a drop adds nothing where the web view keeps the files from the page.
pub fn take_dropped_files<R: Runtime>(window: &WebviewWindow<R>) {
    let files = window.state::<Arc<OpenFiles>>().inner().clone();
    if let Err(error) = platform::on_files_dropped(window, move |paths| files.dropped(paths)) {
        warn!(service = SERVICE, error = %error, "Cannot take files dropped on the window");
    }
}

/// On a thread of its own, so it also works while the main one loads a voice model. Ends when the app quits.
pub fn take_from_later_starts<R: Runtime>(app: &AppHandle<R>, owner: Arc<LibraryOwner>) -> AppResult<()> {
    let app = app.clone();
    let take = move || {
        while let Some(taken) = owner.take() {
            taken.into_iter().for_each(|opened| open_files(&app, opened));
            std::thread::sleep(HANDOVER_POLL);
        }
    };
    let started = std::thread::Builder::new().name(HANDOVER_THREAD_NAME.into()).spawn(take);
    started.map(drop).map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot start the thread for later starts").with_source(error))
}

/// A pressed notification brings the window to the front.
pub fn notice_pressed<R: Runtime>(app: &AppHandle<R>, token: Option<ActivationToken>) {
    let handle = app.clone();
    let raise = move || {
        if let (Some(window), Some(token)) = (handle.get_webview_window(MAIN_WINDOW), &token) {
            platform::allow_activation(&window, token);
        }
        focus_main_window(&handle);
    };
    if let Err(error) = app.run_on_main_thread(raise) {
        warn!(service = SERVICE, error = %error, "Cannot bring the window to the front");
    }
}

pub struct MainWindowFocus<R: Runtime> {
    pub app: AppHandle<R>,
}

impl<R: Runtime> WindowFocus for MainWindowFocus<R> {
    fn is_in_front(&self) -> bool {
        self.app.get_webview_window(MAIN_WINDOW).is_some_and(|window| window.is_focused().unwrap_or(false))
    }
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            close_requested(window);
        }
        WindowEvent::ThemeChanged(theme) => {
            let app = window.app_handle();
            if let (Some(look), Some(window)) = (app.try_state::<Arc<WindowLook>>(), app.get_webview_window(window.label())) {
                look.theme_changed(&window, *theme);
            }
        }
        _ => {}
    }
}

/// The window never closes by itself: the page may have a note to save, then the app quits once the core has let its engine go ([`quit`]).
/// Off the main thread, which the page needs for its answer.
fn close_requested<R: Runtime>(window: &Window<R>) {
    let window = window.clone();
    std::thread::spawn(move || {
        let ask = || {
            if let Err(error) = window.emit(WINDOW_CLOSING_EVENT, ()) {
                warn!(service = SERVICE, error = %error, "Cannot ask the page about closing");
            }
        };
        if window.state::<WindowClose>().may_close(ask, ANSWER_LIMIT) {
            close_unless_busy(&window);
        } else {
            info!(service = SERVICE, "The window stays open: the page has something that isn't saved");
        }
    });
}

fn close_unless_busy<R: Runtime>(window: &Window<R>) {
    let app = window.app_handle().clone();
    let host = app.state::<Arc<EngineHost>>().inner().clone();
    let removal = app.state::<Arc<BookRemoval>>().inner().clone();
    let helper = app.try_state::<Arc<PhoneHelper>>().map(|helper| helper.inner().clone());
    // No services only during an engine reload; the quit waits for it.
    let running = host.services().map_or(0, |services| active_exports(&services));
    let phone_connected = helper.as_ref().is_some_and(|helper| helper.has_active_session());
    info!(service = SERVICE, running_exports = running, phone_connected, "Window close requested");
    let lines: Vec<&str> =
        [(running > 0, EXPORT_MESSAGE), (phone_connected, PHONE_MESSAGE)].into_iter().filter(|(show, _)| *show).map(|(_, line)| line).collect();
    if lines.is_empty() {
        quit(app, host, removal, helper);
        return;
    }
    app.dialog()
        .message(lines.join(PARAGRAPH))
        .title(QUIT_TITLE)
        .kind(MessageDialogKind::Warning)
        .parent(window)
        .buttons(MessageDialogButtons::OkCancelCustom(QUIT_BUTTON.into(), CANCEL_BUTTON.into()))
        .show(move |answer| {
            info!(service = SERVICE, quit = answer, "Quit while busy answered");
            if answer {
                quit(app, host, removal, helper);
            }
        });
}

/// Exits once the phones were told and the core is shut down: a process that exits while the engine speaks is aborted by the
/// engine's runtime. Files opened from now on wait for the next start, which waits for this process to end. A book removed
/// seconds ago is deleted first; if that fails, the next start does it. Off the main thread, so the window stays responsive
/// meanwhile.
fn quit<R: Runtime>(app: AppHandle<R>, host: Arc<EngineHost>, removal: Arc<BookRemoval>, helper: Option<Arc<PhoneHelper>>) {
    std::thread::spawn(move || {
        if let Some(owner) = app.try_state::<Arc<LibraryOwner>>() {
            owner.stop();
        }
        if let Some(watch) = app.try_state::<Arc<ExportWatch>>() {
            watch.stop();
        }
        if let Some(listening) = app.try_state::<Arc<ListeningWatch>>() {
            listening.stop();
        }
        if let Some(backups) = app.try_state::<Arc<Backups>>() {
            backups.stop();
        }
        if let Some(helper) = helper {
            helper.quit();
        }
        if let Err(error) = removal.purge() {
            warn!(service = SERVICE, error = %error, "Cannot delete the removed book while quitting");
        }
        host.shut_down();
        if let Some(backups) = app.try_state::<Arc<Backups>>() {
            backups.finish_writing();
        }
        app.exit(EXIT_CODE);
        // On the way out the main thread still talks to the desktop (the single-instance plugin does), and that may hang.
        std::thread::sleep(FAREWELL_LIMIT);
        warn!(service = SERVICE, "The desktop doesn't answer; ending without it");
        std::process::exit(EXIT_CODE);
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
