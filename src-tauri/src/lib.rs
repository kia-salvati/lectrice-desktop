//! The desktop shell: builds the core in the composition root, serves the web UI's API through the in-process bridge,
//! and handles the window and the app's lifecycle.

pub mod backups;
pub mod book_removal;
pub mod bridge;
mod closing;
mod commands;
pub mod composition;
pub mod engine_host;
pub mod export_files;
pub mod export_watch;
pub mod interrupted_exports;
mod keep_awake;
mod lifecycle;
pub mod open_files;
mod page_recovery;
pub mod phone_helper;
#[cfg(test)]
mod test_support;
pub mod voice_models;
pub mod window_close;
pub mod window_look;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::http::HeaderValue;
use lectrice_api::error::cause_chain;
use lectrice_desktop_infra::dialog_folders::{DialogFolders, UserFolders};
use lectrice_desktop_infra::library_owner::{self, Claim, LibraryOwner, Opened};
use lectrice_desktop_infra::platform::power::AwakeReason;
use lectrice_desktop_infra::window_theme::ThemeStore;
use lectrice_desktop_infra::{BaseDirs, DesktopFolders, LicenseBundle, logging};
use lectrice_domain::{AppError, AppResult, ErrorName};
use tauri::webview::PageLoadEvent;
use tauri::{App, Manager, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tauri_plugin_window_state::StateFlags;
use tracing::{error, info, warn};

use crate::backups::Backups;
use crate::book_removal::BookRemoval;
use crate::bridge::Bridge;
use crate::commands::export::ExportAwakeEvents;
use crate::commands::model::EventSink;
use crate::commands::phone_helper::PhoneHelperEvents;
use crate::composition::platform::{self, DesktopServices};
use crate::composition::{HelperModels, VoiceLoader};
use crate::engine_host::EngineHost;
use crate::export_files::ExportFiles;
use crate::keep_awake::{ListeningTimes, ListeningWatch};
use crate::lifecycle::MainWindowFocus;
use crate::open_files::OpenFiles;
use crate::window_close::WindowClose;
use crate::window_look::WindowLook;

const SERVICE: &str = "shell";
const MAIN_WINDOW: &str = "main";
const FAILED_START_EXIT_CODE: i32 = 1;
const FAILED_START_TITLE: &str = "Lectrice couldn't start";
const FAILED_START_CLOSING: &str = "Lectrice will close now.";
const ALREADY_OPEN_TITLE: &str = "Lectrice is already open";
const ALREADY_OPEN_MESSAGE: &str = "Its window can be on another desktop or in another session of this computer. Files you opened just now are there, too.";
const NO_ANSWER_TITLE: &str = "Lectrice doesn't answer";
const NO_ANSWER_MESSAGE: &str = "Lectrice is open already, but it is busy or still closing. Nothing was opened. Try again in a moment.";
/// Longer than quitting can take: an import that cleans up, a phone that doesn't answer and a backup that is being written.
const HANDOVER_PATIENCE: Duration = Duration::from_secs(90);

/// Why this start doesn't become the app.
enum NotStarted {
    Failed(AppError),
    /// Another one runs and has the files, but its window can't be reached from here.
    AlreadyOpen,
    NoAnswer,
}

impl From<AppError> for NotStarted {
    fn from(error: AppError) -> Self {
        Self::Failed(error)
    }
}

/// The app without its context: plugins, the bridge, the commands, setup and the window events.
pub fn builder() -> tauri::Builder<tauri::Wry> {
    tauri::Builder::default()
        .manage(Arc::new(OpenFiles::default()))
        .manage(WindowClose::default())
        // Not whether it is shown: `setup` does that, once the window has its colours.
        .plugin(tauri_plugin_window_state::Builder::default().with_state_flags(StateFlags::all() - StateFlags::VISIBLE).build())
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol(bridge::SCHEME, |context, request, responder| {
            let app = context.app_handle().clone();
            tauri::async_runtime::spawn(async move {
                let bridge = app.state::<Arc<Bridge>>();
                responder.respond(bridge.handle(request).await);
            });
        })
        .invoke_handler(commands::handler())
        .setup(|app| {
            if let Err(reason) = setup(app) {
                report_not_started(app, &reason);
            }
            Ok(())
        })
        .on_window_event(lifecycle::on_window_event)
}

pub fn run() {
    if let Err(error) = builder().run(tauri::generate_context!()) {
        error!(service = SERVICE, error = %error, "The app's event loop failed");
        eprintln!("Lectrice failed to start: {error}");
        std::process::exit(FAILED_START_EXIT_CODE);
    }
}

/// Windows release builds have no console, so a failed start is logged (when the log is open) and shown in a native
/// dialog; closing it quits. No window opens, so nothing reaches the half-built state.
fn report_not_started(app: &App, reason: &NotStarted) {
    let failure = match reason {
        NotStarted::Failed(failure) => failure,
        NotStarted::AlreadyOpen => return say_and_end(app, ALREADY_OPEN_TITLE, ALREADY_OPEN_MESSAGE.into(), MessageDialogKind::Info),
        NotStarted::NoAnswer => return say_and_end(app, NO_ANSWER_TITLE, NO_ANSWER_MESSAGE.into(), MessageDialogKind::Warning),
    };
    let name = failure.primary();
    let detail = failure.detail().unwrap_or_default();
    let cause = cause_chain(failure);
    error!(service = SERVICE, error.name = name.as_str(), error.code = name.spec().code, detail, cause, "Lectrice failed to start");
    eprintln!("Lectrice failed to start: {failure} ({cause})");
    say_and_end(app, FAILED_START_TITLE, format!("{} ({}) {FAILED_START_CLOSING}", name.spec().description, name.as_str()), MessageDialogKind::Error);
}

fn say_and_end(app: &App, title: &str, message: String, kind: MessageDialogKind) {
    let handle = app.handle().clone();
    app.dialog().message(message).title(title).kind(kind).buttons(MessageDialogButtons::Ok).show(move |_| handle.exit(FAILED_START_EXIT_CODE));
}

/// Makes this process the only one with the library, or hands `opened` to the one that has it, and ends.
fn become_the_app(app: &App, data_root: &Path, opened: &Opened) -> Result<Arc<LibraryOwner>, NotStarted> {
    let claim = library_owner::claim(data_root, opened, HANDOVER_PATIENCE)?;
    // For a later start this brings the window of the running app to the front and ends the process here. Its files don't go this
    // way: the running app may be too busy, or not have a window yet.
    let front = || app.handle().plugin(tauri_plugin_single_instance::init(|app, _arguments, _folder| lifecycle::focus_main_window(app)));
    match claim {
        Claim::NoAnswer => Err(NotStarted::NoAnswer),
        Claim::HandedOver => {
            let _ = front();
            Err(NotStarted::AlreadyOpen)
        }
        Claim::Owner(owner) => {
            if let Err(error) = front() {
                eprintln!("Later starts of Lectrice can't bring this window to the front: {error}");
            }
            Ok(Arc::new(owner))
        }
    }
}

/// The core is built before the window opens, so the bridge has a router for the page's first request.
fn setup(app: &mut App) -> Result<(), NotStarted> {
    let folders = DesktopFolders::layout(&base_dirs(app)?);
    folders.create_all()?;
    let opened = Opened { folder: lectrice_desktop_infra::platform::start_folder().into(), arguments: std::env::args_os().skip(1).collect() };
    let owner = become_the_app(app, &folders.data_root, &opened)?;
    app.manage(logging::init(&folders.logs)?);
    if !owner.is_locked() {
        warn!(service = SERVICE, "The library's drive can't lock files; two Lectrice could run on it");
    }
    app.manage(owner.clone());
    app.manage(Arc::new(DialogFolders::open(&folders.data_root, user_folders(app))));
    // Before anything slow, so that no later start has to wait for a voice model.
    lifecycle::take_from_later_starts(app.handle(), owner)?;
    lifecycle::open_files(app.handle(), opened);
    let version = app.package_info().version.to_string();
    info!(service = SERVICE, version, "Lectrice starting");

    let resource_dir = app.path().resource_dir().map_err(path_error)?;
    let pdfium = lectrice_desktop_infra::native::pdfium_library(&resource_dir);
    let memory = platform::memory_probe();
    let pdf = composition::open_pdf_reader(composition::PDF_READER, &pdfium, memory.clone())?;
    app.manage(LicenseBundle::new(&resource_dir));
    let model_folder = composition::open_model_folder(&folders)?;
    let dev_choice = composition::dev_engine_choice();
    let target = match dev_choice {
        Some(_) => None,
        None => voice_models::startup_target(&model_folder.manifest, &model_folder.store, &model_folder.prefs),
    };
    let choice = dev_choice.or_else(|| target.as_ref().map(|target| target.choice.clone()));
    let desktop = DesktopServices::start()?;
    let voices = Arc::new(VoiceLoader::open(memory, &desktop)?);
    let start = || composition::start(&folders, pdf, Arc::new(platform::ffmpeg_locator(&resource_dir)), voices, choice.as_ref());
    let core = if choice.is_some() { voice_models::marked_load(&model_folder.prefs, start) } else { start() }?;
    let origin = page_origin(app);
    let cors_origin = HeaderValue::from_str(&origin).map_err(|error| internal("the page origin is not a header value").with_source(error))?;
    let engine = EngineHost::start(core, target.map(|target| target.bundle_id), cors_origin)?;
    app.manage(engine.bridge());
    app.manage(Arc::new(ExportFiles::new(engine.clone())));
    app.manage(Arc::new(BookRemoval::new(engine.clone())));
    let backups = Arc::new(Backups::new(engine.clone(), &version));
    app.manage(backups.clone());
    let open_files = app.state::<Arc<OpenFiles>>().inner().clone();
    let sink = Arc::new(EventSink { app: app.handle().clone() });
    let (store, manifest) = (model_folder.store.clone(), model_folder.manifest.clone());
    let models = composition::voice_models(model_folder, engine.clone(), sink, &version)?;
    let phone_events = Arc::new(PhoneHelperEvents { app: app.handle().clone() });
    let helper_models = HelperModels { models: models.clone(), store, manifest };
    app.manage(composition::phone_helper(&folders, engine.clone(), helper_models, phone_events, &desktop, &version)?);
    app.manage(models);
    let handle = app.handle().clone();
    let window_focus = Arc::new(MainWindowFocus { app: handle.clone() });
    let awake_events = Arc::new(ExportAwakeEvents { app: handle.clone() });
    let notice_pressed = Arc::new(move |token| lifecycle::notice_pressed(&handle, token));
    app.manage(composition::export_watch(engine.clone(), window_focus, awake_events, notice_pressed, &desktop, &app.config().identifier)?);
    let listening = ListeningWatch::start(desktop.powered_hold(AwakeReason::Listening), ListeningTimes::default())?;
    app.manage(listening.clone());
    app.manage(engine);

    let window = app.config().app.windows.iter().find(|window| window.label == MAIN_WINDOW).ok_or_else(|| internal("no main window in the config"))?;
    let look = WindowLook::new(ThemeStore::open(&folders.data_root));
    WebviewWindowBuilder::from_config(app.handle(), window)
        .and_then(|builder| {
            let builder = builder.visible(false).on_navigation(move |url| lifecycle::may_navigate(url, &origin));
            let builder = builder.on_page_load(move |page, load| {
                if load.event() == PageLoadEvent::Started {
                    listening.page_started();
                    open_files.page_started();
                    backups.page_started();
                    page.app_handle().state::<WindowClose>().page_started();
                }
            });
            builder.build()
        })
        .and_then(|window| {
            page_recovery::watch(&window);
            lifecycle::take_dropped_files(&window);
            look.dress(&window);
            window.show()?;
            window.set_focus()
        })
        .map_err(|error| internal("cannot open the window").with_source(error))?;
    app.manage(Arc::new(look));
    Ok(())
}

fn base_dirs(app: &App) -> AppResult<BaseDirs> {
    let path = app.path();
    Ok(BaseDirs {
        local_data: path.app_local_data_dir().map_err(path_error)?,
        cache: path.app_cache_dir().map_err(path_error)?,
        logs: path.app_log_dir().map_err(path_error)?,
    })
}

/// One the system doesn't name is left out; the dialogs go on to the next.
fn user_folders(app: &App) -> UserFolders {
    let path = app.path();
    UserFolders { home: path.home_dir().ok(), documents: path.document_dir().ok(), music: path.audio_dir().ok(), downloads: path.download_dir().ok() }
}

/// The page's own origin: the router's CORS layer allows it and the window loads nothing else. The dev server's in
/// `cargo tauri dev`.
fn page_origin(app: &App) -> String {
    let dev_origin = app.config().build.dev_url.as_ref().filter(|_| tauri::is_dev()).map(|url| url.origin().ascii_serialization());
    dev_origin.unwrap_or_else(|| platform::APP_ORIGIN.to_string())
}

fn path_error(error: tauri::Error) -> AppError {
    internal("the OS has no folder for the app").with_source(error)
}

fn internal(detail: &'static str) -> AppError {
    AppError::new(ErrorName::Internal).with_detail(detail)
}
