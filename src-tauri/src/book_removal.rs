//! "Remove from library" with an undo time, over the core's soft remove (main repo `docs/android-logic/21-*`). The page
//! owns the seconds; what happens to the removed book's exports is kept here, so quitting finishes the removal as it
//! was asked.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lectrice_app::exports::PauseAudioExportArgs;
use lectrice_app::library::PurgeRemovedDocumentsArgs;
use lectrice_app::services::Services;
use lectrice_app::{RequestContext, UseCase};
use lectrice_domain::{AppError, AppResult, AudioExport, DocumentId, ErrorName, ExportLocation, ExportStatus, PauseReason};
use tracing::{info, warn};

use crate::engine_host::EngineHost;

const SERVICE: &str = "book_removal";
const REQUEST_ID: &str = "book-removal";

/// What the question before a removal says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemovalFacts {
    /// The book's folder and its cached audio.
    pub freed_bytes: u64,
    pub has_unfinished_export: bool,
    /// Finished exports still inside Lectrice; files saved elsewhere are never touched.
    pub export_files: usize,
    pub export_bytes: u64,
}

struct Pending {
    id: DocumentId,
    delete_exports: bool,
}

pub struct BookRemoval {
    engine: Arc<EngineHost>,
    /// The book whose undo time runs.
    pending: Mutex<Option<Pending>>,
}

impl BookRemoval {
    pub fn new(engine: Arc<EngineHost>) -> Self {
        Self { engine, pending: Mutex::new(None) }
    }

    pub fn facts(&self, document_id: &str) -> AppResult<RemovalFacts> {
        let id = DocumentId::parse(document_id)?;
        let services = self.services()?;
        let usage = services.library.storage_usage.run(&context(), ())?;
        let book = usage.documents.iter().find(|usage| usage.document_id == id).ok_or_else(|| AppError::new(ErrorName::DocumentNotFound))?;
        let exports = exports_of(&services, &id)?;
        let in_lectrice = |export: &&AudioExport| export.status == ExportStatus::Done && matches!(export.location, Some(ExportLocation::AppStorage { .. }));
        Ok(RemovalFacts {
            freed_bytes: book.library_bytes + book.cache_bytes,
            has_unfinished_export: exports.iter().any(|export| export.status.is_unfinished()),
            export_files: exports.iter().filter(in_lectrice).count(),
            export_bytes: exports.iter().filter(in_lectrice).filter_map(|export| export.file_bytes).sum(),
        })
    }

    /// Hides the book and pauses its unfinished exports; nothing of it is deleted yet. A book removed before it is
    /// deleted first: only the latest removal can be undone.
    pub fn remove(&self, document_id: &str, delete_exports: bool) -> AppResult<()> {
        let id = DocumentId::parse(document_id)?;
        let mut pending = self.pending();
        self.purge_removed(&mut pending)?;
        let services = self.services()?;
        services.library.remove.run(&context(), id.clone())?;
        pause_exports(&services, &id);
        info!(service = SERVICE, doc_id = %id, delete_exports, "Book removed; it can be brought back until the purge");
        *pending = Some(Pending { id, delete_exports });
        Ok(())
    }

    /// Its paused export stays paused, as on the phone; the export panel offers to continue it.
    pub fn restore(&self, document_id: &str) -> AppResult<()> {
        let id = DocumentId::parse(document_id)?;
        let mut pending = self.pending();
        self.services()?.library.restore.run(&context(), id.clone())?;
        pending.take_if(|removed| removed.id == id);
        Ok(())
    }

    /// Ends the undo time: deletes the removed book for good, its finished exports only when that was asked.
    pub fn purge(&self) -> AppResult<()> {
        self.purge_removed(&mut self.pending())
    }

    fn purge_removed(&self, pending: &mut Option<Pending>) -> AppResult<()> {
        let Some(removed) = pending.as_ref() else { return Ok(()) };
        let delete_exports_for = removed.delete_exports.then(|| removed.id.clone()).into_iter().collect();
        self.services()?.library.purge_removed.run(&context(), PurgeRemovedDocumentsArgs { delete_exports_for })?;
        *pending = None;
        Ok(())
    }

    fn pending(&self) -> MutexGuard<'_, Option<Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn services(&self) -> AppResult<Services> {
        self.engine.services_after_reload().ok_or_else(|| AppError::new(ErrorName::Internal).with_detail("the core has shut down"))
    }
}

fn context() -> RequestContext {
    RequestContext::new(REQUEST_ID)
}

fn exports_of(services: &Services, id: &DocumentId) -> AppResult<Vec<AudioExport>> {
    let exports = services.library.list_all_exports.run(&context(), ())?;
    Ok(exports.into_iter().filter(|export| export.document_id == *id).collect())
}

/// So they stop working on a book that may be deleted. One that can't be paused is only logged: the purge cancels it.
fn pause_exports(services: &Services, id: &DocumentId) {
    let Some(exports) = &services.exports else { return };
    let paused = exports_of(services, id).and_then(|found| {
        found
            .into_iter()
            .filter(|export| export.status.is_unfinished())
            .try_for_each(|export| exports.pause.run(&context(), PauseAudioExportArgs { id: export.id, reason: PauseReason::User }).map(drop))
    });
    if let Err(error) = paused {
        warn!(service = SERVICE, doc_id = %id, error = %error, "Cannot pause the removed book's exports");
    }
}

#[cfg(test)]
mod tests;
