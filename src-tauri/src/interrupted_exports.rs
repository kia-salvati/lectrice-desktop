//! Which exports a lost voice interrupted, and where. Exports go on by themselves when a voice works again. But a place in a book can
//! end the voice each time, and then the export would take the voice away from whoever listens, again and again: an export that loses
//! it twice at the same place waits for its listener.

use std::collections::{HashMap, HashSet};

use lectrice_app::services::Services;
use lectrice_app::{RequestContext, UseCase};
use lectrice_domain::{AudioExport, ErrorName, ExportId, ExportStatus};
use tracing::warn;

const SERVICE: &str = "interrupted_exports";
const REQUEST_ID: &str = "interrupted-exports";
/// In sentences. An export asks for some sentences ahead, so it ends that far before the one that ended the voice.
const SAME_PLACE: u32 = 4;

#[derive(Default)]
pub struct InterruptedExports {
    /// Sentences done when the voice was lost last.
    places: HashMap<ExportId, u32>,
    stuck: HashSet<ExportId>,
}

impl InterruptedExports {
    pub fn note(&mut self, id: ExportId, sentences_done: u32) {
        let before = self.places.insert(id.clone(), sentences_done);
        if before.is_some_and(|before| before.abs_diff(sentences_done) <= SAME_PLACE) {
            warn!(service = SERVICE, export_id = %id, sentences_done, "The voice was lost twice at the same place of an export; it waits for its listener");
            self.stuck.insert(id);
        }
    }

    /// What the last run of the app left: an export that says it has no voice was interrupted by its loss.
    pub fn note_from_last_run(&mut self, services: &Services) {
        for export in exports(services) {
            if export.status == ExportStatus::Paused && export.error == Some(ErrorName::SpeechEngineUnavailable) {
                self.note(export.id, export.sentences_done);
            }
        }
    }

    /// The ones that must not go on by themselves.
    pub fn take_stuck(&mut self) -> Vec<ExportId> {
        self.stuck.drain().collect()
    }
}

/// Every book's exports; none when they can't be read.
pub fn exports(services: &Services) -> Vec<AudioExport> {
    services.library.list_all_exports.run(&RequestContext::new(REQUEST_ID), ()).unwrap_or_else(|error| {
        warn!(service = SERVICE, error = %error, "Cannot list the exports");
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stuck_after(places: &[u32]) -> bool {
        let id = || ExportId::new("export-1");
        let mut interrupted = InterruptedExports::default();
        places.iter().for_each(|place| interrupted.note(id(), *place));
        let stuck = interrupted.take_stuck();
        assert!(interrupted.take_stuck().is_empty(), "told once");
        stuck == [id()]
    }

    #[test]
    fn only_the_same_place_twice_makes_an_export_wait() {
        assert!(!stuck_after(&[57]));
        assert!(stuck_after(&[57, 57]), "no sentence was finished in between");
        assert!(stuck_after(&[57, 54]) && stuck_after(&[57, 61]), "how far ahead it had asked differs");
        assert!(!stuck_after(&[57, 45]) && !stuck_after(&[57, 200]), "somewhere else in the book");
        assert!(!stuck_after(&[57, 200, 57]), "it got further in between");
        assert!(stuck_after(&[57, 200, 200]));
    }

    #[test]
    fn exports_dont_count_for_each_other() {
        let mut interrupted = InterruptedExports::default();
        interrupted.note(ExportId::new("export-1"), 3);
        interrupted.note(ExportId::new("export-2"), 3);
        assert!(interrupted.take_stuck().is_empty());
    }
}
