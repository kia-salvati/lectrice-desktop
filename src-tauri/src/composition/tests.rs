use std::sync::atomic::{AtomicBool, Ordering};

use axum::body::Body;
use axum::http::{HeaderValue, Request, StatusCode};
use http_body_util::BodyExt;
use lectrice_desktop_infra::FfmpegProblem;
use lectrice_domain::ErrorName;
use tower::ServiceExt;

use super::*;
use crate::test_support::{self, FakeMemory, NoFfmpeg, ORIGIN};

const HEALTH_PATH: &str = "/api/health";
/// The fp32 bundle in the main repo checkout next to this one.
const SIBLING_MODEL_FOLDER: &str = "kokoro-multi-lang-v1_0";
const SIBLING_BUNDLE: &str = "kokoro-en-v1_0-fp32";

fn sibling_model() -> Option<EngineChoice> {
    test_support::sibling_model(SIBLING_MODEL_FOLDER, SIBLING_BUNDLE)
}

/// Their cached clips and exports were saved under the core's ids before bundles named their own.
#[test]
fn the_official_bundles_keep_the_core_engine_ids() {
    let manifest = Manifest::builtin().unwrap();

    for (id, variant) in [("kokoro-en-v1_0-fp32", KokoroVariant::Fp32), ("kokoro-en-v1_0-int8", KokoroVariant::Int8)] {
        let choice = engine_choice(PathBuf::new(), manifest.bundle(id).unwrap());
        assert_eq!((choice.variant, choice.engine_id.as_str()), (variant, variant.engine_id()), "{id}");
    }
}

#[test]
fn our_bundles_load_the_int8_slot_under_their_own_engine_ids() {
    let manifest = Manifest::builtin().unwrap();

    for (id, engine_id) in [("kokoro-en-v1_0-fast", "kokoro-v1.0-lectrice-fast-v1"), ("kokoro-en-v1_0-small", "kokoro-v1.0-lectrice-small-v1")] {
        let choice = engine_choice(PathBuf::new(), manifest.bundle(id).unwrap());
        assert_eq!((choice.variant, choice.engine_id.as_str()), (KokoroVariant::Int8, engine_id), "{id}");
    }
}

async fn health(services: Services) -> serde_json::Value {
    let router = lectrice_api::app::build_app(app_state(services, RunningRequests::default()), HeaderValue::from_static(ORIGIN));
    let response = router.oneshot(Request::get(HEALTH_PATH).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

#[tokio::test]
async fn starts_without_an_engine_and_the_router_says_so() {
    let root = tempfile::tempdir().unwrap();
    let folders = test_support::folders(&root);

    let core = test_support::start(&root, NoFfmpeg, None).unwrap();

    for folder in [&folders.library, &folders.models, &folders.cache, &folders.logs] {
        assert!(folder.is_dir(), "{} missing", folder.display());
    }
    assert!(core.services.speech.is_none() && core.services.exports.is_none());
    assert_eq!(health(core.services).await["speechEngine"], "failed");
}

#[test]
fn a_model_that_fails_to_load_only_turns_speech_off() {
    let root = tempfile::tempdir().unwrap();
    let broken = EngineChoice {
        model_dir: root.path().join("no-model"),
        variant: KokoroVariant::Fp32,
        engine_id: KokoroVariant::Fp32.engine_id().into(),
        memory: engine_memory(ModelVariant::Fp32),
    };

    let core = test_support::start(&root, NoFfmpeg, Some(&broken)).unwrap();

    assert!(core.services.speech.is_none());
    assert!(matches!(&core.engine, EngineLoad::Failed(failure) if failure.shortage.is_none() && failure.error.primary() == ErrorName::SpeechEngineUnavailable));
}

/// Loading it anyway would end the app: the OS kills it, or sherpa-onnx aborts when an allocation fails.
#[test]
fn a_model_that_needs_more_memory_than_is_left_is_not_loaded() {
    let root = tempfile::tempdir().unwrap();
    let manifest = Manifest::builtin().unwrap();
    let choice = engine_choice(root.path().join("no-model"), manifest.bundle("kokoro-en-v1_0-fast").unwrap());
    let needed_bytes = choice.memory.needed_bytes;
    let memory = Arc::new(FakeMemory((needed_bytes - 1).into()));

    let core = test_support::start_with(&root, NoFfmpeg, memory, Some(&choice)).unwrap();

    let EngineLoad::Failed(failure) = &core.engine else { panic!("loaded") };
    assert_eq!(failure.shortage, Some(MemoryShortage { needed_bytes, available_bytes: needed_bytes - 1 }));
    assert!(core.services.speech.is_none());
}

#[test]
fn missing_ffmpeg_makes_exports_unavailable_with_the_reason() {
    let root = tempfile::tempdir().unwrap();

    let core = test_support::start(&root, NoFfmpeg, None).unwrap();

    let error = core.storage.exporter.check_available().unwrap_err();
    assert_eq!(error.primary(), ErrorName::ExporterUnavailable);
    assert!(error.detail().is_some_and(|detail| detail.contains("ffmpeg is missing")));
    assert_eq!(core.storage.exporter.parts_bytes().unwrap(), 0);
}

/// Finds its program only once `installed` is set, like an ffmpeg installed while the app runs.
struct InstalledLater {
    installed: AtomicBool,
}

impl FfmpegLocator for InstalledLater {
    fn locate(&self) -> Result<PathBuf, FfmpegUnavailable> {
        // `true -version` succeeds, which is all the exporter's own check asks.
        if self.installed.load(Ordering::SeqCst) { Ok(PathBuf::from(TRUE_PROGRAM)) } else { NoFfmpeg.locate() }
    }
}

const TRUE_PROGRAM: &str = "/usr/bin/true";

#[test]
fn check_again_puts_a_working_exporter_in_place_once_ffmpeg_is_there() {
    let root = tempfile::tempdir().unwrap();
    let locator = Arc::new(InstalledLater { installed: AtomicBool::new(false) });
    let core = start(&test_support::folders(&root), test_support::pdf_reader(), locator.clone(), FakeMemory::plenty(), None).unwrap();
    assert!(core.storage.recheck_exporter().is_some_and(|unavailable| unavailable.problem == FfmpegProblem::NotFound));

    locator.installed.store(true, Ordering::SeqCst);

    assert_eq!(core.storage.recheck_exporter(), None);
    assert_eq!(core.storage.recheck_exporter(), None, "stays available");
    core.storage.exporter.check_available().unwrap();
}

#[tokio::test]
async fn the_real_model_and_the_system_ffmpeg_give_speech_and_exports() {
    let Some(model) = sibling_model() else { return };
    let root = tempfile::tempdir().unwrap();

    let core = test_support::start(&root, platform::ffmpeg_locator(root.path()), Some(&model)).unwrap();

    let voices = core.services.speech().unwrap().list_voices.run(&RequestContext::new("test"), ()).unwrap();
    assert!(voices.voices.iter().any(|voice| voice.id.as_str() == DEFAULT_VOICE));
    assert!(core.services.exports.is_some());
    assert_eq!(health(core.services).await["speechEngine"], "ready");
}

#[test]
fn engine_threads_are_half_the_cpus_within_limits() {
    assert_eq!(engine_threads(1), 2);
    assert_eq!(engine_threads(12), 6);
    assert_eq!(engine_threads(32), 8);
}
