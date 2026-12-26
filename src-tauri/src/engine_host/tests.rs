use std::sync::atomic::{AtomicUsize, Ordering};

use axum::http::{Request, StatusCode};
use lectrice_desktop_infra::FfmpegLocator;
use lectrice_desktop_infra::models::Manifest;
use lectrice_desktop_infra::voice::VoiceProgram;
use lectrice_domain::{Block, BlockKind, Document, DocumentId, DocumentMeta, DocumentWriter, ExportRecordStore, Sentence, SentenceId};
use lectrice_infra::{FsDocumentRepository, FsExportRecordStore};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::composition::VoiceLoader;
use crate::test_support;

const BUNDLE: &str = "some-bundle";
const FP32_FOLDER: &str = "kokoro-multi-lang-v1_0";
const FAST_FOLDER: &str = "kokoro-lectrice-q8-multi-lang-v1_0";
const FP32_BUNDLE: &str = "kokoro-en-v1_0-fp32";
const FAST_BUNDLE: &str = "kokoro-en-v1_0-fast";
const FP32_ENGINE: &str = "kokoro-v1.0";
const FAST_ENGINE: &str = "kokoro-v1.0-lectrice-fast-v1";
/// The fixed sample line, not book text.
const SAMPLE_PATH: &str = "lectrice://localhost/api/voices/af_heart/sample";

async fn get(host: &EngineHost, path: &str) -> (StatusCode, Value) {
    let response = host.bridge().handle(Request::get(format!("lectrice://localhost{path}")).body(Vec::new()).unwrap()).await;
    (response.status(), serde_json::from_slice(response.body()).unwrap())
}

/// Runs the reload on a plain thread, as the app does, and counts the status changes.
fn reload(host: &Arc<EngineHost>, target: EngineTarget) -> (EngineStatus, usize) {
    let (reloaded, changes) = switch(host, target, None);
    assert_eq!(reloaded.failed_switch, None);
    (reloaded.status, changes)
}

