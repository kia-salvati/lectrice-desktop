//! Backup and restore (main repo `docs/progress/quality-of-life-page.md`, "the contract with the desktop shell"). The
//! dialogs open here; the page sees no path and nothing of the file but the core's summary and report.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Local;
use lectrice_app::backup::RestoreReport;
use lectrice_desktop_infra::dialog_folders::{DialogFolders, FileKind};
use lectrice_domain::{AppError, BackupSettings, ErrorName};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::FilePath;

use super::dialogs::file_dialog;
use super::{CommandResult, blocking};
use crate::backups::{Backups, OpenedBackup, SavedBackup};
use crate::export_files::with_extension;

const SAVE_TITLE: &str = "Save a backup";
const OPEN_TITLE: &str = "Open a backup";
const FILTER_NAME: &str = "Lectrice backup (*.json)";
const EXTENSION: &str = "json";
const ALL_FILES_NAME: &str = "All files";
const ALL_FILES: [&str; 1] = ["*"];
const FILE_NAME_FORMAT: &str = "Lectrice backup %Y-%m-%d.json";

type Files<'a> = State<'a, Arc<Backups>>;

#[tauri::command]
pub async fn backup_save(
    app: AppHandle,
    backups: Files<'_>,
    folders: State<'_, Arc<DialogFolders>>,
    settings: BackupSettings,
) -> CommandResult<Option<SavedBackup>> {
    let (backups, folders) = (backups.inner().clone(), folders.inner().clone());
    blocking(move || {
        let dialog = file_dialog(&app, FileKind::Backup, SAVE_TITLE).add_filter(FILTER_NAME, &[EXTENSION]);
        let picked = dialog.set_file_name(Local::now().format(FILE_NAME_FORMAT).to_string()).blocking_save_file();
        let Some(target) = local_path(picked, ErrorName::StorageFailed)? else { return Ok(None) };
        let saved = backups.save(settings, &with_extension(&target, EXTENSION))?;
        folders.remember(FileKind::Backup, &target);
        Ok(Some(saved))
    })
    .await
}

#[tauri::command]
pub async fn backup_open(app: AppHandle, backups: Files<'_>, folders: State<'_, Arc<DialogFolders>>) -> CommandResult<Option<OpenedBackup>> {
    let (backups, folders) = (backups.inner().clone(), folders.inner().clone());
    blocking(move || {
        let dialog = file_dialog(&app, FileKind::Backup, OPEN_TITLE).add_filter(FILTER_NAME, &[EXTENSION]).add_filter(ALL_FILES_NAME, &ALL_FILES);
        let Some(path) = local_path(dialog.blocking_pick_file(), ErrorName::FileUnreadable)? else { return Ok(None) };
        let opened = backups.open(&path)?;
        folders.remember(FileKind::Backup, &path);
        Ok(Some(opened))
    })
    .await
}

#[tauri::command]
pub async fn backup_restore(backups: Files<'_>, token: String, with_settings: bool, open_book: Option<String>) -> CommandResult<RestoreReport> {
    let backups = backups.inner().clone();
    blocking(move || backups.restore(&token, with_settings, open_book.as_deref())).await
}

/// How many books of restored backups wait for their PDF.
#[tauri::command]
pub async fn backup_waiting(backups: Files<'_>) -> CommandResult<usize> {
    let backups = backups.inner().clone();
    blocking(move || backups.waiting()).await
}

/// Forgets them, and says how many they were. The page has asked before.
#[tauri::command]
pub async fn backup_forget_waiting(backups: Files<'_>) -> CommandResult<usize> {
    let backups = backups.inner().clone();
    blocking(move || backups.forget_waiting()).await
}

#[tauri::command]
pub fn backup_discard(backups: Files<'_>, token: String) {
    backups.discard(&token);
}

/// `None` when the dialog was closed.
fn local_path(picked: Option<FilePath>, otherwise: ErrorName) -> Result<Option<PathBuf>, AppError> {
    picked.map(|path| path.into_path().map_err(|_| AppError::new(otherwise).with_detail("the picked place isn't on this computer"))).transpose()
}
