use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::http::HeaderValue;
use lectrice_desktop_infra::models::Manifest;
use lectrice_desktop_infra::platform::power::{AwakeReason, PowerSource, PowerState, SleepHold, SleepInhibitor};
use lectrice_desktop_infra::voice::VoiceProgram;
use lectrice_desktop_infra::{BaseDirs, DesktopFolders, FfmpegLocator, FfmpegProblem, FfmpegUnavailable};
use lectrice_domain::{
    AppError, AppResult, Block, BlockKind, Cancellation, Deadline, Document, DocumentId, DocumentMeta, DocumentWriter, EncodedImage, ErrorName,
    ExportRecordStore, FigureRegion, FreeMemory, MemoryProbe, PauseReason, PdfContent, PdfFigureSource, PdfTextSource, Sentence, SentenceId,
};
use lectrice_infra::{FsDocumentRepository, FsExportRecordStore};
use serde_json::json;
use tempfile::TempDir;

use crate::composition::{self, Core, EngineChoice, PdfAccess, VoiceLoader};
use crate::engine_host::{EngineHost, EngineTarget};

#[cfg(target_os = "linux")]
const NATIVE_TARGET: &str = "linux-x64";
#[cfg(target_os = "windows")]
const NATIVE_TARGET: &str = "win-x64";

pub const FAST_BUNDLE: &str = "kokoro-en-v1_0-fast";
pub const FAST_ENGINE: &str = "kokoro-v1.0-lectrice-fast-v1";

/// pdfium binds once per process, so every test shares one reader.
static PDF_READER: OnceLock<PdfAccess> = OnceLock::new();

pub struct NoFfmpeg;

impl FfmpegLocator for NoFfmpeg {
    fn locate(&self) -> Result<PathBuf, FfmpegUnavailable> {
        Err(FfmpegUnavailable { problem: FfmpegProblem::NotFound, fix: "Install ffmpeg." })
    }
}

/// `native/fetch.sh` puts it there.
pub fn pdf_reader() -> PdfAccess {
    PDF_READER
        .get_or_init(|| {
            let library =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../native/lib").join(NATIVE_TARGET).join(lectrice_desktop_infra::native::pdfium_file_name());
            assert!(library.is_file(), "{} is missing: run native/fetch.sh", library.display());
            composition::open_pdf_reader(composition::PdfReaderChoice::InProcess, &library, FakeMemory::plenty()).unwrap()
        })
        .clone()
}

/// The voice program that Cargo builds with the tests of its own package.
pub fn voice_program() -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    let program = tests.ancestors().nth(2).unwrap().join(format!("{}{}", lectrice_desktop_voice::PROGRAM_NAME, std::env::consts::EXE_SUFFIX));
    assert!(program.is_file(), "{} is missing: run `cargo test --workspace`", program.display());
    program
}

/// A program that breaks as it is told, instead of the voice (`examples/breaking_voice.rs` of its package).
pub fn breaking_voice() -> PathBuf {
    let program = voice_program().with_file_name("examples").join(format!("breaking_voice{}", std::env::consts::EXE_SUFFIX));
    assert!(program.is_file(), "{} is missing: run `cargo test --workspace`", program.display());
    program
}

pub fn voices(memory: Arc<FakeMemory>) -> Arc<VoiceLoader> {
    Arc::new(VoiceLoader::with_program(VoiceProgram::new(voice_program()), memory))
}

/// Reads every PDF until the import is cancelled.
pub struct EndlessReader;

