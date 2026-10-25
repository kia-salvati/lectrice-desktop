use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use lectrice_domain::{AppError, AppResult, AudioExporter, ChapterMark, ErrorName, ExportId, ExportPart, ExportTarget, ExportWriter, ExportedFile};

/// The exporter the services hold. When ffmpeg is installed while the app runs, the shell puts a working exporter in
/// its place, without assembling the services again.
pub struct SwappableExporter {
    current: RwLock<Arc<dyn AudioExporter>>,
}

impl SwappableExporter {
    pub fn new(initial: Arc<dyn AudioExporter>) -> Self {
        Self { current: RwLock::new(initial) }
    }

    pub fn replace(&self, next: Arc<dyn AudioExporter>) {
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = next;
    }

    fn current(&self) -> Arc<dyn AudioExporter> {
        self.current.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl AudioExporter for SwappableExporter {
    fn check_available(&self) -> AppResult<()> {
        self.current().check_available()
    }

    fn begin_part(&self, target: &ExportTarget, part_index: u32, sample_rate: u32) -> AppResult<Box<dyn ExportWriter>> {
        self.current().begin_part(target, part_index, sample_rate)
    }

    fn assemble(&self, target: &ExportTarget, parts: &[ExportPart], chapters: &[ChapterMark]) -> AppResult<ExportedFile> {
        self.current().assemble(target, parts, chapters)
    }

    fn discard_parts(&self, export_id: &ExportId) -> AppResult<()> {
        self.current().discard_parts(export_id)
    }

    fn parts_bytes(&self) -> AppResult<u64> {
        self.current().parts_bytes()
    }

    fn delete_file(&self, path: &Path) -> AppResult<()> {
        self.current().delete_file(path)
    }
}

/// Wraps the exporter when its program can't make files (e.g. ffmpeg is missing): new exports are refused with
/// `ExporterUnavailable` and the reason, while the files of earlier exports can still be measured and deleted.
pub struct UnavailableExporter {
    files: Arc<dyn AudioExporter>,
    reason: String,
}

impl UnavailableExporter {
    pub fn new(files: Arc<dyn AudioExporter>, reason: impl Into<String>) -> Self {
        Self { files, reason: reason.into() }
    }

    fn refuse(&self) -> AppError {
        AppError::new(ErrorName::ExporterUnavailable).with_detail(self.reason.clone())
    }
}

impl AudioExporter for UnavailableExporter {
    fn check_available(&self) -> AppResult<()> {
        Err(self.refuse())
    }

    fn begin_part(&self, _target: &ExportTarget, _part_index: u32, _sample_rate: u32) -> AppResult<Box<dyn ExportWriter>> {
        Err(self.refuse())
    }

    fn assemble(&self, _target: &ExportTarget, _parts: &[ExportPart], _chapters: &[ChapterMark]) -> AppResult<ExportedFile> {
        Err(self.refuse())
    }

    fn discard_parts(&self, export_id: &ExportId) -> AppResult<()> {
        self.files.discard_parts(export_id)
    }

    fn parts_bytes(&self) -> AppResult<u64> {
        self.files.parts_bytes()
    }

    fn delete_file(&self, path: &Path) -> AppResult<()> {
        self.files.delete_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS_BYTES: u64 = 42;

    /// Only the file operations are reachable through the wrapper.
    struct FilesOnly;

    impl AudioExporter for FilesOnly {
        fn check_available(&self) -> AppResult<()> {
            unreachable!()
        }

        fn begin_part(&self, _target: &ExportTarget, _part_index: u32, _sample_rate: u32) -> AppResult<Box<dyn ExportWriter>> {
            unreachable!()
        }

        fn assemble(&self, _target: &ExportTarget, _parts: &[ExportPart], _chapters: &[ChapterMark]) -> AppResult<ExportedFile> {
            unreachable!()
        }

        fn discard_parts(&self, _export_id: &ExportId) -> AppResult<()> {
            Ok(())
        }

        fn parts_bytes(&self) -> AppResult<u64> {
            Ok(PARTS_BYTES)
        }

        fn delete_file(&self, _path: &Path) -> AppResult<()> {
            Ok(())
        }
    }

    #[test]
    fn new_exports_are_refused_with_the_reason() {
        let exporter = UnavailableExporter::new(Arc::new(FilesOnly), "ffmpeg is missing");

        let error = exporter.check_available().unwrap_err();

        assert_eq!(error.primary(), ErrorName::ExporterUnavailable);
        assert_eq!(error.detail(), Some("ffmpeg is missing"));
    }

    #[test]
    fn earlier_export_files_are_still_handled() {
        let exporter = UnavailableExporter::new(Arc::new(FilesOnly), "ffmpeg is missing");

        assert_eq!(exporter.parts_bytes().unwrap(), PARTS_BYTES);
        exporter.delete_file(Path::new("old.m4b")).unwrap();
    }

    #[test]
    fn a_replaced_exporter_answers_from_then_on() {
        let exporter = SwappableExporter::new(Arc::new(UnavailableExporter::new(Arc::new(FilesOnly), "ffmpeg is missing")));
        assert_eq!(exporter.check_available().unwrap_err().primary(), ErrorName::ExporterUnavailable);

        exporter.replace(Arc::new(Available));

        exporter.check_available().unwrap();
        assert_eq!(exporter.parts_bytes().unwrap(), PARTS_BYTES);
    }

    /// An exporter whose tooling is there.
    struct Available;

    impl AudioExporter for Available {
        fn check_available(&self) -> AppResult<()> {
            Ok(())
        }

        fn begin_part(&self, target: &ExportTarget, part_index: u32, sample_rate: u32) -> AppResult<Box<dyn ExportWriter>> {
            FilesOnly.begin_part(target, part_index, sample_rate)
        }

        fn assemble(&self, target: &ExportTarget, parts: &[ExportPart], chapters: &[ChapterMark]) -> AppResult<ExportedFile> {
            FilesOnly.assemble(target, parts, chapters)
        }

        fn discard_parts(&self, export_id: &ExportId) -> AppResult<()> {
            FilesOnly.discard_parts(export_id)
        }

        fn parts_bytes(&self) -> AppResult<u64> {
            FilesOnly.parts_bytes()
        }

        fn delete_file(&self, path: &Path) -> AppResult<()> {
            FilesOnly.delete_file(path)
        }
    }
}