fn switch(host: &Arc<EngineHost>, target: EngineTarget, in_use: Option<EngineTarget>) -> (Reloaded, usize) {
    let host = host.clone();
    std::thread::spawn(move || {
        let changes = AtomicUsize::new(0);
        let reloaded = host.reload(&target, in_use.as_ref(), &|| {
            changes.fetch_add(1, Ordering::SeqCst);
        });
        (reloaded, changes.load(Ordering::SeqCst))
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
    let fast = Manifest::builtin().unwrap().bundle(FAST_BUNDLE).unwrap().clone();
    let broken = EngineTarget { bundle_id: BUNDLE.into(), choice: composition::engine_choice(root.path().join("no-model"), &fast) };

    let (status, changes) = reload(&host, broken);

    assert_eq!(status, EngineStatus::Failed { bundle_id: Some(BUNDLE.into()), trouble: VoiceTrouble::VoiceFiles, shortage: None });
    assert_eq!((host.status(), changes), (status, 2));
    assert_eq!(get(&host, "/api/health").await.1["speechEngine"], "failed");
    assert_eq!(get(&host, "/api/documents").await.0, StatusCode::OK);
}

/// Loads two real bundles in turn, each under its own engine id (skipped without them).
#[tokio::test(flavor = "multi_thread")]
async fn a_reload_swaps_in_the_other_model() {
    let (Some(fp32), Some(fast)) = (test_support::sibling_model(FP32_FOLDER, FP32_BUNDLE), test_support::sibling_model(FAST_FOLDER, FAST_BUNDLE)) else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, Some(&fp32), Some(FP32_BUNDLE));
    assert_eq!((host.status(), engine_id(&host)), (EngineStatus::Ready { bundle_id: Some(FP32_BUNDLE.into()) }, FP32_ENGINE.into()));

    let (status, _) = reload(&host, EngineTarget { bundle_id: FAST_BUNDLE.into(), choice: fast });

    assert_eq!(status, EngineStatus::Ready { bundle_id: Some(FAST_BUNDLE.into()) });
    assert_eq!(engine_id(&host), FAST_ENGINE);
    assert_eq!(get(&host, "/api/health").await.1["speechEngine"], "ready");
    let sample = host.bridge().handle(Request::get(SAMPLE_PATH).body(Vec::new()).unwrap()).await;
    assert_eq!(sample.status(), StatusCode::OK);
    assert!(sample.body().starts_with(b"RIFF"), "the new engine speaks the sample line");
}

async fn assert_speaks(host: &EngineHost) {
    let sample = host.bridge().handle(Request::get(SAMPLE_PATH).body(Vec::new()).unwrap()).await;
    assert_eq!(sample.status(), StatusCode::OK);
    assert!(sample.body().starts_with(b"RIFF"));
}

/// A switch that can't work leaves the voice that worked (skipped without the model).
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_switch_keeps_the_engine_in_use() {
    let Some(fast) = test_support::sibling_model(FAST_FOLDER, FAST_BUNDLE) else { return };
    let root = tempfile::tempdir().unwrap();
    let memory = test_support::FakeMemory::plenty();
    let host = test_support::host_with(&root, memory.clone(), Some(&fast), Some(FAST_BUNDLE));
    let full = Manifest::builtin().unwrap().bundle(FP32_BUNDLE).unwrap().clone();
    let broken = || EngineTarget { bundle_id: FP32_BUNDLE.into(), choice: composition::engine_choice(root.path().join("no-model"), &full) };
    let in_use = || Some(EngineTarget { bundle_id: FAST_BUNDLE.into(), choice: fast.clone() });
    let ready = EngineStatus::Ready { bundle_id: Some(FAST_BUNDLE.into()) };

    let (reloaded, _) = switch(&host, broken(), in_use());
    assert_eq!(reloaded.status, ready);
    assert_eq!(reloaded.failed_switch, Some(FailedSwitch { bundle_id: FP32_BUNDLE.into(), shortage: None }));
    assert_speaks(&host).await;

    let (needed_bytes, held_bytes) = (broken().choice.memory.needed_bytes, fast.memory.held_bytes);
    memory.0.store(needed_bytes - held_bytes - 1, Ordering::SeqCst);
    let (reloaded, changes) = switch(&host, broken(), in_use());
    assert_eq!((reloaded.status, changes), (ready, 0), "refused before the engine in use was touched");
    let shortage = Some(MemoryShortage { needed_bytes, available_bytes: needed_bytes - 1 });
    assert_eq!(reloaded.failed_switch, Some(FailedSwitch { bundle_id: FP32_BUNDLE.into(), shortage }));
    assert_speaks(&host).await;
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
    let Some(fp32) = test_support::sibling_model(FP32_FOLDER, FP32_BUNDLE) else { return };
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, Some(&fp32), Some(FP32_BUNDLE));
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

#[test]
fn nothing_is_lent_without_an_engine_and_a_reload_says_switching() {
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, None, None);
    assert!(matches!(host.lend(), Lendable::Nothing));

    *lock(&host.status) = EngineStatus::Loading { bundle_id: Some(BUNDLE.into()) };

    assert!(matches!(host.lend(), Lendable::Switching), "phones wait while the model is switched");
}

/// The loaded engine is lent until the core shuts down (skipped without the model).
#[test]
fn the_loaded_engine_is_lent_until_shut_down() {
    let Some(fp32) = test_support::sibling_model(FP32_FOLDER, FP32_BUNDLE) else { return };
    let root = tempfile::tempdir().unwrap();
    let host = test_support::host(&root, Some(&fp32), Some(FP32_BUNDLE));
    match host.lend() {
        Lendable::Engine(engine) => assert_eq!(engine.id(), FP32_ENGINE),
        _ => panic!("the loaded engine isn't lent"),
    }

    shut_down(&host);

    assert!(matches!(host.lend(), Lendable::Nothing));
}

