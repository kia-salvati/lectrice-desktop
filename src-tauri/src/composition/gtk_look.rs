//! What GTK draws itself (the open drop-down lists, dialogs, a title bar of its own) in the window's theme, also where
//! `GTK_THEME` is set. GTK then takes light or dark from there and ignores what the window asks for; the start script of an AppImage
//! always sets it, to the system's. So the same theme in the wanted colours is laid over it.

use std::cell::RefCell;

use gtk::{CssProvider, StyleContext, gdk};
use tauri::Theme;

const FIXED_THEME: &str = "GTK_THEME";
const DARK_VARIANT: &str = "dark";
/// GTK puts its theme at the priority of the settings, not at the one named after themes. Right over it, under what apps and people set.
const PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_SETTINGS + 1;

thread_local! {
    /// GTK lives on the main thread, and so does this.
    static LAID_OVER: RefCell<Option<CssProvider>> = const { RefCell::new(None) };
}

/// Call it on the main thread. Does nothing where GTK follows the window by itself.
pub fn follow(theme: Theme) {
    let fixed = std::env::var(FIXED_THEME).unwrap_or_default();
    let (Some(name), Some(screen)) = (name_of(&fixed), gdk::Screen::default()) else { return };
    let variant = (theme == Theme::Dark).then_some(DARK_VARIANT);
    LAID_OVER.with_borrow_mut(|laid_over| {
        if let Some(before) = laid_over.take() {
            StyleContext::remove_provider_for_screen(&screen, &before);
        }
        *laid_over = CssProvider::named(name, variant);
        if let Some(provider) = laid_over {
            StyleContext::add_provider_for_screen(&screen, provider, PRIORITY);
        }
    });
}

/// `Adwaita:light` → `Adwaita`.
fn name_of(fixed: &str) -> Option<&str> {
    fixed.split(':').next().filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_stands_before_the_variant() {
        assert_eq!((name_of("Adwaita:light"), name_of("HighContrast")), (Some("Adwaita"), Some("HighContrast")));
        assert_eq!((name_of(""), name_of(":dark")), (None, None));
    }
}