impl PdfTextSource for EndlessReader {
    fn read_runs(&self, _pdf: &[u8], cancellation: &Cancellation) -> AppResult<PdfContent> {
        loop {
            cancellation.check()?;
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl PdfFigureSource for EndlessReader {
    fn render_figures(
        &self,
        _pdf: &[u8],
        _regions: &[FigureRegion],
        _start: &mut dyn FnMut() -> AppResult<Deadline>,
        _cancellation: &Cancellation,
        _store: &mut dyn FnMut(usize, EncodedImage) -> AppResult<()>,
    ) -> AppResult<Vec<usize>> {
        unreachable!("no PDF is ever read")
    }
}

/// A core whose imports only end when they are cancelled.
pub fn endless_host(root: &TempDir) -> Arc<EngineHost> {
    let folders = folders(root);
    folders.create_all().unwrap();
    let core = composition::start(&folders, PdfAccess { reader: Arc::new(EndlessReader), pages: None }, Arc::new(NoFfmpeg), voices(FakeMemory::plenty()), None)
        .unwrap();
    EngineHost::start(core, None, HeaderValue::from_static(ORIGIN)).unwrap()
}

pub fn folders(root: &TempDir) -> DesktopFolders {
    let local_data = root.path().join("data");
    DesktopFolders::layout(&BaseDirs { logs: local_data.join("logs"), local_data, cache: root.path().join("cache") })
}

/// Counts the holds that exist.
#[derive(Default)]
pub struct FakeSleep {
    held: Arc<AtomicUsize>,
    asked: AtomicUsize,
    /// A system without such a service.
    pub missing: AtomicBool,
    /// Lock it, and the desktop hangs.
    pub answers: Mutex<()>,
}

struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FakeSleep {
    pub fn held(&self) -> usize {
        self.held.load(Ordering::SeqCst)
    }

    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl SleepInhibitor for FakeSleep {
    fn hold(&self, _reason: AwakeReason) -> AppResult<SleepHold> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        drop(self.answers.lock().unwrap());
        if self.missing.load(Ordering::SeqCst) {
            return Err(AppError::new(ErrorName::Internal));
        }
        self.held.fetch_add(1, Ordering::SeqCst);
        Ok(SleepHold::new(Held(self.held.clone())))
    }
}

pub struct FakePower(Mutex<PowerState>);

impl FakePower {
    pub fn new(state: PowerState) -> Self {
        Self(Mutex::new(state))
    }

    pub fn set(&self, state: PowerState) {
        *self.0.lock().unwrap() = state;
    }
}

impl PowerSource for FakePower {
    fn state(&self) -> PowerState {
        *self.0.lock().unwrap()
    }
}

#[track_caller]
pub fn wait_until(done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "not in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Says the number it holds.
pub struct FakeMemory(pub AtomicU64);

impl FakeMemory {
    pub fn plenty() -> Arc<Self> {
        Arc::new(Self(AtomicU64::new(u64::MAX / 2)))
    }
}

impl MemoryProbe for FakeMemory {
    fn free_memory(&self) -> Option<FreeMemory> {
        let bytes = self.0.load(Ordering::SeqCst);
        Some(FreeMemory { ram_bytes: bytes, with_swap_bytes: bytes })
    }
}

pub fn start(root: &TempDir, ffmpeg: impl FfmpegLocator + 'static, engine: Option<&EngineChoice>) -> AppResult<Core> {
    start_with(root, ffmpeg, FakeMemory::plenty(), engine)
}

pub fn start_with(root: &TempDir, ffmpeg: impl FfmpegLocator + 'static, memory: Arc<FakeMemory>, engine: Option<&EngineChoice>) -> AppResult<Core> {
    let folders = folders(root);
    folders.create_all()?;
    composition::start(&folders, pdf_reader(), Arc::new(ffmpeg), voices(memory), engine)
}

pub const ORIGIN: &str = "tauri://localhost";

/// The core over the library in `root`, without ffmpeg.
pub fn host(root: &TempDir, engine: Option<&EngineChoice>, bundle_id: Option<&str>) -> Arc<EngineHost> {
    host_with(root, FakeMemory::plenty(), engine, bundle_id)
}

pub fn host_with(root: &TempDir, memory: Arc<FakeMemory>, engine: Option<&EngineChoice>, bundle_id: Option<&str>) -> Arc<EngineHost> {
    let core = start_with(root, NoFfmpeg, memory, engine).unwrap();
    EngineHost::start(core, bundle_id.map(str::to_string), HeaderValue::from_static(ORIGIN)).unwrap()
}

/// A real bundle in the main repo checkout next to this one (`../lectrice/models/<folder>`), if it is there, loaded
/// as the built-in manifest's `bundle_id`.
pub fn sibling_model(folder: &str, bundle_id: &str) -> Option<EngineChoice> {
    let model_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lectrice/models").join(folder);
    if model_dir.is_dir() {
        return Some(composition::engine_choice(model_dir, Manifest::builtin().unwrap().bundle(bundle_id).unwrap()));
    }
    eprintln!("skipped: no model folder at {}", model_dir.display());
    None
}

/// Of [`breaking_host`].
pub fn voice_folder(root: &TempDir) -> PathBuf {
    root.path().join("voice")
}

/// The process ids of the programs that [`breaking_host`] has started.
pub fn voice_programs(root: &TempDir) -> Vec<String> {
    let starts = std::fs::read_to_string(voice_folder(root).join("starts")).unwrap_or_default();
    starts.lines().map(str::to_string).collect()
}

/// A host whose voice is a program that lives as `lives` says, one line for each start.
pub fn breaking_host(root: &TempDir, lives: &[&str], ffmpeg: Arc<dyn FfmpegLocator>) -> (Arc<EngineHost>, EngineTarget) {
    let voice = voice_folder(root);
    std::fs::create_dir_all(&voice).unwrap();
    std::fs::write(voice.join("lives"), lives.join("\n")).unwrap();
    let fast = Manifest::builtin().unwrap().bundle(FAST_BUNDLE).unwrap().clone();
    let target = EngineTarget { bundle_id: FAST_BUNDLE.into(), choice: composition::engine_choice(voice, &fast) };
    let folders = folders(root);
    folders.create_all().unwrap();
    let voices = Arc::new(VoiceLoader::with_program(VoiceProgram::new(breaking_voice()), FakeMemory::plenty()));
    let core = composition::start(&folders, pdf_reader(), ffmpeg, voices, Some(&target.choice)).unwrap();
    (EngineHost::start(core, Some(FAST_BUNDLE.into()), HeaderValue::from_static(ORIGIN)).unwrap(), target)
}

const ADDED: &str = "2026-12-20T10:00:00Z";
const SENTENCES: [&str; 3] = ["The ferry left at dawn.", "Nobody waved.", "The bell rang twice."];

/// A book of invented sentences.
pub fn save_book(root: &TempDir, number: u32) -> DocumentId {
    let blocks = SENTENCES.iter().zip(0..).map(|(text, id)| Block {
        id,
        kind: BlockKind::Paragraph,
        level: None,
        page_index: 1,
        spoken: true,
        text: None,
        sentences: vec![Sentence { id: SentenceId(id), text: (*text).into(), page_index: 1, speech_text: None }],
        cue: None,
        image: None,
    });
    let document = Document {
        id: DocumentId::parse(&format!("{number:064x}")).unwrap(),
        title: "The Ferry".into(),
        source_file_name: "ferry.pdf".into(),
        page_count: 1,
        cleaner_version: 1,
        pages: Vec::new(),
        toc: Vec::new(),
        blocks: blocks.collect(),
    };
    let meta: DocumentMeta = serde_json::from_value(json!({ "addedAt": ADDED, "lastOpenedAt": ADDED })).unwrap();
    FsDocumentRepository::new(&folders(root).library).save(&document, b"%PDF-1.7 invented", &meta).unwrap();
    document.id
}

pub const PAUSED_EXPORT: &str = "export-1";

/// An export of a new book that the last run of the app left.
pub fn save_paused_export(root: &TempDir, paused_by: PauseReason) {
    let document_id = save_book(root, 1);
    let record = json!({
        "export": {
            "id": PAUSED_EXPORT, "documentId": document_id, "voiceId": "af_heart", "engineId": FAST_ENGINE, "format": "m4b", "title": "The Ferry",
            "status": "paused", "pausedBy": paused_by, "sentencesDone": 0, "sentencesTotal": SENTENCES.len(), "partsTotal": 1
        },
        "readSkipped": false,
        "createdAt": ADDED
    });
    FsExportRecordStore::new(&folders(root).library).save(&serde_json::from_value(record).unwrap()).unwrap();
}
