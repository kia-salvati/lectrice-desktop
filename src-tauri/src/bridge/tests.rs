use std::path::PathBuf;

use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::routing::get;
use lectrice_domain::{Block, BlockKind, Document, DocumentId, DocumentMeta, DocumentWriter};
use lectrice_infra::FsDocumentRepository;
use serde_json::{Value, json as value};
use tempfile::TempDir;

use super::*;
use crate::composition;
use crate::test_support::{self, NoFfmpeg};

const ORIGIN: &str = "tauri://localhost";
const BASE: &str = "lectrice://localhost";
const BOUNDARY: &str = "lectrice-test-boundary";
const DOCUMENT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const WAV_BYTES: &[u8] = b"RIFF\x24\x00\x00\x00WAVEfmt ";
/// Larger than any book PDF the spike checks with (a 50 MB upload).
const LARGE_UPLOAD_BYTES: usize = 50 * 1024 * 1024;

/// The real web router over an empty library and no engine.
fn library_bridge(root: &TempDir) -> Bridge {
    let core = test_support::start(root, NoFfmpeg, None).unwrap();
    Bridge::new(lectrice_api::app::build_app(composition::app_state(core.services, core.storage.running()), HeaderValue::from_static(ORIGIN)))
}

fn request(method: Method, path: &str, body: Vec<u8>) -> Request<Vec<u8>> {
    Request::builder().method(method).uri(format!("{BASE}{path}")).header(header::ORIGIN, ORIGIN).body(body).unwrap()
}

fn json(response: &Response<Vec<u8>>) -> Value {
    serde_json::from_slice(response.body()).unwrap()
}

fn error_name(response: &Response<Vec<u8>>) -> String {
    json(response)["error"]["name"].as_str().unwrap().to_string()
}

fn multipart(file: &[u8]) -> Vec<u8> {
    let mut body =
        format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.pdf\"\r\nContent-Type: application/pdf\r\n\r\n").into_bytes();
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

#[tokio::test]
async fn get_returns_the_router_json_with_cors() {
    let root = tempfile::tempdir().unwrap();

    let response = library_bridge(&root).handle(request(Method::GET, "/api/documents", Vec::new())).await;

    assert_eq!(response.status(), StatusCode::OK);
    assert!(json(&response).is_object() || json(&response).is_array());
    assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN);
}

#[tokio::test]
async fn a_large_multipart_body_reaches_the_route() {
    let root = tempfile::tempdir().unwrap();
    let mut upload = request(Method::POST, "/api/documents", multipart(&vec![b'x'; LARGE_UPLOAD_BYTES]));
    upload.headers_mut().insert(header::CONTENT_TYPE, format!("multipart/form-data; boundary={BOUNDARY}").parse().unwrap());

    let response = library_bridge(&root).handle(upload).await;

    // Not a PDF, so the importer read the whole file and refused it.
    assert_eq!((response.status(), error_name(&response).as_str()), (StatusCode::UNPROCESSABLE_ENTITY, "PdfInvalid"));
}

/// The page can cancel an import that an engine reload waits for.
#[tokio::test]
async fn a_cancel_is_answered_while_the_bridge_is_closed() {
    let running = lectrice_api::running::RunningRequests::default();
    let cancels = lectrice_api::app::build_cancel_app(running, HeaderValue::from_static(ORIGIN));
    let bridge = std::sync::Arc::new(Bridge::new(Router::new()).with_cancels(cancels));
    let (closed, is_closed) = std::sync::mpsc::channel();
    let (reopen, may_reopen) = std::sync::mpsc::channel::<()>();
    let closer = std::thread::spawn({
        let bridge = bridge.clone();
        move || {
            let _gate = bridge.close();
            closed.send(()).unwrap();
            let _ = may_reopen.recv();
        }
    });
    is_closed.recv().unwrap();

    let response = bridge.handle(request(Method::DELETE, "/api/requests/abc", Vec::new())).await;

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN);
    drop(reopen);
    closer.join().unwrap();
}

