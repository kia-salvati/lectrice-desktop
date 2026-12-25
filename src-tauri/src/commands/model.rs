//! The voice-model commands and the `model-status` event (contract: `docs/2026-10-24-desktop-model-contract.md`).

use std::sync::Arc;

use lectrice_desktop_infra::dialog_folders::{DialogFolders, FileKind};
use lectrice_desktop_infra::models::{InstallSource, InstallState, InstallStep, ModelVariant, WaitReason};
use lectrice_desktop_infra::voice::VoiceTrouble;
use lectrice_domain::{AppError, ErrorName};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tracing::warn;

use super::dialogs::file_dialog;
use super::{CommandResult, ErrorBody, blocking};
use crate::composition::{EngineFailure, MemoryShortage};
use crate::engine_host::{EngineStatus, FailedSwitch};
use crate::voice_models::{BundleOverview, DeleteOutcome, ExportUse, ModelOverview, StatusSink, VoiceModels};

pub const MODEL_STATUS_EVENT: &str = "model-status";
const IMPORT_TITLE: &str = "Import a voice model";
const ARCHIVE_FILTER_NAME: &str = "Voice model (*.tar.bz2)";
const ARCHIVE_EXTENSIONS: [&str; 1] = ["bz2"];

type Models<'a> = State<'a, Arc<VoiceModels>>;

#[tauri::command]
pub async fn model_status(models: Models<'_>) -> CommandResult<ModelStatusDto> {
    let models = models.inner().clone();
    blocking(move || Ok(models.overview().into())).await
}

#[tauri::command]
pub async fn model_download_start(models: Models<'_>, bundle_id: String) -> CommandResult<ModelStatusDto> {
    let models = models.inner().clone();
    blocking(move || {
        models.download(&bundle_id)?;
        Ok(models.overview().into())
    })
    .await
}

#[tauri::command]
pub async fn model_download_pause(models: Models<'_>) -> CommandResult<ModelStatusDto> {
    let models = models.inner().clone();
    blocking(move || {
        models.pause();
        Ok(models.overview().into())
    })
    .await
}

