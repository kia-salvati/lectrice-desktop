//! The window's own look.

use std::sync::Arc;

use lectrice_desktop_infra::window_theme::ThemeChoice;
use tauri::{State, WebviewWindow};

use super::{CommandResult, blocking};
use crate::window_look::WindowLook;

/// The page's theme setting (`"system"`, `"light"`, `"dark"`): sent when the page starts and at each change.
#[tauri::command]
pub async fn window_theme(window: WebviewWindow, look: State<'_, Arc<WindowLook>>, theme: ThemeChoice) -> CommandResult<()> {
    let look = look.inner().clone();
    blocking(move || look.choose(&window, theme)).await
}
