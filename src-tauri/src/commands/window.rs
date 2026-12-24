//! What the page tells about itself: its theme, whether a book is playing, and whether a note is being written.

use std::sync::Arc;

use lectrice_desktop_infra::window_theme::ThemeChoice;
use tauri::{State, WebviewWindow};

use super::{CommandResult, blocking};
use crate::keep_awake::ListeningWatch;
use crate::window_close::WindowClose;
use crate::window_look::WindowLook;

/// The page's theme setting (`"system"`, `"light"`, `"dark"`): sent when the page starts and at each change.
#[tauri::command]
pub async fn window_theme(window: WebviewWindow, look: State<'_, Arc<WindowLook>>, theme: ThemeChoice) -> CommandResult<()> {
    let look = look.inner().clone();
    blocking(move || look.choose(&window, theme)).await
}

/// `playing`: a book is playing or about to; repeated every 20 s while it is. `stay_awake`: the person's setting.
#[tauri::command]
pub fn listening_state(listening: State<'_, Arc<ListeningWatch>>, playing: bool, stay_awake: bool) {
    listening.report(playing, stay_awake);
}

/// The card of a note is open: before the window closes, the page is asked.
#[tauri::command]
pub fn note_open(close: State<'_, WindowClose>, open: bool) {
    close.note_open(open);
}

/// The answer to `window-closing`: everything typed is saved, or the window should stay open.
#[tauri::command]
pub fn window_close_answer(close: State<'_, WindowClose>, may_close: bool) {
    close.answer(may_close);
}
