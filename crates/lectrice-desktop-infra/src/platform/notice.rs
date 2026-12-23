//! The system's notifications. The per-OS adapters are in `linux/` and `windows/`; only the composition root picks them.

use std::sync::Arc;

use lectrice_domain::{AppResult, clean_name};

const MAX_LINE_CHARS: usize = 200;
/// XML has no way to write them, and Windows takes the text as XML.
const NOT_IN_XML: [char; 2] = ['\u{fffe}', '\u{ffff}'];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// The button; pressing it or the notice itself calls [`NoticePressed`].
    pub button: &'static str,
}

impl Notice {
    /// A book's title comes from its PDF: characters that hide or turn text are left out, and it is cut to a line.
    pub fn new(title: &str, body: &str, button: &'static str) -> Self {
        Self { title: one_line(title), body: one_line(body), button }
    }
}

/// Whatever came from outside, as one line without characters that hide or turn text.
pub fn one_line(text: &str) -> String {
    clean_name(text, MAX_LINE_CHARS).unwrap_or_default()
}

/// Lets the app's window come to the front, where the system hands one out with a press (Wayland).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationToken(pub String);

/// Runs on a thread of the adapter.
pub type NoticePressed = Arc<dyn Fn(Option<ActivationToken>) + Send + Sync>;

pub trait Notifier: Send + Sync {
    /// Whether the user sees it is up to the system (notifications turned off, "do not disturb").
    fn show(&self, notice: &Notice) -> AppResult<()>;
}

/// For the adapters whose system reads markup in the text.
pub(crate) fn escape_markup(text: &str) -> String {
    text.replace(NOT_IN_XML, "").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_from_a_pdf_stays_one_honest_line() {
        let notice = Notice::new("Ready", &format!("evil\u{202e}f\u{ad}dp\n\u{7}title {}", "x".repeat(300)), "Open");

        assert!(notice.body.starts_with("evilfdp title xxx"));
        assert_eq!(notice.body.chars().count(), MAX_LINE_CHARS);
    }

    #[test]
    fn markup_is_shown_not_read() {
        assert_eq!(escape_markup("a\u{fffe}b\u{ffff}c"), "abc", "no document could hold them");
        assert_eq!(escape_markup("<b>C & \"C++\"</b>"), "&lt;b&gt;C &amp; &quot;C++&quot;&lt;/b&gt;");
    }
}