/// A host whose voice is a program that lives as `lives` says, one line for each start.
fn breaking_host(root: &TempDir, lives: &[&str]) -> (Arc<EngineHost>, EngineTarget) {
    breaking_host_with(root, lives, Arc::new(test_support::NoFfmpeg))
}

fn breaking_host_with(root: &TempDir, lives: &[&str], ffmpeg: Arc<dyn FfmpegLocator>) -> (Arc<EngineHost>, EngineTarget) {
    let voice = root.path().join("voice");
    std::fs::create_dir(&voice).unwrap();
    std::fs::write(voice.join("lives"), lives.join("\n")).unwrap();
    let fast = Manifest::builtin().unwrap().bundle(FAST_BUNDLE).unwrap().clone();
    let target = EngineTarget { bundle_id: FAST_BUNDLE.into(), choice: composition::engine_choice(voice, &fast) };
    let folders = test_support::folders(root);
    folders.create_all().unwrap();
    let voices = Arc::new(VoiceLoader::with_program(VoiceProgram::new(test_support::breaking_voice()), test_support::FakeMemory::plenty()));
    let core = composition::start(&folders, test_support::pdf_reader(), ffmpeg, voices, Some(&target.choice)).unwrap();
    (EngineHost::start(core, Some(FAST_BUNDLE.into()), HeaderValue::from_static(test_support::ORIGIN)).unwrap(), target)
}

