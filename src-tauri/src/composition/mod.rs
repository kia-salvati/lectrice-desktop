//! THE composition root: picks the adapters (per-OS ones from [`platform`]) and wires them with
//! `lectrice_app::services::assemble`, the same wiring as the web server and the Android app.

pub mod platform;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use lectrice_api::state::AppState;
use lectrice_app::exports::ExportSettings;
use lectrice_app::services::{Adapters, Services, Settings, assemble, purge_removed_at_start};
use lectrice_app::speech::ReadAheadSettings;
use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::models::{BundleStore, DiskFreeSpace, HttpModelSource, HttpSettings, InstallerSettings, Manifest, ModelVariant, PrefsStore};
use lectrice_desktop_infra::{DesktopFolders, FfmpegLocator, FfmpegUnavailable, SwappableExporter, UnavailableExporter};
use lectrice_domain::cleaning::RuleBasedCleaner;
use lectrice_domain::{AppError, AppResult, AudioExporter, SpeechEngine, VoiceId};
use lectrice_infra::{
    CachedLibrary, FfmpegExporter, FsAudioCache, FsDocumentRepository, FsExportRecordStore, FsVoiceSampleCache, KokoroSettings, KokoroSpeechEngine,
    KokoroVariant, PdfiumTextSource, SentencexSplitter, Sha256ContentHasher, SonicTimeStretch, SystemClock, WavDecoder, WavEncoder,
};
use tracing::{info, warn};

use crate::engine_host::EngineHost;
use crate::voice_models::{StatusSink, VoiceModels, VoiceModelsDeps};

const SERVICE: &str = "composition";
/// The request id of the calls the app makes on its own while starting.
const STARTUP_REQUEST_ID: &str = "startup";
const BYTES_PER_MB: u64 = 1024 * 1024;
/// Parsed documents kept in memory (a book's `document.json` is a few hundred KB to a few MB).
const DOCUMENT_CACHE_CAPACITY: usize = 4;
const READ_AHEAD_MINUTES: u32 = 10;
const KEEP_MINUTES_PER_DOCUMENT: u32 = 60;
const AUDIO_CACHE_MAX_MB: u64 = 2048;
const UPLOAD_MAX_MB: u64 = 200;
const DEFAULT_VOICE: &str = "af_heart";
const CPU_PROVIDER: &str = "cpu";
const MIN_ENGINE_THREADS: usize = 2;
const MAX_ENGINE_THREADS: usize = 8;
/// Debug builds only: a model folder to use instead of an installed bundle (the fp32 bundle).
const DEV_MODEL_DIR_VARIABLE: &str = "LECTRICE_DEV_MODEL_DIR";
/// Android file 01 §3.4.
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(30);
/// The only identifying header the downloader sends: the product and its version.
const USER_AGENT_PRODUCT: &str = "Lectrice";

pub type Library = CachedLibrary<FsDocumentRepository>;

/// The models folder, opened before the core so the start knows which engine to load.
pub struct ModelFolder {
    pub manifest: Manifest,
    pub store: Arc<BundleStore>,
    pub prefs: PrefsStore,
}

pub fn open_model_folder(folders: &DesktopFolders) -> AppResult<ModelFolder> {
    Ok(ModelFolder { manifest: Manifest::builtin()?, store: Arc::new(BundleStore::new(&folders.models)), prefs: PrefsStore::open(&folders.models) })
}

/// The voice-model services over the HTTPS downloader and the real free space.
pub fn voice_models(model_folder: ModelFolder, engine: Arc<EngineHost>, sink: Arc<dyn StatusSink>, app_version: &str) -> AppResult<Arc<VoiceModels>> {
    let ModelFolder { manifest, store, prefs } = model_folder;
    let user_agent = format!("{USER_AGENT_PRODUCT}/{app_version}");
    let source = Arc::new(HttpModelSource::new(HttpSettings { user_agent, connect_timeout: DOWNLOAD_CONNECT_TIMEOUT, read_timeout: DOWNLOAD_READ_TIMEOUT })?);
    VoiceModels::start(VoiceModelsDeps { manifest, store, prefs, source, space: Arc::new(DiskFreeSpace), engine, sink, settings: InstallerSettings::default() })
}

/// The adapters that outlive an engine reload.
pub struct Storage {
    library: Arc<Library>,
    audio_cache: Arc<FsAudioCache>,
    pdf_source: Arc<PdfiumTextSource>,
    voice_samples: Arc<FsVoiceSampleCache>,
    export_records: Arc<FsExportRecordStore>,
    exporter: Arc<SwappableExporter>,
    ffmpeg: Arc<dyn FfmpegLocator>,
    /// Where the exporter writes (the library folder).
    export_dir: PathBuf,
    /// Why exports can't run, when ffmpeg is missing or unfit.
    export_problem: Mutex<Option<FfmpegUnavailable>>,
}

