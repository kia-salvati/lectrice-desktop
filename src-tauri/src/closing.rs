//! What ends before the process does. The order matters:
//!
//! 1. The phones get their goodbye, and speak for themselves from then on. Before the voice ends, or they would hear of a failure first.
//! 2. The exports are paused with their finished parts, then the voice ends in the middle of its sentence, also of one for a phone:
//!    nobody gets it any more, and everything below would wait for it.
//! 3. A book removed seconds ago is deleted; if that fails, the next start does it. It needs the library.
//! 4. The core lets go of the library and of the engine. A process that exits while the engine speaks is aborted by the engine's runtime
//!    (`voice-in-app`).
//! 5. The phones' server ends, and a backup file that is being written is finished.

use std::sync::Arc;

use tracing::warn;

use crate::backups::Backups;
use crate::book_removal::BookRemoval;
use crate::engine_host::{EngineHost, RELEASE_TIMEOUT};
use crate::phone_helper::PhoneHelper;

const SERVICE: &str = "closing";

pub struct Closing {
    pub host: Arc<EngineHost>,
    pub removal: Arc<BookRemoval>,
    pub helper: Option<Arc<PhoneHelper>>,
    pub backups: Option<Arc<Backups>>,
}

impl Closing {
    /// Blocks: call it off the main thread and outside async code.
    pub fn run(self) {
        let Self { host, removal, helper, backups } = self;
        if let Some(backups) = &backups {
            backups.stop();
        }
        if let Some(helper) = &helper {
            helper.quit();
        }
        host.end_voice();
        if let Err(error) = removal.purge() {
            warn!(service = SERVICE, error = %error, "Cannot delete the removed book while quitting");
        }
        host.shut_down();
        if let Some(helper) = &helper
            && !helper.wait_ended(RELEASE_TIMEOUT)
        {
            warn!(service = SERVICE, timeout_s = RELEASE_TIMEOUT.as_secs(), "Quitting while a phone's sentence is still being made");
        }
        if let Some(backups) = &backups {
            backups.finish_writing();
        }
    }
}

#[cfg(test)]
mod tests;
