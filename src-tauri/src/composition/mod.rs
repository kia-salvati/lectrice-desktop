//! THE composition root: picks the adapters (per-OS ones from [`platform`]) and wires them with
//! `lectrice_app::services::assemble`, the same wiring as the web server and the Android app.

#[cfg(target_os = "linux")]
mod gtk_look;
pub mod platform;
mod voice;
mod worker_build;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use lectrice_api::running::RunningRequests;
use lectrice_api::state::AppState;
use lectrice_app::documents::Openings;
use lectrice_app::exports::{ExportSettings, PauseAudioExportArgs};
use lectrice_app::services::{Adapters, Services, Settings, SpeechOptions, assemble_with, delete_unfinished_at_start, purge_removed_at_start};
use lectrice_app::speech::ReadAheadSettings;
use lectrice_app::{RequestContext, UseCase};
use lectrice_desktop_infra::fs_util::{BYTES_PER_MB, elapsed_ms};
use lectrice_desktop_infra::link::{FsIdentityStore, FsPeerStore, HelperSettingsStore};
use lectrice_desktop_infra::models::{
    Bundle, BundleStore, DiskFreeSpace, HttpModelSource, HttpSettings, InstallerSettings, Manifest, ModelVariant, PrefsStore,
};
use lectrice_desktop_infra::platform::helper::clean_computer_name;
use lectrice_desktop_infra::platform::notice::NoticePressed;
use lectrice_desktop_infra::platform::power::AwakeReason;
use lectrice_desktop_infra::voice::VoiceTrouble;
use lectrice_desktop_infra::{BlamingPdfReader, CpuGateTurns, DesktopFolders, FfmpegLocator, FfmpegUnavailable, SwappableExporter, UnavailableExporter};
use lectrice_domain::cleaning::RuleBasedCleaner;
use lectrice_domain::{AppResult, AudioExporter, ExportId, ExportRecordStore, MemoryProbe, PauseReason, PdfPageSource, SpeechEngine, VoiceId};
use lectrice_infra::pdf::worker::{PROGRAM_NAME, WorkerBudget, WorkerProgram};
use lectrice_infra::{
    CachedLibrary, FfmpegExporter, FsAudioCache, FsCorrectionStore, FsDocumentRepository, FsExportRecordStore, FsVoiceSampleCache, FsWaitingPlaces,
    IsolatedPdfReader, KokoroVariant, PdfLimits, PdfReader, PdfiumTextSource, SentencexSplitter, Sha256ContentHasher, SonicTimeStretch, SystemClock,
    WavDecoder, WavEncoder, kokoro_facts,
};
use lectrice_link::server::CpuGate;
use tracing::{info, warn};

use self::platform::DesktopServices;
pub use self::voice::{EngineFailure, LoadedEngine, VoiceLoader};
use self::worker_build::SameBuildWorker;
use crate::engine_host::{EngineHost, EngineSwitchObserver, Lendable};
use crate::export_watch::{AwakeSink, ExportChanges, ExportWatch, ExportWatchDeps, WatchedExportRecords, WindowFocus};
use crate::interrupted_exports::InterruptedExports;
use crate::keep_awake::POWER_CHECK;
use crate::phone_helper::{
    self, BundleEngineLoader, BundleEngineTraits, EngineLender, HELPER_ENGINE_IDLE, HelperEngines, HelperEnginesDeps, HelperTimings, PhoneHelper,
    PhoneHelperDeps, PhoneModelDownloads,
};
use crate::voice_models::{StatusSink, VoiceModels, VoiceModelsDeps};

const SERVICE: &str = "composition";
/// The request id of the calls the app makes on its own while starting.
const STARTUP_REQUEST_ID: &str = "startup";
/// Parsed documents kept in memory (a book's `document.json` is a few hundred KB to a few MB).
const DOCUMENT_CACHE_CAPACITY: usize = 4;
const READ_AHEAD_MINUTES: u32 = 10;
const KEEP_MINUTES_PER_DOCUMENT: u32 = 60;
const AUDIO_CACHE_MAX_MB: u64 = 2048;
const UPLOAD_MAX_MB: u64 = 200;
const DEFAULT_VOICE: &str = "af_heart";
/// Debug builds only: a model folder to use instead of an installed bundle (the fp32 bundle).
const DEV_MODEL_DIR_VARIABLE: &str = "LECTRICE_DEV_MODEL_DIR";
/// The same download timeouts as the Android app. A connection that brings nothing for the read timeout is given up: a
/// new one goes on from the same byte, so a short wait costs little.
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// The only identifying header the downloader sends: the product and its version.
const USER_AGENT_PRODUCT: &str = "Lectrice";
/// What phones see when the OS host name is empty or unusable.
const DEFAULT_COMPUTER_NAME: &str = "Lectrice computer";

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
    VoiceModels::start(VoiceModelsDeps {
        manifest,
        store,
        prefs,
        source,
        space: Arc::new(DiskFreeSpace),
        engine,
        sink,
        settings: InstallerSettings::default(),
        voice_count: kokoro_facts::VOICE_COUNT,
    })
}