fn ready() -> EngineStatus {
    EngineStatus::Ready { bundle_id: Some(FAST_BUNDLE.into()) }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_voice_that_breaks_once_is_heard_all_the_same() {
    let root = tempfile::tempdir().unwrap();
    let (host, _) = breaking_host(&root, &["abort-in-sentence"]);

    assert_speaks(&host).await;

    assert_eq!(host.status(), ready());
}

async fn is_correction_on(host: &EngineHost, id: &str) -> bool {
    let list = get(host, "/api/corrections").await.1;
    let entry = list["items"].as_array().unwrap().iter().find(|entry| entry["id"] == id).unwrap();
    entry["on"].as_bool().unwrap()
}

/// The page asks through the bridge, also for the switch.
#[tokio::test(flavor = "multi_thread")]
async fn a_correction_that_is_off_stays_off_after_an_engine_reload_and_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let (host, target) = breaking_host(&root, &[]);
    let switch_off = Request::put("lectrice://localhost/api/corrections/rulers").header("content-type", "application/json").body(br#"{"on":false}"#.to_vec());

    assert_eq!(host.bridge().handle(switch_off.unwrap()).await.status(), StatusCode::OK);

    assert_eq!(reload(&host, target).0, ready());
    assert_eq!((is_correction_on(&host, "rulers").await, is_correction_on(&host, "money").await), (false, true));

    shut_down(&host);
    let after_restart = test_support::host(&root, None, None);
    assert!(!is_correction_on(&after_restart, "rulers").await, "also without a voice");
}

#[derive(Default)]
struct StatusChanges(AtomicUsize);

impl EngineStatusObserver for StatusChanges {
    fn engine_status_changed(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_voice_leaves_a_working_app_that_tries_again_when_it_is_asked() {
    let root = tempfile::tempdir().unwrap();
    let (host, target) = breaking_host(&root, &["abort-in-sentence", "abort-in-sentence", "abort-in-sentence"]);
    let changes = Arc::<StatusChanges>::default();
    let observer: Weak<dyn EngineStatusObserver> = Arc::downgrade(&changes) as Weak<StatusChanges>;
    host.set_status_observer(observer);
    let sample = || async { host.bridge().handle(Request::get(SAMPLE_PATH).body(Vec::new()).unwrap()).await.status() };

    assert_eq!(sample().await, StatusCode::INTERNAL_SERVER_ERROR, "one sentence that broke it twice");
    assert_eq!(host.status(), ready());
    assert_eq!(sample().await, StatusCode::SERVICE_UNAVAILABLE);

    test_support::wait_until(|| changes.0.load(Ordering::SeqCst) == 1);
    assert_eq!(host.status(), EngineStatus::Failed { bundle_id: Some(FAST_BUNDLE.into()), trouble: VoiceTrouble::Unknown, shortage: None });
    assert_eq!(get(&host, "/api/health").await.1["speechEngine"], "failed");
    assert_eq!(get(&host, "/api/documents").await.0, StatusCode::OK);
    assert!(matches!(host.lend(), Lendable::Nothing));
    assert_eq!(sample().await, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(starts(&root), 3, "nothing is tried by itself");

    assert_eq!(reload(&host, target).0, ready());
    assert_speaks(&host).await;
    assert_eq!(starts(&root), 4);
}

/// How often the voice program was started.
fn starts(root: &TempDir) -> usize {
    std::fs::read_to_string(root.path().join("voice/starts")).unwrap_or_default().lines().count()
}

/// A book of invented sentences, and an export of it that the last run of the app left.
fn save_interrupted_export(root: &TempDir) {
    let sentences = ["The ferry left at dawn.", "Nobody waved.", "The bell rang twice."];
    let blocks = sentences.iter().zip(0..).map(|(text, id)| Block {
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
        id: DocumentId::parse(&format!("{:064x}", 1)).unwrap(),
        title: "The Ferry".into(),
        source_file_name: "ferry.pdf".into(),
        page_count: 1,
        cleaner_version: 1,
        pages: Vec::new(),
        toc: Vec::new(),
        blocks: blocks.collect(),
    };
    let library = test_support::folders(root).library;
    let added = "2026-12-20T10:00:00Z";
    let meta: DocumentMeta = serde_json::from_value(json!({ "addedAt": added, "lastOpenedAt": added })).unwrap();
    FsDocumentRepository::new(&library).save(&document, b"%PDF-1.7 invented", &meta).unwrap();
    let record = json!({
        "export": {
            "id": "export-1", "documentId": document.id, "voiceId": "af_heart", "engineId": FAST_ENGINE, "format": "m4b", "title": "The Ferry",
            "status": "paused", "pausedBy": "system", "sentencesDone": 0, "sentencesTotal": sentences.len(), "partsTotal": 1
        },
        "readSkipped": false,
        "createdAt": added
    });
    FsExportRecordStore::new(&library).save(&serde_json::from_value(record).unwrap()).unwrap();
}

/// A place in the book that ends the voice each time: whoever listens must get the voice back.
#[test]
fn an_export_that_loses_the_voice_twice_at_the_same_place_waits_for_its_listener() {
    let root = tempfile::tempdir().unwrap();
    save_interrupted_export(&root);
    let loses_the_voice = ["abort-in-sentence"; 3];
    let ffmpeg = Arc::new(composition::platform::ffmpeg_locator(root.path()));
    let (host, target) = breaking_host_with(&root, &[loses_the_voice, loses_the_voice].concat(), ffmpeg);
    let export = || exports(&host.services().unwrap()).remove(0);
    let is_lost = || matches!(host.status(), EngineStatus::Failed { .. });
    let try_again = || reload(&host, EngineTarget { bundle_id: target.bundle_id.clone(), choice: target.choice.clone() });

    test_support::wait_until(is_lost);
    assert_eq!((export().status, export().paused_by, starts(&root)), (ExportStatus::Paused, Some(PauseReason::EngineSwitch), 3));
    try_again();
    test_support::wait_until(|| starts(&root) == 6 && is_lost());
    try_again();

    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(host.status(), ready());
    assert_eq!((export().status, export().paused_by, starts(&root)), (ExportStatus::Paused, Some(PauseReason::User), 7), "it doesn't go on by itself");

    let services = host.services().unwrap();
    services.exports.as_ref().unwrap().resume_one.run(&RequestContext::new("test"), ExportId::new("export-1")).unwrap();
    test_support::wait_until(|| export().status == ExportStatus::Done);
    assert_eq!(starts(&root), 7);
}

/// Told late, when another voice is in use already.
#[tokio::test(flavor = "multi_thread")]
async fn the_loss_of_an_older_voice_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let (host, target) = breaking_host(&root, &[]);
    let old = host.lendable.read().unwrap().as_ref().unwrap().life.clone();
    reload(&host, target);

    let lost = host.clone();
    let late = move || lost.voice_lost(&old, EngineFailure { trouble: VoiceTrouble::Unknown, shortage: None }, None);
    std::thread::spawn(late).join().unwrap();

    assert_eq!(host.status(), ready());
    assert_speaks(&host).await;
}

/// The sentence would hang for 20 seconds and more.
#[tokio::test(flavor = "multi_thread")]
async fn quitting_doesnt_wait_for_the_sentence() {
    let root = tempfile::tempdir().unwrap();
    let (host, _) = breaking_host(&root, &["hang-in-sentence"]);
    let speaking = tokio::spawn({
        let bridge = host.bridge();
        async move { bridge.handle(Request::get(SAMPLE_PATH).body(Vec::new()).unwrap()).await.status() }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!speaking.is_finished());
    let started = Instant::now();

    shut_down(&host);

    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    assert_eq!(speaking.await.unwrap(), StatusCode::SERVICE_UNAVAILABLE);
}

/// Sends an import that never ends by itself and waits until it runs.
async fn endless_import(host: &Arc<EngineHost>, request_id: &'static str) -> tokio::task::JoinHandle<StatusCode> {
    let body = "--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.pdf\"\r\n\r\n%PDF-1.7\r\n--b--\r\n";
    let request = Request::post("lectrice://localhost/api/documents")
        .header("content-type", "multipart/form-data; boundary=b")
        .header("x-request-id", request_id)
        .body(body.as_bytes().to_vec())
        .unwrap();
    let bridge = host.bridge();
    let import = tokio::spawn(async move { bridge.handle(request).await.status() });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!import.is_finished());
    import
}

const CANCELLED: u16 = 499;

/// A voice that is ready while a PDF opens: the reload waits for the import, and the page can still cancel it.
#[tokio::test(flavor = "multi_thread")]
async fn an_import_can_be_cancelled_while_an_engine_reload_waits_for_it() {
    let root = tempfile::tempdir().unwrap();
    let host = test_support::endless_host(&root);
    let import = endless_import(&host, "import-1").await;
    let fast = Manifest::builtin().unwrap().bundle(FAST_BUNDLE).unwrap().clone();
    let target = EngineTarget { bundle_id: BUNDLE.into(), choice: composition::engine_choice(root.path().join("no-model"), &fast) };
    let reloading = std::thread::spawn({
        let host = host.clone();
        move || host.reload(&target, None, &|| {})
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    let started = Instant::now();
    let cancel = Request::delete("lectrice://localhost/api/requests/import-1").body(Vec::new()).unwrap();
    assert_eq!(host.bridge().handle(cancel).await.status(), StatusCode::NO_CONTENT);

    assert_eq!(import.await.unwrap().as_u16(), CANCELLED);
    reloading.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn quitting_cancels_an_import_instead_of_waiting_for_it() {
    let root = tempfile::tempdir().unwrap();
    let host = test_support::endless_host(&root);
    let import = endless_import(&host, "import-2").await;
    let started = Instant::now();

    let quitting = host.clone();
    std::thread::spawn(move || quitting.shut_down()).join().unwrap();

    assert_eq!(import.await.unwrap().as_u16(), CANCELLED);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let library = test_support::folders(&root).library.join("library");
    assert!(!library.exists() || std::fs::read_dir(library).unwrap().next().is_none());
}
