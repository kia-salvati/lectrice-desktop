use std::collections::HashSet;
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use lectrice_desktop_infra::platform::helper::MemoryInfo;
use lectrice_domain::{Audio, Voice, VoiceGender, VoiceLanguage};

use super::*;

const FAST_BUNDLE: &str = "kokoro-en-v1_0-fast";
const FAST_ENGINE: &str = "kokoro-v1.0-lectrice-fast-v1";
const FULL_ENGINE: &str = "kokoro-v1.0";
const SMALL_BUNDLE: &str = "kokoro-en-v1_0-small";
const SMALL_ENGINE: &str = "kokoro-v1.0-lectrice-small-v1";
const VOICE: &str = "af_heart";
const KOKORO_FRONTEND_REVISION: &str = "test-frontend-1";
const KOKORO_SAMPLE_RATE: u32 = 24_000;

struct NamedEngine(String);

impl SpeechEngine for NamedEngine {
    fn id(&self) -> &str {
        &self.0
    }

    fn voices(&self) -> Vec<Voice> {
        vec![Voice { id: VoiceId::new(VOICE), name: "Heart".into(), language: VoiceLanguage::EnUs, gender: VoiceGender::Female }]
    }

    fn sample_rate(&self) -> u32 {
        KOKORO_SAMPLE_RATE
    }

    fn synthesize(&self, request: SpeechRequest) -> AppResult<Audio> {
        if request.voice_id.as_str() != VOICE {
            return Err(AppError::new(ErrorName::VoiceUnknown));
        }
        Ok(Audio { samples: vec![0.25; 4], sample_rate: KOKORO_SAMPLE_RATE })
    }

    fn revision(&self) -> &str {
        KOKORO_FRONTEND_REVISION
    }
}

struct FakeLender(RwLock<Option<Arc<dyn SpeechEngine>>>);

impl FakeLender {
    fn with(engine_id: &str) -> Arc<Self> {
        Arc::new(Self(RwLock::new(Some(Arc::new(NamedEngine(engine_id.into()))))))
    }

    fn switch_to(&self, engine_id: Option<&str>) {
        *self.0.write().unwrap() = engine_id.map(|id| Arc::new(NamedEngine(id.into())) as Arc<dyn SpeechEngine>);
    }
}

impl EngineLender for FakeLender {
    fn lend(&self) -> Lendable {
        self.0.read().unwrap().clone().map_or(Lendable::Nothing, Lendable::Engine)
    }
}

#[derive(Default)]
struct FakeLoader {
    installed: HashSet<String>,
    loads: AtomicUsize,
}

impl BundleEngineLoader for FakeLoader {
    fn is_installed(&self, bundle: &Bundle) -> bool {
        self.installed.contains(&bundle.id)
    }

    fn load(&self, bundle: &Bundle) -> AppResult<Arc<dyn SpeechEngine>> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        Ok(Arc::new(NamedEngine(bundle.engine_id.clone())))
    }
}

struct FixedMemory(Option<MemoryInfo>);

impl SystemMemory for FixedMemory {
    fn read(&self) -> Option<MemoryInfo> {
        self.0
    }
}

const PLENTY: MemoryInfo = MemoryInfo { total_bytes: 16 * GIB, available_bytes: 4 * GIB };

fn engines(lender: Arc<FakeLender>, installed: &[&str], memory: Option<MemoryInfo>, idle_unload: Duration) -> (HelperEngines, Arc<FakeLoader>) {
    let loader = Arc::new(FakeLoader { installed: installed.iter().map(|id| id.to_string()).collect(), ..FakeLoader::default() });
    let engines = HelperEngines::new(HelperEnginesDeps {
        lender,
        loader: loader.clone(),
        memory: Arc::new(FixedMemory(memory)),
        manifest: Manifest::builtin().unwrap(),
        traits: BundleEngineTraits { frontend_revision: KOKORO_FRONTEND_REVISION.into(), sample_rate: KOKORO_SAMPLE_RATE },
        idle_unload,
    });
    (engines, loader)
}

fn open(engines: &HelperEngines, engine_id: &str) -> Result<Arc<dyn ClipEngine>, Refusal> {
    engines.open(engine_id, KOKORO_FRONTEND_REVISION)
}

#[test]
fn the_loaded_engine_is_lent_and_looked_up_for_every_item() {
    let lender = FakeLender::with(FAST_ENGINE);
    let (engines, loader) = engines(lender.clone(), &[], Some(PLENTY), HELPER_ENGINE_IDLE);

    let clip_engine = open(&engines, FAST_ENGINE).unwrap();

    assert_eq!((clip_engine.engine_id().as_str(), clip_engine.sample_rate(), clip_engine.voices()), (FAST_ENGINE, KOKORO_SAMPLE_RATE, vec![VOICE.to_string()]));
    assert_eq!(clip_engine.synthesize("Hello.", VOICE).unwrap().len(), 4);
    assert_eq!(clip_engine.synthesize("Hello.", "xx_none").unwrap_err().name, "VoiceUnknown");
    lender.switch_to(Some(FULL_ENGINE));
    assert_eq!(clip_engine.synthesize("Hello.", VOICE).unwrap_err(), item_error(ErrorName::SpeechEngineUnavailable));
    assert_eq!(loader.loads.load(Ordering::SeqCst), 0, "no second engine for the same model");
}