/// pdfium can be bound once per process (pdfium-render keeps the bindings in a global), so the reader is opened
/// once and handed to [`Storage::open`].
pub fn open_pdf_reader(pdfium_library: &Path) -> AppResult<Arc<PdfiumTextSource>> {
    let pdf_source = PdfiumTextSource::new(pdfium_library)?;
    info!(service = SERVICE, pdfium = %pdfium_library.display(), "PDF reader loaded");
    Ok(Arc::new(pdf_source))
}

impl Storage {
    pub fn open(folders: &DesktopFolders, pdf_source: Arc<PdfiumTextSource>, ffmpeg: Arc<dyn FfmpegLocator>) -> AppResult<Self> {
        let started = Instant::now();
        let audio_cache = FsAudioCache::open(&folders.cache, AUDIO_CACHE_MAX_MB * BYTES_PER_MB)?;
        info!(service = SERVICE, cache_max_mb = AUDIO_CACHE_MAX_MB, scan_ms = elapsed_ms(started), "Audio cache opened");
        let (exporter, export_problem) = open_exporter(&folders.library, ffmpeg.as_ref())?;
        Ok(Self {
            library: Arc::new(CachedLibrary::new(Arc::new(FsDocumentRepository::new(&folders.library)), DOCUMENT_CACHE_CAPACITY)),
            audio_cache: Arc::new(audio_cache),
            pdf_source,
            voice_samples: Arc::new(FsVoiceSampleCache::new(&folders.cache)),
            export_records: Arc::new(FsExportRecordStore::new(&folders.library)),
            exporter: Arc::new(SwappableExporter::new(exporter)),
            ffmpeg,
            export_dir: folders.library.clone(),
            export_problem: Mutex::new(export_problem),
        })
    }

    /// Why exports can't run (`None` when they can). While ffmpeg is missing or unfit it looks again ("Check again"),
    /// and once ffmpeg can make M4B files puts a working exporter in place: no restart, no engine reload.
    pub fn recheck_exporter(&self) -> Option<FfmpegUnavailable> {
        let mut problem = self.export_problem.lock().unwrap_or_else(PoisonError::into_inner);
        if problem.is_none() {
            return None;
        }
        match self.ffmpeg.locate() {
            Ok(program) => {
                info!(service = SERVICE, ffmpeg = %program.display(), "Audio exporter ready after a new check");
                self.exporter.replace(Arc::new(FfmpegExporter::new(program, &self.export_dir)));
                *problem = None;
            }
            Err(unavailable) => {
                info!(service = SERVICE, reason = %unavailable, "Audio exporter still unavailable after a new check");
                *problem = Some(unavailable);
            }
        }
        problem.clone()
    }
}

/// Which model bundle to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineChoice {
    pub model_dir: PathBuf,
    pub variant: KokoroVariant,
}

pub struct LoadedEngine {
    pub engine: Arc<dyn SpeechEngine>,
    pub load_ms: u64,
}

/// An installed bundle's folder and variant.
pub fn engine_choice(model_dir: PathBuf, variant: ModelVariant) -> EngineChoice {
    EngineChoice { model_dir, variant: kokoro_variant(variant) }
}

/// The engine id an export made with this variant carries.
pub fn engine_id(variant: ModelVariant) -> &'static str {
    kokoro_variant(variant).engine_id()
}

const fn kokoro_variant(variant: ModelVariant) -> KokoroVariant {
    match variant {
        ModelVariant::Fp32 => KokoroVariant::Fp32,
        ModelVariant::Int8 => KokoroVariant::Int8,
    }
}

/// Release builds always answer `None`: they use the installed bundle.
pub fn dev_engine_choice() -> Option<EngineChoice> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let model_dir = std::env::var_os(DEV_MODEL_DIR_VARIABLE)?;
    Some(EngineChoice { model_dir: model_dir.into(), variant: KokoroVariant::Fp32 })
}

pub fn load_engine(choice: &EngineChoice) -> AppResult<LoadedEngine> {
    let num_threads = engine_threads(std::thread::available_parallelism().map_or(MIN_ENGINE_THREADS, usize::from));
    let settings = KokoroSettings { model_dir: choice.model_dir.clone(), variant: choice.variant, num_threads, provider: CPU_PROVIDER.into() };
    let started = Instant::now();
    let engine = KokoroSpeechEngine::load(&settings)?;
    let load_ms = elapsed_ms(started);
    info!(service = SERVICE, engine_id = engine.id(), voices = engine.voices().len(), num_threads, provider = CPU_PROVIDER, load_ms, "Speech engine loaded");
    Ok(LoadedEngine { engine: Arc::new(engine), load_ms })
}

/// What happened to the chosen engine. A missing or broken model only turns speech and exports off; the library
/// still works.
pub enum EngineLoad {
    NotChosen,
    Loaded(LoadedEngine),
    Failed(AppError),
}

impl EngineLoad {
    pub fn engine(&self) -> Option<&LoadedEngine> {
        match self {
            Self::Loaded(loaded) => Some(loaded),
            _ => None,
        }
    }
}

