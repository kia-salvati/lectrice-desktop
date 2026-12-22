//! Export commands the web routes can't do on the desktop: every book's exports, "Save as…" (native dialog, then the
//! file is moved), "Show in folder", the ffmpeg check behind "Check again", and whether the computer is kept awake
//! (also the `export-awake` event). The finished file never goes through the bridge, which caps a response at 64 MB.

use std::sync::Arc;

use lectrice_desktop_infra::FfmpegProblem;
use lectrice_domain::{AppError, AudioExport, ErrorName};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tracing::warn;

use super::{CommandResult, blocking};
use crate::MAIN_WINDOW;
use crate::engine_host::EngineHost;
use crate::export_files::ExportFiles;
use crate::export_watch::{AwakeSink, ExportWatch};
use crate::keep_awake::AwakeStatus;

const SAVE_TITLE: &str = "Save the audiobook";
const AUDIOBOOK_FILTER_NAME: &str = "Audiobook (*.m4b)";
const AUDIOBOOK_EXTENSIONS: [&str; 1] = ["m4b"];

pub const EXPORT_AWAKE_EVENT: &str = "export-awake";

type Files<'a> = State<'a, Arc<ExportFiles>>;

#[tauri::command]
pub async fn export_list(files: Files<'_>) -> CommandResult<Vec<AudioExport>> {
    let worker = files.inner().clone();
    blocking(move || worker.list()).await
}

#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum SaveAsDto {
    Saved { path: String },
    Cancelled,
}

/// The dialog opens in the user's Music folder with `{Title} - {Voice}.m4b`; the move can take seconds across disks.
#[tauri::command]
pub async fn export_save_as(app: AppHandle, files: Files<'_>, export_id: String) -> CommandResult<SaveAsDto> {
    let worker = files.inner().clone();
    let id = export_id.clone();
    let suggested = blocking(move || worker.suggested_name(&id)).await?;
    let mut dialog = app.dialog().file().set_title(SAVE_TITLE).set_file_name(suggested).add_filter(AUDIOBOOK_FILTER_NAME, &AUDIOBOOK_EXTENSIONS);
    if let Ok(music) = app.path().audio_dir() {
        dialog = dialog.set_directory(music);
    }
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        dialog = dialog.set_parent(&window);
    }
    let picked = blocking(move || {
        dialog
            .blocking_save_file()
            .map(|path| {
                path.into_path().map_err(|error| AppError::new(ErrorName::RequestInvalid).with_detail("the chosen place isn't a local file").with_source(error))
            })
            .transpose()
    })
    .await?;
    let Some(target) = picked else { return Ok(SaveAsDto::Cancelled) };
    let worker = files.inner().clone();
    let path = blocking(move || worker.save_to(&export_id, &target)).await?;
    Ok(SaveAsDto::Saved { path })
}

/// Opens the file manager with the file selected; `ExportNotFound` when the file was moved or deleted.
#[tauri::command]
pub async fn export_reveal(files: Files<'_>, export_id: String) -> CommandResult<()> {
    let worker = files.inner().clone();
    blocking(move || {
        let path = worker.file_path(&export_id)?;
        tauri_plugin_opener::reveal_item_in_dir(path)
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot open the file manager").with_source(error))
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportAvailabilityDto {
    available: bool,
    problem: Option<ExportProblemDto>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportProblemDto {
    NotFound,
    NotRunnable,
    MissingComponents,
}

/// Looks for ffmpeg again while it is missing ("Check again"), so installing it needs no restart.
#[tauri::command]
pub async fn export_availability(engine: State<'_, Arc<EngineHost>>) -> CommandResult<ExportAvailabilityDto> {
    let host = engine.inner().clone();
    let problem = blocking(move || Ok(host.storage().recheck_exporter())).await?;
    let problem = problem.map(|unavailable| match unavailable.problem {
        FfmpegProblem::NotFound => ExportProblemDto::NotFound,
        FfmpegProblem::NotRunnable { .. } => ExportProblemDto::NotRunnable,
        FfmpegProblem::MissingComponents { .. } => ExportProblemDto::MissingComponents,
    });
    Ok(ExportAvailabilityDto { available: problem.is_none(), problem })
}

pub struct ExportAwakeEvents {
    pub app: AppHandle,
}

impl AwakeSink for ExportAwakeEvents {
    fn publish(&self, status: AwakeStatus) {
        if let Err(error) = self.app.emit(EXPORT_AWAKE_EVENT, status) {
            warn!(service = "export_awake_events", error = %error, "Cannot tell the window whether the computer stays awake");
        }
    }
}

#[tauri::command]
pub fn export_awake(watch: State<'_, Arc<ExportWatch>>) -> AwakeStatus {
    watch.status()
}
