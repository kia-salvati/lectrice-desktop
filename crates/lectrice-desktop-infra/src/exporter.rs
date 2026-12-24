use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use lectrice_domain::{
    AppError, AppResult, AudioExporter, ChapterMark, DiskSpace, ErrorName, ExportId, ExportPart, ExportTarget, ExportWriter, ExportedFile, LectriceMap,
};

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

    /// Without this forward the trait's default would measure nothing, and an export could start on a full drive.
    fn space_for(&self, output_ms: u64, sample_rate: u32) -> AppResult<Option<DiskSpace>> {
        self.current().space_for(output_ms, sample_rate)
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

    /// Without this forward the trait's default would add nothing, and desktop audiobooks would carry no sentence map.
    fn attach_map(&self, file: &ExportedFile, map: &LectriceMap) -> AppResult<u64> {
        self.current().attach_map(file, map)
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

    /// Feature 23: the sentence map reaches the real exporter instead of the trait's do-nothing default.
    #[test]
    fn the_sentence_map_goes_to_the_current_exporter() {
        let exporter = SwappableExporter::new(Arc::new(UnavailableExporter::new(Arc::new(FilesOnly), "ffmpeg is missing")));
        let file = ExportedFile { path: "book.m4b".into(), size_bytes: 1_000 };
        let map = LectriceMap {
            format: "lectrice-map".into(),
            version: 1,
            document_id: lectrice_domain::DocumentId::parse(&format!("{:064x}", 1)).unwrap(),
            cleaner_version: 2,
            engine_id: "kokoro-v1.0".into(),
            voice_id: "af_heart".into(),
            speed_percent: 100,
            read_aloud: lectrice_domain::ReadAloud::default(),
            range: None,
            sample_rate: 24_000,
            duration_ms: 5_000,
            sentences: Vec::new(),
        };
        assert_eq!(exporter.attach_map(&file, &map).unwrap(), 0, "an exporter without a map step adds nothing");

        exporter.replace(Arc::new(Available));

        assert_eq!(exporter.attach_map(&file, &map).unwrap(), MAP_BYTES);
    }

    #[test]
    fn the_space_an_export_needs_is_asked_of_the_current_exporter() {
        let exporter = SwappableExporter::new(Arc::new(Available));

        assert_eq!(exporter.space_for(7, 24_000).unwrap(), Some(DiskSpace { needed_bytes: 7, free_bytes: 24_000 }));
    }

    const MAP_BYTES: u64 = 321;

    /// An exporter whose tooling is there.
    struct Available;

    impl AudioExporter for Available {
        fn check_available(&self) -> AppResult<()> {
            Ok(())
        }

        fn begin_part(&self, target: &ExportTarget, part_index: u32, sample_rate: u32) -> AppResult<Box<dyn ExportWriter>> {
            FilesOnly.begin_part(target, part_index, sample_rate)
        }

        fn space_for(&self, output_ms: u64, sample_rate: u32) -> AppResult<Option<DiskSpace>> {
            Ok(Some(DiskSpace { needed_bytes: output_ms, free_bytes: sample_rate.into() }))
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

        fn attach_map(&self, _file: &ExportedFile, _map: &LectriceMap) -> AppResult<u64> {
            Ok(MAP_BYTES)
        }
    }
}
