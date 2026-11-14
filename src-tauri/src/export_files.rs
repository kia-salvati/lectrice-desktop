//! Finished exports on the desktop: every book's exports (for the "ready" toast), "Save as…", which moves the file
//! out of Lectrice like Android's "Save to Audiobooks", and the file "Show in folder" points at.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use lectrice_app::exports::MarkExportSavedArgs;
use lectrice_app::services::Services;
use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::move_file;
use lectrice_domain::{AppError, AppResult, AudioExport, ErrorName, ExportFormat, ExportId, ExportLocation, ExportStatus};
use tracing::{info, warn};

use crate::engine_host::EngineHost;

const SERVICE: &str = "export_files";
const REQUEST_ID: &str = "export-files";
/// Keeps the suggested name readable and well under file-system limits.
const MAX_NAME_CHARS: usize = 150;
const FALLBACK_TITLE: &str = "Lectrice export";
/// Characters Windows or Linux refuse in a file name.
const NOT_IN_FILE_NAMES: &str = r#"/\:*?"<>|"#;

pub struct ExportFiles {
    engine: Arc<EngineHost>,
}

impl ExportFiles {
    pub fn new(engine: Arc<EngineHost>) -> Self {
        Self { engine }
    }

    /// Every book's exports, newest first.
    pub fn list(&self) -> AppResult<Vec<AudioExport>> {
        self.services()?.library.list_all_exports.run(&context(), ())
    }

    /// The name the save dialog suggests, `{Title} - {Voice}.m4b`; refused unless the export is done and still in
    /// Lectrice.
    pub fn suggested_name(&self, export_id: &str) -> AppResult<String> {
        let services = self.services()?;
        let (export, _) = finished_file(&services, export_id)?;
        let voice = voice_name(&services, &export);
        Ok(format!("{} - {}.{}", file_stem(&export.title), file_stem(&voice), export.format.extension()))
    }

    /// Moves the finished file to `target` (a file there is replaced: the dialog asked) and records the new place.
    /// Answers the path the file has now.
    pub fn save_to(&self, export_id: &str, target: &Path) -> AppResult<String> {
        let started = Instant::now();
        let (export, file) = finished_file(&self.services()?, export_id)?;
        let target = with_extension(target, export.format);
        let saved_at = target.to_str().ok_or_else(|| AppError::new(ErrorName::RequestInvalid).with_detail("the chosen path isn't valid Unicode"))?.to_string();
        // The services are let go during the move (seconds across disks), so an engine reload doesn't wait for it.
        let moved = move_file(&file, &target)?;
        let marked = self
            .services()
            .and_then(|services| services.library.mark_export_saved.run(&context(), MarkExportSavedArgs { id: export.id.clone(), uri: saved_at.clone() }));
        if let Err(error) = marked {
            if let Err(back) = move_file(&target, &file) {
                warn!(service = SERVICE, export_id, error = %back, "Cannot put the export file back after a failed save");
            }
            return Err(error);
        }
        info!(service = SERVICE, export_id, moved = ?moved, move_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX), "Export moved out of Lectrice");
        Ok(saved_at)
    }

    /// The file of a finished export, in Lectrice or where it was saved. `ExportNotFound` when it isn't there any more.
    pub fn file_path(&self, export_id: &str) -> AppResult<PathBuf> {
        let export = find(&self.services()?, export_id)?;
        let path = match export.location {
            Some(ExportLocation::AppStorage { path }) => path,
            Some(ExportLocation::Shared { uri }) => PathBuf::from(uri),
            None => return Err(not_ready(&export)),
        };
        if !path.is_file() {
            return Err(AppError::new(ErrorName::ExportNotFound).with_detail(format!("the file of export {export_id} was moved or deleted")));
        }
        Ok(path)
    }

    fn services(&self) -> AppResult<Services> {
        self.engine.services().ok_or_else(|| AppError::new(ErrorName::SpeechEngineUnavailable).with_detail("the engine is being swapped"))
    }
}

fn context() -> RequestContext {
    RequestContext::new(REQUEST_ID)
}

fn find(services: &Services, export_id: &str) -> AppResult<AudioExport> {
    let id = ExportId::new(export_id.trim());
    let exports = services.library.list_all_exports.run(&context(), ())?;
    exports.into_iter().find(|export| export.id == id).ok_or_else(|| AppError::new(ErrorName::ExportNotFound).with_detail(format!("export {export_id}")))
}

/// A done export whose file is still in Lectrice.
fn finished_file(services: &Services, export_id: &str) -> AppResult<(AudioExport, PathBuf)> {
    let export = find(services, export_id)?;
    match (&export.status, &export.location) {
        (ExportStatus::Done, Some(ExportLocation::AppStorage { path })) => {
            let path = path.clone();
            Ok((export, path))
        }
        (ExportStatus::Done, Some(ExportLocation::Shared { .. })) => {
            Err(AppError::new(ErrorName::RequestInvalid).with_detail(format!("export {export_id} was already saved outside Lectrice")))
        }
        _ => Err(not_ready(&export)),
    }
}

fn not_ready(export: &AudioExport) -> AppError {
    AppError::new(ErrorName::ExportNotReady).with_detail(format!("export {} is {:?}", export.id, export.status))
}

/// The voice's display name ("Heart"); its id when no engine is loaded to name it.
fn voice_name(services: &Services, export: &AudioExport) -> String {
    let voices = services.speech.as_ref().and_then(|speech| speech.list_voices.run(&context(), ()).ok());
    voices.and_then(|list| list.voices.into_iter().find(|voice| voice.id == export.voice_id)).map_or_else(|| export.voice_id.to_string(), |voice| voice.name)
}

/// Drops what file systems refuse and squeezes whitespace.
fn file_stem(text: &str) -> String {
    let cleaned: String = text.chars().map(|character| if character.is_control() || NOT_IN_FILE_NAMES.contains(character) { ' ' } else { character }).collect();
    let stem: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME_CHARS).collect();
    let stem = stem.trim().trim_matches('.').to_string();
    if stem.is_empty() { FALLBACK_TITLE.to_string() } else { stem }
}

/// The save dialog doesn't add the extension when the user types a name without it. It only asked about replacing
/// the typed name, so a file already at the name with the extension is kept: the export becomes `Name (2).m4b`.
fn with_extension(target: &Path, format: ExportFormat) -> PathBuf {
    let extension = format.extension();
    if target.extension().is_some_and(|current| current.eq_ignore_ascii_case(extension)) {
        return target.to_path_buf();
    }
    let stem = target.file_name().map(|name| name.to_os_string()).unwrap_or_default();
    let mut copy = 1;
    loop {
        let mut name = stem.clone();
        if copy > 1 {
            name.push(format!(" ({copy})"));
        }
        name.push(format!(".{extension}"));
        let candidate = target.with_file_name(name);
        if !candidate.exists() {
            return candidate;
        }
        copy += 1;
    }
}

#[cfg(test)]
mod tests;
