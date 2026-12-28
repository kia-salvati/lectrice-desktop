//! The desktop-only Tauri commands: thin controllers that call the shell's services and answer the
//! registry's error shape `{ error: { name, code, message } }`, like the HTTP routes.

pub mod app_info;
pub mod backup;
pub mod books;
mod dialogs;
pub mod export;
pub mod model;
pub mod opened;
pub mod phone_helper;
pub mod window;

use lectrice_api::error::cause_chain;
use lectrice_domain::{AppError, ErrorName};
use serde::Serialize;
use tracing::{error, warn};

const SERVICE: &str = "command";

/// Every command a page may call; `build.rs` lists the same names for the capability file.
pub fn handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        app_info::app_info,
        app_info::open_link,
        app_info::licenses,
        backup::backup_save,
        backup::backup_open,
        backup::backup_restore,
        backup::backup_discard,
        backup::backup_waiting,
        backup::backup_forget_waiting,
        books::book_removal_facts,
        books::book_remove,
        books::book_restore,
        books::book_purge,
        export::export_list,
        export::export_save_as,
        export::export_reveal,
        export::export_availability,
        export::export_awake,
        model::model_status,
        model::model_download_start,
        model::model_download_pause,
        model::model_download_cancel,
        model::model_import,
        model::model_activate,
        model::model_delete,
        model::model_setup_dismiss,
        opened::take_opened_files,
        opened::take_dropped_files,
        opened::drop_opened_files,
        opened::import_opened_file,
        phone_helper::phone_helper_status,
        phone_helper::phone_helper_set_enabled,
        phone_helper::phone_helper_pair_start,
        phone_helper::phone_helper_pair_cancel,
        phone_helper::phone_helper_forget,
        phone_helper::phone_helper_rename,
        phone_helper::phone_helper_set_download_voices,
        phone_helper::phone_helper_set_port,
        phone_helper::phone_helper_dismiss_model_request,
        phone_helper::phone_helper_dismiss_version_mismatch,
        phone_helper::phone_helper_allow_this_network,
        window::window_theme,
        window::listening_state,
        window::note_open,
        window::window_close_answer,
    ]
}

/// What a failed command answers. The detail and cause go to the log only.
#[derive(Debug, Serialize)]
pub struct CommandError {
    error: ErrorBody,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorBody {
    name: &'static str,
    code: u32,
    message: &'static str,
}

impl From<ErrorName> for ErrorBody {
    fn from(name: ErrorName) -> Self {
        let spec = name.spec();
        Self { name: name.as_str(), code: spec.code, message: spec.description }
    }
}

impl From<AppError> for CommandError {
    fn from(failure: AppError) -> Self {
        let name = failure.primary();
        let spec = name.spec();
        let detail = failure.detail().unwrap_or_default();
        let cause = cause_chain(&failure);
        if spec.operational {
            warn!(service = SERVICE, error.name = name.as_str(), error.code = spec.code, detail, cause, "Command failed");
        } else {
            error!(service = SERVICE, error.name = name.as_str(), error.code = spec.code, detail, cause, "Command failed unexpectedly");
        }
        Self { error: name.into() }
    }
}

pub type CommandResult<T> = Result<T, CommandError>;

/// Runs blocking work (an engine load, a file dialog) off the async runtime.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, AppError> + Send + 'static) -> CommandResult<T> {
    match tauri::async_runtime::spawn_blocking(work).await {
        Ok(result) => result.map_err(CommandError::from),
        Err(join) => Err(AppError::new(ErrorName::Internal).with_detail("a command's worker stopped").with_source(join).into()),
    }
}
