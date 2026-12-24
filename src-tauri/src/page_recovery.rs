//! The page runs in a process of the web view's own. When that one dies (a crash, or a system without memory) or hangs, the window stands
//! still with its last picture. The page is loaded again then: its address names the open book, and the book's place is saved.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{Runtime, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tracing::{error, warn};

use crate::composition::platform;

const SERVICE: &str = "page_recovery";
/// A page that dies again and again would only keep the computer busy.
const MAX_RELOADS: usize = 3;
/// A page that lived for so long starts anew. One that needs more memory than there is can take a while to die, each time.
const SOUND_AFTER: Duration = Duration::from_secs(5 * 60);
/// How long a page may answer neither mouse nor keys. The largest books keep it busy for two seconds, so a slow computer has room, too.
const PATIENCE: Duration = Duration::from_secs(30);
const GIVEN_UP_TITLE: &str = "Lectrice's window stopped working";
const GIVEN_UP_MESSAGE: &str = "The computer may be short of memory. Close other programs, then close Lectrice and start it again. Your place is saved.";

/// How often the page was loaded again since one last lived for long, and when the last time was.
#[derive(Default)]
struct Reloads(Mutex<(usize, Option<Instant>)>);

impl Reloads {
    /// Whether the page may be loaded once more. Counts it if so.
    fn take(&self, now: Instant) -> bool {
        let mut reloads = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (count, last) = &mut *reloads;
        if last.is_some_and(|last| now.duration_since(last) >= SOUND_AFTER) {
            *count = 0;
        }
        let is_allowed = *count < MAX_RELOADS;
        if is_allowed {
            *count += 1;
            *last = Some(now);
        }
        is_allowed
    }
}

/// The app works without it.
pub fn watch<R: Runtime>(window: &WebviewWindow<R>) {
    let reloads = Reloads::default();
    let own = window.clone();
    let watched = platform::on_page_process_lost(window, PATIENCE, move |reason| {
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
    fn a_page_that_dies_again_and_again_is_given_up_however_long_each_takes() {
        for seconds in [1, 20, 60, 299] {
            let (reloads, start) = (Reloads::default(), Instant::now());
            let dies = |time: u64| reloads.take(start + Duration::from_secs(time * seconds));
            assert_eq!([0, 1, 2, 3].map(dies), [true, true, true, false], "every {seconds} s");
        }
    }

    #[test]
    fn a_page_that_lived_for_long_starts_anew() {
        let (reloads, start) = (Reloads::default(), Instant::now());
        let after = |seconds| reloads.take(start + Duration::from_secs(seconds));
        assert_eq!([0, 10, 20].map(after), [true; 3]);
        assert_eq!([320, 330, 340, 350].map(after), [true, true, true, false]);
    }
}