/// The voice models phones can use.
pub struct HelperModels {
    pub models: Arc<VoiceModels>,
    pub store: Arc<BundleStore>,
    pub manifest: Manifest,
}

/// The phone helper over the desktop's engine host, its installed bundles and the OS adapters. It lends the loaded
/// engine, shares its CPU gate, and is told before a model switch.
pub fn phone_helper(
    folders: &DesktopFolders,
    engine: Arc<EngineHost>,
    HelperModels { models, store, manifest }: HelperModels,
    sink: Arc<dyn phone_helper::StatusSink>,
    desktop: &DesktopServices,
    app_version: &str,
) -> AppResult<Arc<PhoneHelper>> {
    let engines = HelperEngines::new(HelperEnginesDeps {
        lender: engine.clone(),
        loader: Arc::new(InstalledBundles { store, voices: engine.storage().voices().clone() }),
        memory: platform::system_memory(),
        manifest: manifest.clone(),
        traits: BundleEngineTraits { frontend_revision: kokoro_facts::REVISION.into(), sample_rate: kokoro_facts::SAMPLE_RATE },
        idle_unload: HELPER_ENGINE_IDLE,
    });
    let default_computer_name =
        lectrice_desktop_infra::platform::host_name().as_deref().and_then(clean_computer_name).unwrap_or_else(|| DEFAULT_COMPUTER_NAME.to_string());
    let helper = PhoneHelper::start(PhoneHelperDeps {
        settings: HelperSettingsStore::open(&folders.link),
        peers: Arc::new(FsPeerStore::open(&folders.link, Arc::new(SystemClock))),
        identity: FsIdentityStore::new(&folders.link),
        engines: Arc::new(engines),
        gate: engine.storage().cpu_gate().clone(),
        platform: platform::helper_platform(desktop),
        manifest,
        downloads: models,
        sink,
        app_version: app_version.to_string(),
        default_computer_name,
        timings: HelperTimings::default(),
        allow_loopback: false,
    })?;
    let observer: Weak<dyn EngineSwitchObserver> = Arc::downgrade(&helper) as Weak<PhoneHelper>;
    engine.set_switch_observer(observer);
    Ok(helper)
}

/// Keeps the computer awake for exports and tells about the ones that end. `pressed`: a notice was pressed.
pub fn export_watch(
    engine: Arc<EngineHost>,
    window: Arc<dyn WindowFocus>,
    sink: Arc<dyn AwakeSink>,
    pressed: NoticePressed,
    desktop: &DesktopServices,
    app_id: &str,
) -> AppResult<Arc<ExportWatch>> {
    let changes = engine.storage().export_changes().clone();
    ExportWatch::start(ExportWatchDeps {
        exports: engine,
        changes,
        hold: desktop.powered_hold(AwakeReason::Export),
        notifier: desktop.notifier(app_id, pressed),
        window,
        sink,
        power_check: POWER_CHECK,
    })
}

impl EngineLender for EngineHost {
    fn lend(&self) -> Lendable {
        EngineHost::lend(self)
    }
}

impl PhoneModelDownloads for VoiceModels {
    fn download(&self, bundle_id: &str) -> AppResult<()> {
        VoiceModels::download(self, bundle_id)
    }
}

/// The installed bundles a phone's model can be loaded from.
struct InstalledBundles {
    store: Arc<BundleStore>,
    voices: Arc<VoiceLoader>,
}

impl BundleEngineLoader for InstalledBundles {
    fn is_installed(&self, bundle: &Bundle) -> bool {
        self.store.installed(bundle).is_some()
    }

    fn load(&self, bundle: &Bundle) -> AppResult<Arc<dyn SpeechEngine>> {
        // Nobody listens for a loss: the phone speaks itself then, and the slot notices by the failed sentence.
        let loaded = self.voices.load(&engine_choice(self.store.bundle_dir(&bundle.id), bundle));
        loaded.map(|loaded| loaded.engine).map_err(|failure| failure.error())
    }
}

