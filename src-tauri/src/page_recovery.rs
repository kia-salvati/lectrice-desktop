//! The page runs in a process of the web view's own. When that one dies (a crash, or a system without memory), the window stands still
//! with its last picture. The page is loaded again then: its address names the open book, and the book's place is saved.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{Runtime, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tracing::{error, warn};

use crate::composition::platform;

const SERVICE: &str = "page_recovery";
/// A page that dies again and again would only keep the computer busy.
const MAX_RELOADS: usize = 3;
const COUNTED_FOR: Duration = Duration::from_secs(60);
const GIVEN_UP_TITLE: &str = "Lectrice's window stopped working";
const GIVEN_UP_MESSAGE: &str = "The computer may be short of memory. Close other programs, then close Lectrice and start it again. Your place is saved.";

#[derive(Default)]
struct Reloads(Mutex<VecDeque<Instant>>);

impl Reloads {
    /// Whether the page may be loaded once more. Counts it if so.
    fn take(&self, now: Instant) -> bool {
        let mut recent = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        recent.retain(|at| now.duration_since(*at) < COUNTED_FOR);
        let is_allowed = recent.len() < MAX_RELOADS;
        if is_allowed {
            recent.push_back(now);
        }
        is_allowed
    }
}

/// The app works without it.
pub fn watch<R: Runtime>(window: &WebviewWindow<R>) {
    let reloads = Reloads::default();
    let own = window.clone();
    let watched = platform::on_page_process_lost(window, move |reason| {
        let is_reloaded = reloads.take(Instant::now());
        if is_reloaded {
            warn!(service = SERVICE, reason, "The page's process ended; the page is loaded again");
        } else {
            error!(service = SERVICE, reason, "The page's process ends again and again; the page is given up");
            own.dialog().message(GIVEN_UP_MESSAGE).title(GIVEN_UP_TITLE).kind(MessageDialogKind::Error).parent(&own).show(|_| {});
        }
        is_reloaded
    });
    if let Err(error) = watched {
        warn!(service = SERVICE, error = %error, "Cannot watch the page's process");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_dies_again_and_again_is_given_up_until_a_minute_has_passed() {
        let (reloads, start) = (Reloads::default(), Instant::now());
        let after = |seconds| reloads.take(start + Duration::from_secs(seconds));

        assert_eq!([0, 10, 20, 30, 59].map(after), [true, true, true, false, false]);
        assert_eq!([60, 61, 70].map(after), [true, false, true]);
    }
}
