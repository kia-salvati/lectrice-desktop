use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::{Request, StatusCode};
use lectrice_desktop_infra::models::ModelVariant;
use serde_json::Value;

use super::*;
use crate::test_support;

const BUNDLE: &str = "some-bundle";
const FP32_FOLDER: &str = "kokoro-multi-lang-v1_0";
const INT8_FOLDER: &str = "kokoro-int8-multi-lang-v1_0";
/// The fixed sample line, not book text.
const SAMPLE_PATH: &str = "lectrice://localhost/api/voices/af_heart/sample";

async fn get(host: &EngineHost, path: &str) -> (StatusCode, Value) {
    let response = host.bridge().handle(Request::get(format!("lectrice://localhost{path}")).body(Vec::new()).unwrap()).await;
    (response.status(), serde_json::from_slice(response.body()).unwrap())
}

/// Runs the reload on a plain thread, as the app does, and counts the status changes.
fn reload(host: &Arc<EngineHost>, target: EngineTarget) -> (EngineStatus, usize) {
    let host = host.clone();
    std::thread::spawn(move || {
        let changes = AtomicUsize::new(0);
        let status = host.reload(&target, &|| {
            changes.fetch_add(1, Ordering::SeqCst);
        });
        (status, changes.load(Ordering::SeqCst))
    })
    .join()
    .unwrap()
}

fn engine_id(host: &EngineHost) -> String {
    host.services().unwrap().speech().unwrap().stats.run(&RequestContext::new("test"), ()).unwrap().engine_id
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_load_leaves_a_working_library_and_says_why() {
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, None, None);
    assert_eq!(host.status(), EngineStatus::Missing);
    let broken = EngineTarget { bundle_id: BUNDLE.into(), choice: composition::engine_choice(root.path().join("no-model"), ModelVariant::Int8) };

    let (status, changes) = reload(&host, broken);

    assert_eq!(status, EngineStatus::Failed { bundle_id: Some(BUNDLE.into()), error: ErrorName::SpeechEngineUnavailable });
    assert_eq!((host.status(), changes), (status, 2));
    assert_eq!(get(&host, "/api/health").await.1["speechEngine"], "failed");
    assert_eq!(get(&host, "/api/documents").await.0, StatusCode::OK);
}

/// Loads both real bundles in turn (skipped without them).
#[tokio::test(flavor = "multi_thread")]
async fn a_reload_swaps_in_the_other_model() {
    let (Some(fp32), Some(int8)) = (test_support::sibling_model(FP32_FOLDER, ModelVariant::Fp32), test_support::sibling_model(INT8_FOLDER, ModelVariant::Int8))
    else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, Some(&fp32), Some(FP32_FOLDER));
    assert_eq!(
        (host.status(), engine_id(&host)),
        (EngineStatus::Ready { bundle_id: Some(FP32_FOLDER.into()) }, composition::engine_id(ModelVariant::Fp32).into())
    );

    let (status, _) = reload(&host, EngineTarget { bundle_id: INT8_FOLDER.into(), choice: int8 });

    assert_eq!(status, EngineStatus::Ready { bundle_id: Some(INT8_FOLDER.into()) });
    assert_eq!(engine_id(&host), composition::engine_id(ModelVariant::Int8));
    assert_eq!(get(&host, "/api/health").await.1["speechEngine"], "ready");
    let sample = host.bridge().handle(Request::get(SAMPLE_PATH).body(Vec::new()).unwrap()).await;
    assert_eq!(sample.status(), StatusCode::OK);
    assert!(sample.body().starts_with(b"RIFF"), "the new engine speaks the sample line");
}

fn shut_down(host: &Arc<EngineHost>) {
    let host = host.clone();
    std::thread::spawn(move || host.shut_down()).join().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shut_down_core_serves_nothing_more() {
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, None, None);

    shut_down(&host);

    assert!(host.services().is_none());
    let health = host.bridge().handle(Request::get("lectrice://localhost/api/health").body(Vec::new()).unwrap()).await;
    assert_eq!(health.status(), StatusCode::NOT_FOUND);
}

/// The engine is gone once the quit's shut-down returns, even while it was speaking (skipped without the model).
#[tokio::test(flavor = "multi_thread")]
async fn shutting_down_waits_for_the_engine_to_be_let_go() {
    let Some(fp32) = test_support::sibling_model(FP32_FOLDER, ModelVariant::Fp32) else { return };
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, Some(&fp32), Some(FP32_FOLDER));
    let speech = Arc::downgrade(host.services().unwrap().speech.as_ref().unwrap());
    let speaking = tokio::spawn({
        let bridge = host.bridge();
        async move { bridge.handle(Request::get(SAMPLE_PATH).body(Vec::new()).unwrap()).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    shut_down(&host);

    assert_eq!(speech.strong_count(), 0);
    speaking.await.unwrap();
}