#[tauri::command]
pub async fn model_download_cancel(models: Models<'_>) -> CommandResult<ModelStatusDto> {
    let models = models.inner().clone();
    blocking(move || {
        models.cancel()?;
        Ok(models.overview().into())
    })
    .await
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportKind {
    Archive,
    Folder,
}

/// Opens the system's file (or folder) dialog here, never in the page. `null` when the user cancels it.
#[tauri::command]
pub async fn model_import(
    app: AppHandle,
    models: Models<'_>,
    folders: State<'_, Arc<DialogFolders>>,
    kind: ImportKind,
) -> CommandResult<Option<ModelStatusDto>> {
    let picked = blocking(move || {
        let dialog = file_dialog(&app, FileKind::VoiceModel, IMPORT_TITLE);
        let picked = match kind {
            ImportKind::Archive => dialog.add_filter(ARCHIVE_FILTER_NAME, &ARCHIVE_EXTENSIONS).blocking_pick_file(),
            ImportKind::Folder => dialog.blocking_pick_folder(),
        };
        picked
            .map(|path| {
                path.into_path().map_err(|error| AppError::new(ErrorName::FileUnreadable).with_detail("the picked path isn't a local file").with_source(error))
            })
            .transpose()
    })
    .await?;
    let Some(path) = picked else { return Ok(None) };
    let (models, folders) = (models.inner().clone(), folders.inner().clone());
    blocking(move || {
        folders.remember(FileKind::VoiceModel, &path);
        models.import(path)?;
        Ok(Some(models.overview().into()))
    })
    .await
}

/// Waits for the engine load (seconds).
#[tauri::command]
pub async fn model_activate(models: Models<'_>, bundle_id: String) -> CommandResult<ModelStatusDto> {
    let models = models.inner().clone();
    blocking(move || {
        models.activate(&bundle_id)?;
        Ok(models.overview().into())
    })
    .await
}

/// Waits for an engine switch under way, then removes a few hundred MB of files.
#[tauri::command]
pub async fn model_delete(models: Models<'_>, bundle_id: String) -> CommandResult<ModelDeleteDto> {
    let models = models.inner().clone();
    let (outcome, status) = blocking(move || Ok((models.delete(&bundle_id)?, models.overview().into()))).await?;
    Ok(match outcome {
        DeleteOutcome::Deleted => ModelDeleteDto { deleted: true, blocking_exports: Vec::new(), status },
        DeleteOutcome::InUse(exports) => ModelDeleteDto { deleted: false, blocking_exports: exports.into_iter().map(ExportUseDto::from).collect(), status },
    })
}

#[tauri::command]
pub async fn model_setup_dismiss(models: Models<'_>) -> CommandResult<ModelStatusDto> {
    let models = models.inner().clone();
    blocking(move || {
        models.dismiss_setup()?;
        Ok(models.overview().into())
    })
    .await
}

/// Sends every change to the window as the `model-status` event.
pub struct EventSink {
    pub app: AppHandle,
}

impl StatusSink for EventSink {
    fn publish(&self, overview: &ModelOverview) {
        if let Err(error) = self.app.emit(MODEL_STATUS_EVENT, ModelStatusDto::from(overview.clone())) {
            warn!(service = "model_events", error = %error, "Cannot send the model status to the window");
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatusDto {
    bundles: Vec<BundleDto>,
    active_bundle_id: Option<String>,
    engine: EngineDto,
    failed_switch: Option<FailedSwitchDto>,
    download: DownloadDto,
    free_bytes: Option<u64>,
    setup_dismissed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleDto {
    id: String,
    variant: ModelVariant,
    name: String,
    model_name: String,
    build_name: String,
    archive_name: String,
    download_bytes: u64,
    installed_bytes: u64,
    installed: bool,
    active: bool,
    partial_bytes: u64,
    needed_bytes: u64,
    used_by_exports: Vec<ExportUseDto>,
    voice_count: usize,
    /// The folder an unpacked bundle has ("Import a folder").
    folder_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportUseDto {
    export_id: String,
    title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EngineDto {
    Missing,
    Loading { bundle_id: Option<String> },
    Ready { bundle_id: Option<String> },
    Failed { bundle_id: Option<String>, error: ErrorBody, reason: TroubleDto, memory: Option<MemoryDto> },
}

/// Why there is no voice, as far as it is known.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TroubleDto {
    Memory,
    VoiceFiles,
    Program,
    Unknown,
}

impl From<VoiceTrouble> for TroubleDto {
    fn from(trouble: VoiceTrouble) -> Self {
        match trouble {
            VoiceTrouble::Memory => Self::Memory,
            VoiceTrouble::VoiceFiles => Self::VoiceFiles,
            VoiceTrouble::Program => Self::Program,
            VoiceTrouble::Unknown => Self::Unknown,
        }
    }
}

/// Too little memory was the reason.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDto {
    needed_bytes: u64,
    available_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedSwitchDto {
    bundle_id: String,
    memory: Option<MemoryDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DownloadDto {
    Idle,
    Starting { bundle_id: String, bytes_done: u64, bytes_total: u64 },
    Downloading { bundle_id: String, bytes_done: u64, bytes_total: u64, bytes_per_second: Option<u64>, seconds_left: Option<u64>, retrying: bool },
    Paused { bundle_id: String, bytes_done: u64, bytes_total: u64 },
    WaitingForNetwork { bundle_id: String, bytes_done: u64, bytes_total: u64, retry_in_seconds: u64, reason: WaitReason },
    Checking { bundle_id: Option<String>, source: InstallSource },
    Unpacking { bundle_id: String, source: InstallSource },
    Failed { bundle_id: Option<String>, source: InstallSource, step: InstallStep, error: ErrorBody },
    NoSpace { bundle_id: String, source: InstallSource, needed_bytes: u64, free_bytes: u64 },
    AlreadyInstalled { bundle_id: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDeleteDto {
    deleted: bool,
    blocking_exports: Vec<ExportUseDto>,
    status: ModelStatusDto,
}

impl From<ModelOverview> for ModelStatusDto {
    fn from(overview: ModelOverview) -> Self {
        Self {
            bundles: overview.bundles.into_iter().map(BundleDto::from).collect(),
            active_bundle_id: overview.active_bundle,
            engine: overview.engine.into(),
            failed_switch: overview.failed_switch.map(FailedSwitchDto::from),
            download: overview.download.into(),
            free_bytes: overview.free_bytes,
            setup_dismissed: overview.setup_dismissed,
        }
    }
}

impl From<BundleOverview> for BundleDto {
    fn from(overview: BundleOverview) -> Self {
        let BundleOverview { bundle, installed, active, partial_bytes, needed_bytes, exports, voice_count } = overview;
        Self {
            id: bundle.id,
            variant: bundle.variant,
            name: bundle.name,
            model_name: bundle.model_name,
            build_name: bundle.build_name,
            archive_name: bundle.archive_name,
            download_bytes: bundle.archive_bytes,
            installed_bytes: bundle.installed_bytes,
            installed,
            active,
            partial_bytes,
            needed_bytes,
            used_by_exports: exports.into_iter().map(ExportUseDto::from).collect(),
            voice_count,
            folder_name: bundle.archive_root,
        }
    }
}

impl From<ExportUse> for ExportUseDto {
    fn from(used: ExportUse) -> Self {
        Self { export_id: used.export_id, title: used.title }
    }
}

impl From<EngineStatus> for EngineDto {
    fn from(status: EngineStatus) -> Self {
        match status {
            EngineStatus::Missing => Self::Missing,
            EngineStatus::Loading { bundle_id } => Self::Loading { bundle_id },
            EngineStatus::Ready { bundle_id } => Self::Ready { bundle_id },
            EngineStatus::Failed { bundle_id, trouble, shortage } => {
                Self::Failed { bundle_id, error: EngineFailure::ERROR.into(), reason: trouble.into(), memory: shortage.map(MemoryDto::from) }
            }
        }
    }
}

impl From<MemoryShortage> for MemoryDto {
    fn from(shortage: MemoryShortage) -> Self {
        let MemoryShortage { needed_bytes, available_bytes } = shortage;
        Self { needed_bytes, available_bytes }
    }
}

impl From<FailedSwitch> for FailedSwitchDto {
    fn from(failed: FailedSwitch) -> Self {
        Self { bundle_id: failed.bundle_id, memory: failed.shortage.map(MemoryDto::from) }
    }
}

impl From<InstallState> for DownloadDto {
    fn from(state: InstallState) -> Self {
        match state {
            InstallState::Idle => Self::Idle,
            InstallState::Starting { bundle_id, bytes_done, bytes_total } => Self::Starting { bundle_id, bytes_done, bytes_total },
            InstallState::Downloading { bundle_id, bytes_done, bytes_total, bytes_per_second, seconds_left, retrying } => {
                Self::Downloading { bundle_id, bytes_done, bytes_total, bytes_per_second, seconds_left, retrying }
            }
            InstallState::Paused { bundle_id, bytes_done, bytes_total } => Self::Paused { bundle_id, bytes_done, bytes_total },
            InstallState::WaitingForNetwork { bundle_id, bytes_done, bytes_total, retry_in_seconds, reason } => {
                Self::WaitingForNetwork { bundle_id, bytes_done, bytes_total, retry_in_seconds, reason }
            }
            InstallState::Checking { bundle_id, source } => Self::Checking { bundle_id, source },
            InstallState::Unpacking { bundle_id, source } => Self::Unpacking { bundle_id, source },
            InstallState::Failed { bundle_id, source, step, error } => Self::Failed { bundle_id, source, step, error: error.into() },
            InstallState::NoSpace { bundle_id, source, needed_bytes, free_bytes } => Self::NoSpace { bundle_id, source, needed_bytes, free_bytes },
            InstallState::AlreadyInstalled { bundle_id } => Self::AlreadyInstalled { bundle_id },
        }
    }
}

#[cfg(test)]
mod tests;