/// The adapters that outlive an engine reload.
pub struct Storage {
    library: Arc<Library>,
    openings: Arc<Openings>,
    /// The page's requests it may cancel.
    running: RunningRequests,
    audio_cache: Arc<FsAudioCache>,
    pdf: PdfAccess,
    voice_samples: Arc<FsVoiceSampleCache>,
    export_records: Arc<dyn ExportRecordStore>,
    export_changes: Arc<ExportChanges>,
    waiting_places: Arc<FsWaitingPlaces>,
    /// "Words from Lectrice". One for the whole run, as it reads its file only once.
    corrections: Arc<FsCorrectionStore>,
    exporter: Arc<SwappableExporter>,
    ffmpeg: Arc<dyn FfmpegLocator>,
    /// Where the exporter writes (the library folder).
    export_dir: PathBuf,
    /// Why exports can't run, when ffmpeg is missing or unfit.
    export_problem: Mutex<Option<FfmpegUnavailable>>,
    /// One synthesis at a time on the computer: every engine the desktop loads and the phones' items share it.
    cpu_gate: Arc<CpuGate>,
    voices: Arc<VoiceLoader>,
    interrupted_exports: Mutex<InterruptedExports>,
}

/// Where the app reads PDFs (main repo `docs/2026-12-21-pdf-process-spec.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfReaderChoice {
    /// The worker program beside the app, with memory and time limits: a PDF that exhausts PDFium can't take the app
    /// down.
    Worker,
    InProcess,
}

/// What the app ships with. `InProcess` (and no worker in the bundles) is the build without the separate process.
pub const PDF_READER: PdfReaderChoice = PdfReaderChoice::Worker;

/// What reads the PDFs, and what draws their pages.
#[derive(Clone)]
pub struct PdfAccess {
    pub reader: Arc<dyn PdfReader>,
    /// `None` when PDFs are read in the app: a page is only drawn in the worker.
    pub pages: Option<Arc<dyn PdfPageSource>>,
}

/// The reader `choice` names, opened once and handed to [`Storage::open`]. In process, pdfium can be bound only once
/// (pdfium-render keeps the bindings in a global). A missing worker program is logged here and named on the first
/// import (`PdfReaderMissing`); the app still starts. `memory` sizes each worker's budget.
pub fn open_pdf_reader(choice: PdfReaderChoice, pdfium_library: &Path, memory: Arc<dyn MemoryProbe>) -> AppResult<PdfAccess> {
    match choice {
        PdfReaderChoice::InProcess => {
            let pdf_source = PdfiumTextSource::new(pdfium_library)?;
            info!(service = SERVICE, pdfium = %pdfium_library.display(), "PDF reader loaded in the app");
            Ok(PdfAccess { reader: Arc::new(pdf_source), pages: None })
        }
        PdfReaderChoice::Worker => {
            let program = WorkerProgram::beside_current_exe(PROGRAM_NAME)?;
            if program.is_file() {
                info!(service = SERVICE, worker = %program.display(), "PDFs are read in the worker program");
            } else {
                warn!(service = SERVICE, worker = %program.display(), "the PDF worker program is missing; imports will fail");
            }
            let launcher = SameBuildWorker::new(WorkerProgram::new(&program, pdfium_library, WorkerBudget::DESKTOP, memory));
            let reader = Arc::new(BlamingPdfReader::new(IsolatedPdfReader::new(Arc::new(launcher), PdfLimits::DEFAULT)));
            Ok(PdfAccess { reader: reader.clone(), pages: Some(reader) })
        }
    }
}

impl Storage {
    pub fn open(folders: &DesktopFolders, pdf: PdfAccess, ffmpeg: Arc<dyn FfmpegLocator>, voices: Arc<VoiceLoader>) -> AppResult<Self> {
        let started = Instant::now();
        let audio_cache = FsAudioCache::open(&folders.cache, AUDIO_CACHE_MAX_MB * BYTES_PER_MB)?;
        info!(service = SERVICE, cache_max_mb = AUDIO_CACHE_MAX_MB, scan_ms = elapsed_ms(started), "Audio cache opened");
        let (exporter, export_problem) = open_exporter(&folders.library, ffmpeg.as_ref())?;
        let export_changes = Arc::<ExportChanges>::default();
        Ok(Self {
            library: Arc::new(CachedLibrary::new(Arc::new(FsDocumentRepository::new(&folders.library)), DOCUMENT_CACHE_CAPACITY)),
            openings: Arc::default(),
            running: RunningRequests::default(),
            audio_cache: Arc::new(audio_cache),
            pdf,
            voice_samples: Arc::new(FsVoiceSampleCache::new(&folders.cache)),
            export_records: Arc::new(WatchedExportRecords::new(FsExportRecordStore::new(&folders.library), export_changes.clone())),
            export_changes,
            waiting_places: Arc::new(FsWaitingPlaces::new(&folders.library)),
            corrections: Arc::new(FsCorrectionStore::new(&folders.library)),
            exporter: Arc::new(SwappableExporter::new(exporter)),
            ffmpeg,
            export_dir: folders.library.clone(),
            export_problem: Mutex::new(export_problem),
            cpu_gate: Arc::new(CpuGate::new()),
            voices,
            interrupted_exports: Mutex::default(),
        })
    }