#[test]
fn another_installed_model_gets_a_helper_engine_that_idles_out() {
    let (engines, loader) = engines(FakeLender::with(FULL_ENGINE), &[FAST_BUNDLE], Some(PLENTY), Duration::ZERO);

    let clip_engine = open(&engines, FAST_ENGINE).unwrap();
    open(&engines, FAST_ENGINE).unwrap();
    assert_eq!(loader.loads.load(Ordering::SeqCst), 1, "one helper engine shared by sessions");

    engines.unload_idle();
    assert!(engines.slot.lock().loaded.is_none());
    assert_eq!(clip_engine.synthesize("Hello.", VOICE).unwrap().len(), 4, "loaded again on the next item");
    assert_eq!(loader.loads.load(Ordering::SeqCst), 2);
}

#[test]
fn a_missing_model_names_the_bundle_from_the_desktops_manifest() {
    let (engines, _) = engines(FakeLender::with(FULL_ENGINE), &[], Some(PLENTY), HELPER_ENGINE_IDLE);

    assert_eq!(open(&engines, FAST_ENGINE).err(), Some(Refusal::ModelMissing { bundle_id: FAST_BUNDLE.into() }));
}

#[test]
fn an_unknown_model_or_revision_is_a_version_mismatch() {
    let (engines, _) = engines(FakeLender::with(FAST_ENGINE), &[], Some(PLENTY), HELPER_ENGINE_IDLE);
    let ours = Some(Refusal::RevisionMismatch { revision: KOKORO_FRONTEND_REVISION.into() });

    assert_eq!(engines.open(FAST_ENGINE, "sherpa-onnx-9.9.9/kokoro-7").err(), ours);
    assert_eq!(open(&engines, "../../etc/passwd").err(), ours, "never a path or a URL");
}

#[test]
fn a_second_engine_needs_enough_memory() {
    for memory in [None, Some(MemoryInfo { total_bytes: 7 * GIB, available_bytes: 4 * GIB }), Some(MemoryInfo { total_bytes: 16 * GIB, available_bytes: GIB })]
    {
        let (engines, loader) = engines(FakeLender::with(FULL_ENGINE), &[FAST_BUNDLE], memory, HELPER_ENGINE_IDLE);

        assert_eq!(open(&engines, FAST_ENGINE).err(), Some(Refusal::Busy), "{memory:?}");
        assert_eq!(loader.loads.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn a_busy_helper_engine_isnt_swapped_for_another_phone() {
    let (engines, _) = engines(FakeLender::with(FULL_ENGINE), &[FAST_BUNDLE, SMALL_BUNDLE], Some(PLENTY), HELPER_ENGINE_IDLE);
    open(&engines, FAST_ENGINE).unwrap();

    assert_eq!(open(&engines, SMALL_ENGINE).err(), Some(Refusal::Busy));
}

/// Loads engines whose voice is lost from the first sentence on.
struct LostVoices(AtomicUsize);

struct LostVoice(String);

impl SpeechEngine for LostVoice {
    fn id(&self) -> &str {
        &self.0
    }

    fn voices(&self) -> Vec<Voice> {
        Vec::new()
    }

    fn sample_rate(&self) -> u32 {
        KOKORO_SAMPLE_RATE
    }

    fn synthesize(&self, _request: SpeechRequest) -> AppResult<Audio> {
        Err(AppError::new(ErrorName::SpeechEngineUnavailable))
    }

    fn revision(&self) -> &str {
        KOKORO_FRONTEND_REVISION
    }
}

impl BundleEngineLoader for LostVoices {
    fn is_installed(&self, _bundle: &Bundle) -> bool {
        true
    }

    fn load(&self, bundle: &Bundle) -> AppResult<Arc<dyn SpeechEngine>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Arc::new(LostVoice(bundle.engine_id.clone())))
    }
}

#[test]
fn a_helper_engine_that_lost_its_voice_leaves_the_phones_to_speak_themselves() {
    let loader = Arc::new(LostVoices(AtomicUsize::new(0)));
    let engines = HelperEngines::new(HelperEnginesDeps {
        lender: FakeLender::with(FULL_ENGINE),
        loader: loader.clone(),
        memory: Arc::new(FixedMemory(Some(PLENTY))),
        manifest: Manifest::builtin().unwrap(),
        traits: BundleEngineTraits { frontend_revision: KOKORO_FRONTEND_REVISION.into(), sample_rate: KOKORO_SAMPLE_RATE },
        idle_unload: HELPER_ENGINE_IDLE,
    });
    let clip_engine = open(&engines, FAST_ENGINE).unwrap();

    assert_eq!(clip_engine.synthesize("Hello.", VOICE).unwrap_err(), item_error(ErrorName::HelperBusy));

    assert!(engines.slot.lock().loaded.is_none(), "its memory is free");
    assert_eq!(clip_engine.synthesize("Hello.", VOICE).unwrap_err(), item_error(ErrorName::SpeechEngineUnavailable));
    assert_eq!(open(&engines, FAST_ENGINE).err(), Some(Refusal::Busy));
    assert_eq!(loader.0.load(Ordering::SeqCst), 1, "not tried again for a while");
}

#[test]
fn offers_list_the_manifests_models_with_what_is_installed() {
    let (engines, _) = engines(FakeLender::with(FULL_ENGINE), &[FAST_BUNDLE], Some(PLENTY), HELPER_ENGINE_IDLE);

    let offers = engines.offers();

    assert!(offers.iter().any(|offer| offer.engine_id == FAST_ENGINE && offer.installed));
    assert!(offers.iter().any(|offer| offer.engine_id == SMALL_ENGINE && !offer.installed));
    assert!(
        offers.iter().all(|offer| offer.revision == KOKORO_FRONTEND_REVISION && offer.engine_id != "kokoro-v1.0-int8"),
        "the retired bundle only when installed"
    );
}
