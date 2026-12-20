//! "Remove from library": the facts for its question, the removal, its undo and the end of the undo time.

use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use super::{CommandResult, blocking};
use crate::book_removal::{BookRemoval, RemovalFacts};

type Removal<'a> = State<'a, Arc<BookRemoval>>;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalFactsDto {
    freed_bytes: u64,
    has_unfinished_export: bool,
    export_files: usize,
    export_bytes: u64,
}

impl From<RemovalFacts> for RemovalFactsDto {
    fn from(facts: RemovalFacts) -> Self {
        let RemovalFacts { freed_bytes, has_unfinished_export, export_files, export_bytes } = facts;
        Self { freed_bytes, has_unfinished_export, export_files, export_bytes }
    }
}

#[tauri::command]
pub async fn book_removal_facts(removal: Removal<'_>, document_id: String) -> CommandResult<RemovalFactsDto> {
    let removal = removal.inner().clone();
    blocking(move || removal.facts(&document_id).map(RemovalFactsDto::from)).await
}

#[tauri::command]
pub async fn book_remove(removal: Removal<'_>, document_id: String, delete_exports: bool) -> CommandResult<()> {
    let removal = removal.inner().clone();
    blocking(move || removal.remove(&document_id, delete_exports)).await
}

#[tauri::command]
pub async fn book_restore(removal: Removal<'_>, document_id: String) -> CommandResult<()> {
    let removal = removal.inner().clone();
    blocking(move || removal.restore(&document_id)).await
}

#[tauri::command]
pub async fn book_purge(removal: Removal<'_>) -> CommandResult<()> {
    let removal = removal.inner().clone();
    blocking(move || removal.purge()).await
}