    pub fn voices(&self) -> &Arc<VoiceLoader> {
        &self.voices
    }

    /// The voice was lost while this export was made.
    pub fn export_interrupted(&self, id: ExportId, sentences_done: u32) {
        self.interrupted_exports.lock().unwrap_or_else(PoisonError::into_inner).note(id, sentences_done);
    }

    pub fn openings(&self) -> &Openings {
        &self.openings
    }

    pub fn running(&self) -> RunningRequests {
        self.running.clone()
    }

    pub fn export_changes(&self) -> &Arc<ExportChanges> {
        &self.export_changes
    }

    pub fn cpu_gate(&self) -> &Arc<CpuGate> {
        &self.cpu_gate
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineChoice {
    pub model_dir: PathBuf,
    /// Which model file the core's Kokoro adapter loads.
    pub variant: KokoroVariant,
    /// What the loaded engine reports: the bundle's own id.
    pub engine_id: String,
    pub memory: EngineMemory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineMemory {
    /// To load the engine and speak with it.
    pub needed_bytes: u64,
    /// What comes back at least when it is let go.
    pub held_bytes: u64,
}

/// The engine wasn't loaded: without enough memory the system or the speech library would end what loads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryShortage {
    pub needed_bytes: u64,
    /// With what the engine in use would give back.
    pub available_bytes: u64,
}

/// An installed bundle's folder, model file and engine id.
pub fn engine_choice(model_dir: PathBuf, bundle: &Bundle) -> EngineChoice {
    EngineChoice { model_dir, variant: kokoro_variant(bundle.variant), engine_id: bundle.engine_id.clone(), memory: engine_memory(bundle.variant) }
}

/// Measured 2026-12-20 (`docs/progress/fix-model-download-2.md`): the peak while speaking a 10 s sentence was 474 MB for
/// Fast, 486 MB for Small and 637 MB for Full quality, loaded and idle 245 and 400 MB. Longer sentences take more.
const fn engine_memory(variant: ModelVariant) -> EngineMemory {
    match variant {
        ModelVariant::Fast | ModelVariant::Small => EngineMemory { needed_bytes: 650_000_000, held_bytes: 240_000_000 },
        // Int8 is not measured.
        ModelVariant::Int8 => EngineMemory { needed_bytes: 850_000_000, held_bytes: 240_000_000 },
        ModelVariant::Fp32 => EngineMemory { needed_bytes: 850_000_000, held_bytes: 400_000_000 },
    }
}

/// Every bundle but the official fp32 one names its model `model.int8.onnx`.
const fn kokoro_variant(variant: ModelVariant) -> KokoroVariant {
    match variant {
        ModelVariant::Fp32 => KokoroVariant::Fp32,
        ModelVariant::Fast | ModelVariant::Small | ModelVariant::Int8 => KokoroVariant::Int8,
    }
}

/// Release builds always answer `None`: they use the installed bundle.
pub fn dev_engine_choice() -> Option<EngineChoice> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let model_dir = std::env::var_os(DEV_MODEL_DIR_VARIABLE)?;
    let variant = KokoroVariant::Fp32;
    Some(EngineChoice { model_dir: model_dir.into(), variant, engine_id: variant.engine_id().into(), memory: engine_memory(ModelVariant::Fp32) })
}

/// What happened to the chosen engine. A missing or broken model only turns speech and exports off; the library
/// still works.
pub enum EngineLoad {
    NotChosen,
    Loaded(LoadedEngine),
    Failed(EngineFailure),
}

impl EngineLoad {
    pub fn engine(&self) -> Option<&LoadedEngine> {
        match self {
            Self::Loaded(loaded) => Some(loaded),
            _ => None,
        }
    }
}

/// [`load_engine_unchecked`] when there is memory for it.
pub fn load_chosen_engine(voices: &VoiceLoader, choice: Option<&EngineChoice>) -> EngineLoad {
    let Some(choice) = choice else {
        info!(service = SERVICE, "No voice model chosen; speech is unavailable");
        return EngineLoad::NotChosen;
    };
    if let Err(shortage) = voices.check_memory(choice, 0) {
        warn!(service = SERVICE, engine_id = choice.engine_id, shortage = ?shortage, "Not enough memory for the speech engine; speech is unavailable");
        return EngineLoad::Failed(EngineFailure { trouble: VoiceTrouble::Memory, shortage: Some(shortage) });
    }
    load_engine_unchecked(voices, choice)
}

pub fn load_engine_unchecked(voices: &VoiceLoader, choice: &EngineChoice) -> EngineLoad {
    match voices.load(choice) {
        Ok(loaded) => EngineLoad::Loaded(loaded),
        Err(failure) => {
            warn!(service = SERVICE, variant = ?choice.variant, trouble = ?failure.trouble, "Speech engine failed to load; speech is unavailable");
            EngineLoad::Failed(failure)
        }
    }
}

pub fn assemble_services(storage: &Storage, engine: Option<&LoadedEngine>) -> AppResult<Services> {
    let adapters = Adapters {
        hasher: Arc::new(Sha256ContentHasher),
        pdf_source: storage.pdf.reader.clone(),
        figure_source: storage.pdf.reader.clone(),
        page_source: storage.pdf.pages.clone(),
        cleaner: Arc::new(RuleBasedCleaner),
        splitter: Arc::new(SentencexSplitter),
        reader: storage.library.clone(),
        writer: storage.library.clone(),
        openings: storage.openings.clone(),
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
        waiting_places: storage.waiting_places.clone(),
        corrections: storage.corrections.clone(),
        time_stretch: Some(Arc::new(SonicTimeStretch)),
    };
    let read_ahead = ReadAheadSettings { read_ahead_minutes: READ_AHEAD_MINUTES, keep_minutes_per_document: KEEP_MINUTES_PER_DOCUMENT };
    // Two bundles can be installed, so export file names carry the engine id.
    let export = ExportSettings { short_file_names: false, ..ExportSettings::default() };
    let settings = Settings { import_max_bytes: upload_max_bytes(), default_voice: VoiceId::new(DEFAULT_VOICE), read_ahead, export };
    let options = SpeechOptions { gate: Some(Arc::new(CpuGateTurns::new(storage.cpu_gate.clone()))), ..SpeechOptions::default() };
    assemble_with(adapters, settings, options)
}

/// What the web layer's router serves.
pub fn app_state(services: Services, running: RunningRequests) -> AppState {
    AppState { services, upload_max_bytes: upload_max_bytes(), running }
}

/// The running core: the long-lived adapters, the services built on them and how the engine load went.
pub struct Core {
    pub storage: Storage,
    pub services: Services,
    pub engine: EngineLoad,
}

/// Opens the storage in the (created) folders, loads the engine if one is chosen, and purges the books whose undo window
/// a quit ended. The exports a quit interrupted wait for [`resume_exports_at_start`].
pub fn start(
    folders: &DesktopFolders,
    pdf: PdfAccess,
    ffmpeg: Arc<dyn FfmpegLocator>,
    voices: Arc<VoiceLoader>,
    engine: Option<&EngineChoice>,
) -> AppResult<Core> {
    let started = Instant::now();
    let storage = Storage::open(folders, pdf, ffmpeg, voices)?;
    let engine = load_chosen_engine(storage.voices(), engine);
    let services = assemble_services(&storage, engine.engine())?;
    purge_removed_at_start(&services)?;
    // Only one Lectrice runs (single instance), so nothing is being imported now.
    delete_unfinished_at_start(&services, Duration::ZERO);
    info!(service = SERVICE, speech = services.speech.is_some(), start_ms = elapsed_ms(started), "Core started");
    Ok(Core { storage, services, engine })
}

/// To be called once whoever uses the engine learns when it loses its voice.
pub fn resume_exports_at_start(storage: &Storage, services: &Services) -> AppResult<()> {
    storage.interrupted_exports.lock().unwrap_or_else(PoisonError::into_inner).note_from_last_run(services);
    resume_exports(storage, services)
}

/// Continues what a quit, an engine switch or a lost voice paused, but nothing that lost the voice twice at the same place.
pub fn resume_exports(storage: &Storage, services: &Services) -> AppResult<()> {
    let Some(exports) = &services.exports else { return Ok(()) };
    let stuck = storage.interrupted_exports.lock().unwrap_or_else(PoisonError::into_inner).take_stuck();
    for id in stuck {
        exports.pause.run(&RequestContext::new(STARTUP_REQUEST_ID), PauseAudioExportArgs { id, reason: PauseReason::User })?;
    }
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

pub fn upload_max_bytes() -> usize {
    usize::try_from(UPLOAD_MAX_MB * BYTES_PER_MB).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
