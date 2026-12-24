//! The window's own colours: what shows until the page's first paint, the title bar, and what the system draws for the page.
//! The window opens at once in the page's background colour instead of waiting for the page, so it also appears when the page
//! is slow or broken.

use lectrice_desktop_infra::window_theme::{ThemeChoice, ThemeStore};
use lectrice_domain::AppResult;
use tauri::window::Color;
use tauri::{Runtime, Theme, WebviewWindow};
use tracing::{info, warn};

use crate::composition::platform;

const SERVICE: &str = "window_look";
/// `--bg` in the main repo's `frontend/src/styles/tokens.css`.
const LIGHT_BACKGROUND: Color = Color(0xff, 0xff, 0xff, 0xff);
const DARK_BACKGROUND: Color = Color(0x12, 0x14, 0x17, 0xff);

pub struct WindowLook {
    store: ThemeStore,
}

impl WindowLook {
    pub fn new(store: ThemeStore) -> Self {
        Self { store }
    }

    /// Before the new window is shown.
    pub fn dress<R: Runtime>(&self, window: &WebviewWindow<R>) {
        let dressed = match chosen(self.store.get()) {
            Some(theme) => window.set_theme(Some(theme)).map(|()| theme),
            None => window.theme(),
        }
        .and_then(|theme| paint(window, theme));
        log_failure(dressed);
    }

    /// The page says it at its start and at each change. Blocks for a small file write.
    pub fn choose<R: Runtime>(&self, window: &WebviewWindow<R>, choice: ThemeChoice) -> AppResult<()> {
        if !self.store.set(choice)? {
            return Ok(());
        }
        info!(service = SERVICE, theme = ?choice, "Theme saved for the window");
        let dressed = match chosen(choice) {
            Some(theme) => window.set_theme(Some(theme)).map(|()| theme),
            None => platform::follow_system_theme(window),
        }
        .and_then(|theme| paint(window, theme));
        log_failure(dressed);
        Ok(())
    }

    /// The system's theme changed, or the window took a new one.
    pub fn theme_changed<R: Runtime>(&self, window: &WebviewWindow<R>, now: Theme) {
        let dressed = match chosen(self.store.get()) {
            // On Linux the window takes over the system's change even with a theme of its own.
            Some(theme) if theme != now => window.set_theme(Some(theme)),
            Some(_) => return,
            None => paint(window, now),
        };
        log_failure(dressed);
    }
}

fn chosen(choice: ThemeChoice) -> Option<Theme> {
    match choice {
        ThemeChoice::System => None,
        ThemeChoice::Light => Some(Theme::Light),
        ThemeChoice::Dark => Some(Theme::Dark),
    }
}

/// All that isn't drawn by the page.
fn paint<R: Runtime>(window: &WebviewWindow<R>, theme: Theme) -> tauri::Result<()> {
    window.set_background_color(Some(background(theme)))?;
    platform::theme_toolkit(window, theme)
}

fn background(theme: Theme) -> Color {
    if theme == Theme::Dark { DARK_BACKGROUND } else { LIGHT_BACKGROUND }
}

/// Only the look: the window works without it.
fn log_failure(dressed: tauri::Result<()>) {
    if let Err(error) = dressed {
        warn!(service = SERVICE, error = %error, "Cannot give the window its colours");
    }
}
