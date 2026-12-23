//! What the file dialogs have in common: the window they belong to and the folder they open in.

use std::sync::Arc;

use lectrice_desktop_infra::dialog_folders::{DialogFolders, FileKind};
use tauri::{AppHandle, Manager, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

use crate::MAIN_WINDOW;

/// Looks at the disk, so not for the main thread.
pub fn file_dialog(app: &AppHandle, kind: FileKind, title: &str) -> FileDialogBuilder<Wry> {
    let mut dialog = app.dialog().file().set_title(title);
    if let Some(folder) = app.state::<Arc<DialogFolders>>().start(kind) {
        dialog = dialog.set_directory(folder);
    }
    match app.get_webview_window(MAIN_WINDOW) {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}