#[tokio::test]
async fn put_and_delete_reach_their_routes() {
    let root = tempfile::tempdir().unwrap();
    let bridge = library_bridge(&root);
    let document = format!("/api/documents/{DOCUMENT}");
    let mut put = request(Method::PUT, &format!("{document}/position"), br#"{"sentenceId":1}"#.to_vec());
    put.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));

    let put = bridge.handle(put).await;
    let delete = bridge.handle(request(Method::DELETE, &document, Vec::new())).await;

    // The JSON body was read and the id looked up: the library is empty.
    assert_eq!(error_name(&put), "DocumentNotFound");
    assert_eq!(error_name(&delete), "DocumentNotFound");
}

/// Of the first cleaner, with a copy of its PDF that is none.
fn save_old_book(root: &TempDir) -> PathBuf {
    let library = test_support::folders(root).library;
    let line = Block {
        id: 0,
        kind: BlockKind::Paragraph,
        level: None,
        page_index: 1,
        spoken: true,
        text: None,
        sentences: vec![serde_json::from_value(value!({ "id": 0, "text": "Water the beds at dusk.", "pageIndex": 1 })).unwrap()],
        cue: None,
        image: None,
    };
    let document = Document {
        id: DocumentId::parse(DOCUMENT).unwrap(),
        title: "Notes on Gardens".into(),
        source_file_name: "notes.pdf".into(),
        page_count: 1,
        cleaner_version: 1,
        pages: Vec::new(),
        toc: Vec::new(),
        blocks: vec![line],
    };
    let meta: DocumentMeta = serde_json::from_value(value!({ "addedAt": "2026-12-01T10:00:00Z", "lastOpenedAt": "2026-12-01T10:00:00Z" })).unwrap();
    FsDocumentRepository::new(&library).save(&document, b"no pdf at all", &meta).unwrap();
    library.join("library").join(DOCUMENT)
}

async fn get_json(bridge: &Bridge, path: &str) -> Value {
    let response = bridge.handle(request(Method::GET, path, Vec::new())).await;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    json(&response)
}

/// The desktop's own PDF reader gives the reason, and the core must know it for one that stays.
#[tokio::test]
async fn an_update_that_never_works_is_announced_only_once() {
    let root = tempfile::tempdir().unwrap();
    save_old_book(&root);
    let bridge = library_bridge(&root);
    let book = format!("/api/documents/{DOCUMENT}");
    let summary = format!("{book}/summary");

    assert_eq!(get_json(&bridge, &summary).await["isOutdated"], true);
    assert_eq!(get_json(&bridge, &book).await["cleanerVersion"], 1, "it opens as it was saved");

    assert_eq!(get_json(&bridge, &summary).await["isOutdated"], false);
}

#[tokio::test]
async fn a_book_with_damaged_data_is_named_to_the_page() {
    let root = tempfile::tempdir().unwrap();
    let folder = save_old_book(&root);
    let bridge = library_bridge(&root);
    assert_eq!(get_json(&bridge, "/api/documents/damaged").await, value!({ "items": [] }));

    std::fs::write(folder.join("meta.json"), "{ \"addedAt\"").unwrap();

    assert_eq!(get_json(&bridge, "/api/documents").await["total"], 0);
    let named = value!({ "items": [{ "id": DOCUMENT, "title": "Notes on Gardens", "sourceFileName": "notes.pdf" }] });
    assert_eq!(get_json(&bridge, "/api/documents/damaged").await, named);
}

#[tokio::test]
async fn an_unknown_route_answers_the_registry_error() {
    let root = tempfile::tempdir().unwrap();

    let response = library_bridge(&root).handle(request(Method::GET, "/api/nothing", Vec::new())).await;

    assert_eq!((response.status(), error_name(&response).as_str()), (StatusCode::NOT_FOUND, "RouteNotFound"));
}