pub fn load_chosen_engine(choice: Option<&EngineChoice>) -> EngineLoad {
    let Some(choice) = choice else {
        info!(service = SERVICE, "No voice model chosen; speech is unavailable");
        return EngineLoad::NotChosen;
    };
    match load_engine(choice) {
        Ok(loaded) => EngineLoad::Loaded(loaded),
        Err(error) => {
            warn!(service = SERVICE, variant = ?choice.variant, error = %error, "Speech engine failed to load; speech is unavailable");
            EngineLoad::Failed(error)
        }
    }
}

pub fn assemble_services(storage: &Storage, engine: Option<&LoadedEngine>) -> AppResult<Services> {
    let adapters = Adapters {
        hasher: Arc::new(Sha256ContentHasher),
        pdf_source: storage.pdf_source.clone(),
        cleaner: Arc::new(RuleBasedCleaner),
        splitter: Arc::new(SentencexSplitter),
        reader: storage.library.clone(),
        writer: storage.library.clone(),
        clock: Arc::new(SystemClock),
        speech_engine: engine.map(|loaded| loaded.engine.clone()),
        speech_engine_load_ms: engine.and_then(|loaded| u32::try_from(loaded.load_ms).ok()),
        audio_cache: storage.audio_cache.clone(),
        audio_retention: storage.audio_cache.clone(),
        audio_encoder: Arc::new(WavEncoder),
        audio_decoder: Arc::new(WavDecoder),
        voice_samples: storage.voice_samples.clone(),
        exporter: storage.exporter.clone(),
        export_records: storage.export_records.clone(),
        time_stretch: Some(Arc::new(SonicTimeStretch)),
    };
    let read_ahead = ReadAheadSettings { read_ahead_minutes: READ_AHEAD_MINUTES, keep_minutes_per_document: KEEP_MINUTES_PER_DOCUMENT };
    // Two bundles can be installed, so export file names carry the engine id.
    let export = ExportSettings { short_file_names: false, ..ExportSettings::default() };
    let settings = Settings { import_max_bytes: upload_max_bytes(), default_voice: VoiceId::new(DEFAULT_VOICE), read_ahead, export };
    assemble(adapters, settings)
}

/// What the web layer's router serves.
pub fn app_state(services: Services) -> AppState {
    AppState { services, upload_max_bytes: upload_max_bytes() }
}

/// The running core: the long-lived adapters, the services built on them and how the engine load went.
pub struct Core {
    pub storage: Storage,
    pub services: Services,
    pub engine: EngineLoad,
}

/// Creates the folders, opens the storage, loads the engine if one is chosen, purges the books whose undo window a
/// quit ended, and continues the exports a quit interrupted.
pub fn start(folders: &DesktopFolders, pdf_source: Arc<PdfiumTextSource>, ffmpeg: Arc<dyn FfmpegLocator>, engine: Option<&EngineChoice>) -> AppResult<Core> {
    let started = Instant::now();
    folders.create_all()?;
    let storage = Storage::open(folders, pdf_source, ffmpeg)?;
    let engine = load_chosen_engine(engine);
    let services = assemble_services(&storage, engine.engine())?;
    purge_removed_at_start(&services)?;
    resume_exports(&services)?;
    info!(service = SERVICE, speech = services.speech.is_some(), start_ms = elapsed_ms(started), "Core started");
    Ok(Core { storage, services, engine })
}

/// Continues what a quit or an engine switch paused.
pub fn resume_exports(services: &Services) -> AppResult<()> {
    let Some(exports) = &services.exports else { return Ok(()) };
    let active = exports.resume.run(&RequestContext::new(STARTUP_REQUEST_ID), ())?;
    info!(service = SERVICE, active = active.len(), "Interrupted exports resumed");
    Ok(())
}

/// Also removes partial files of exports a crash left behind. Without a usable ffmpeg, exports answer
/// `ExporterUnavailable` and the files of earlier exports still work.
fn open_exporter(data_dir: &Path, ffmpeg: &dyn FfmpegLocator) -> AppResult<(Arc<dyn AudioExporter>, Option<FfmpegUnavailable>)> {
    let located = ffmpeg.locate();
    // Without a usable ffmpeg the program is never run, so an empty path is fine.
    let program = located.as_ref().ok().cloned().unwrap_or_default();
    let exporter = Arc::new(FfmpegExporter::new(program.clone(), data_dir));
    let removed = exporter.remove_partial_files()?;
    match located {
        Ok(_) => {
            info!(service = SERVICE, ffmpeg = %program.display(), removed_partial_files = removed, "Audio exporter ready");
            Ok((exporter, None))
        }
        Err(unavailable) => {
            warn!(service = SERVICE, reason = %unavailable, removed_partial_files = removed, "Audio exporter unavailable; exports will fail with ExporterUnavailable");
            Ok((Arc::new(UnavailableExporter::new(exporter, unavailable.to_string())), Some(unavailable)))
        }
    }
}

fn engine_threads(logical_cpus: usize) -> u32 {
    let threads = (logical_cpus / 2).clamp(MIN_ENGINE_THREADS, MAX_ENGINE_THREADS);
    u32::try_from(threads).unwrap_or(u32::MAX)
}

fn upload_max_bytes() -> usize {
    usize::try_from(UPLOAD_MAX_MB * BYTES_PER_MB).unwrap_or(usize::MAX)
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
