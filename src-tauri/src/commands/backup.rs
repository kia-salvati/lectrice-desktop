//! Backup and restore (main repo `docs/progress/quality-of-life-page.md`, "the contract with the desktop shell"). The
//! dialogs open here; the page sees no path and nothing of the file but the core's summary and report.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Local;
use lectrice_app::backup::RestoreReport;
use lectrice_domain::{AppError, BackupSettings, ErrorName};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};

use super::{CommandResult, blocking};
use crate::MAIN_WINDOW;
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
pub async fn backup_save(app: AppHandle, backups: Files<'_>, settings: BackupSettings) -> CommandResult<Option<SavedBackup>> {
    let dialog = dialog(&app, SAVE_TITLE).set_file_name(Local::now().format(FILE_NAME_FORMAT).to_string());
    let backups = backups.inner().clone();
    blocking(move || {
        let Some(target) = local_path(dialog.blocking_save_file(), ErrorName::StorageFailed)? else { return Ok(None) };
        backups.save(settings, &with_extension(&target, EXTENSION)).map(Some)
    })
    .await
}

#[tauri::command]
pub async fn backup_open(app: AppHandle, backups: Files<'_>) -> CommandResult<Option<OpenedBackup>> {
    let dialog = dialog(&app, OPEN_TITLE).add_filter(ALL_FILES_NAME, &ALL_FILES);
    let backups = backups.inner().clone();
    blocking(move || {
        let Some(path) = local_path(dialog.blocking_pick_file(), ErrorName::FileUnreadable)? else { return Ok(None) };
        backups.open(&path).map(Some)
    })
    .await
}

#[tauri::command]
pub async fn backup_restore(backups: Files<'_>, token: String, with_settings: bool, open_book: Option<String>) -> CommandResult<RestoreReport> {
    let backups = backups.inner().clone();
    blocking(move || backups.restore(&token, with_settings, open_book.as_deref())).await
}

#[tauri::command]
pub fn backup_discard(backups: Files<'_>, token: String) {
    backups.discard(&token);
}

fn dialog(app: &AppHandle, title: &str) -> FileDialogBuilder<tauri::Wry> {
    let mut dialog = app.dialog().file().set_title(title).add_filter(FILTER_NAME, &[EXTENSION]);
    if let Ok(documents) = app.path().document_dir() {
        dialog = dialog.set_directory(documents);
    }
    match app.get_webview_window(MAIN_WINDOW) {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

/// `None` when the dialog was closed.
fn local_path(picked: Option<FilePath>, otherwise: ErrorName) -> Result<Option<PathBuf>, AppError> {
    picked.map(|path| path.into_path().map_err(|_| AppError::new(otherwise).with_detail("the picked place isn't on this computer"))).transpose()
}