#[tokio::test]
async fn a_cors_preflight_is_answered_for_the_app_origin() {
    let root = tempfile::tempdir().unwrap();
    let mut preflight = request(Method::OPTIONS, "/api/documents", Vec::new());
    preflight.headers_mut().insert(header::ACCESS_CONTROL_REQUEST_METHOD, HeaderValue::from_static("POST"));
    preflight.headers_mut().insert(header::ACCESS_CONTROL_REQUEST_HEADERS, HeaderValue::from_static("content-type,x-request-id"));

    let response = library_bridge(&root).handle(preflight).await;

    assert!(response.status().is_success());
    assert_eq!(response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN], ORIGIN);
    assert!(response.headers()[header::ACCESS_CONTROL_ALLOW_HEADERS].to_str().unwrap().contains("x-request-id"), "the page names what it may cancel");
}

#[tokio::test]
async fn binary_bodies_and_the_query_pass_unchanged() {
    let bridge = Bridge::new(Router::new().route(
        "/clip",
        get(|uri: axum::http::Uri| async move {
            let query = uri.query().unwrap_or_default().to_string();
            ([(header::CONTENT_TYPE, "audio/wav".to_string()), (header::ETAG, query)], WAV_BYTES)
        }),
    ));

    let response = bridge.handle(Request::get("http://lectrice.localhost/clip?voice=af_heart").body(Vec::new()).unwrap()).await;

    assert_eq!(response.body(), WAV_BYTES);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "audio/wav");
    assert_eq!(response.headers()[header::ETAG], "voice=af_heart");
}

#[tokio::test]
async fn other_hosts_are_not_served() {
    let bridge = Bridge::new(Router::new().route("/clip", get(|| async { WAV_BYTES })));

    let response = bridge.handle(Request::get("lectrice://example.com/clip").body(Vec::new()).unwrap()).await;

    assert_eq!((response.status(), error_name(&response).as_str()), (StatusCode::NOT_FOUND, "RouteNotFound"));
}

#[tokio::test]
async fn a_body_over_the_cap_is_an_internal_error() {
    let bridge = Bridge::new(Router::new().route("/big", get(|| async { vec![0_u8; MAX_RESPONSE_BYTES + 1] })));

    let response = bridge.handle(Request::get(format!("{BASE}/big")).body(Vec::new()).unwrap()).await;

    assert_eq!((response.status(), error_name(&response).as_str()), (StatusCode::INTERNAL_SERVER_ERROR, "Internal"));
}

#[tokio::test]
async fn a_replaced_router_serves_the_next_request() {
    let bridge = Bridge::new(Router::new().route("/clip", get(|| async { "old" })));

    std::thread::scope(|scope| scope.spawn(|| bridge.close().set(Router::new().route("/clip", get(|| async { "new" })))).join().unwrap());
    let response = bridge.handle(Request::get(format!("{BASE}/clip")).body(Vec::new()).unwrap()).await;

    assert_eq!(response.body(), b"new");
}

#[tokio::test]
async fn a_request_waits_while_the_bridge_is_closed() {
    let bridge = std::sync::Arc::new(Bridge::new(Router::new().route("/clip", get(|| async { "old" }))));
    let (closed, close_now) = std::sync::mpsc::channel();
    let (reopen, reopen_now) = std::sync::mpsc::channel::<()>();
    let swapper = bridge.clone();
    let swap = std::thread::spawn(move || {
        let mut gate = swapper.close();
        closed.send(()).unwrap();
        reopen_now.recv().unwrap();
        gate.set(Router::new().route("/clip", get(|| async { "new" })));
    });
    close_now.recv().unwrap();

    let waiting = tokio::spawn({
        let bridge = bridge.clone();
        async move { bridge.handle(Request::get(format!("{BASE}/clip")).body(Vec::new()).unwrap()).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    reopen.send(()).unwrap();
    swap.join().unwrap();

    assert_eq!(waiting.await.unwrap().body(), b"new");
}
