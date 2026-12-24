use std::path::Path;

use axum::http::StatusCode;
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::test_support;

const REQUEST_ID: &str = "3f2b-import";

/// One page with one line of text.
fn small_pdf() -> Vec<u8> {
    let text = "BT /F1 12 Tf 72 700 Td (A small garden grows behind the old house.) Tj ET";
    format!(
        "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
         3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n\
         4 0 obj<</Length {}>>stream\n{text}\nendstream endobj\n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
         trailer<</Root 1 0 R/Size 6>>\n%%EOF\n",
        text.len()
    )
    .into_bytes()
}

/// `content` under `name`, opened from outside: the waiting files and the token.
fn opened(folder: &Path, name: &str, content: &[u8]) -> (Arc<OpenFiles>, String) {
    std::fs::write(folder.join(name), content).unwrap();
    let files = Arc::<OpenFiles>::default();
    assert!(files.accept([name], folder));
    let token = files.take().files.pop().unwrap().token;
    (files, token)
}

fn error_name(result: Result<Value, ImportError>) -> String {
    serde_json::to_value(result.unwrap_err()).unwrap()["error"]["name"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_opened_file_is_imported_like_an_upload() {
    let (root, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let host = test_support::host(&root, None, None);
    let name = if cfg!(windows) { "Ü 100 %.pdf" } else { "\"Ü\" 100 %.pdf" };
    let (files, token) = opened(folder.path(), name, &small_pdf());

    let answer = import(files.clone(), &host.bridge(), token.clone(), REQUEST_ID.into()).await.unwrap();

    assert_eq!(answer["alreadyInLibrary"], json!(false));
    assert_eq!(answer["document"]["sourceFileName"], name.replace('"', "'"));
    assert_eq!(error_name(import(files, &host.bridge(), token, REQUEST_ID.into()).await), "FileUnreadable", "a token works once");
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_have_the_shape_and_names_of_the_http_errors() {
    let (root, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let host = test_support::host(&root, None, None);
    for (content, expected) in [(&b"just text"[..], "PdfInvalid"), (b"%PDF-1.4 damaged", "PdfInvalid"), (b"", "UploadMissingFile")] {
        let (files, token) = opened(folder.path(), "book.pdf", content);
        assert_eq!(error_name(import(files, &host.bridge(), token, REQUEST_ID.into()).await), expected);
    }

    let (files, token) = opened(folder.path(), "book.pdf", b"%PDF-1.4");
    for bad_id in ["", "a b", "a\r\nx: y", &"x".repeat(65)] {
        assert_eq!(error_name(import(files.clone(), &host.bridge(), token.clone(), bad_id.into()).await), "RequestInvalid");
    }
}

async fn cancel(root: &TempDir, before: bool) -> String {
    let folder = tempfile::tempdir().unwrap();
    let host = test_support::endless_host(root);
    let (files, token) = opened(folder.path(), "book.pdf", b"%PDF-1.4 read for ever");
    let bridge = host.bridge();
    let delete = || bridge.handle(Request::delete(format!("lectrice://localhost/api/requests/{REQUEST_ID}")).body(Vec::new()).unwrap());
    if before {
        assert_eq!(delete().await.status(), StatusCode::NO_CONTENT);
        return error_name(import(files, &bridge, token, REQUEST_ID.into()).await);
    }
    let running = tokio::spawn({
        let bridge = bridge.clone();
        async move { import(files, &bridge, token, REQUEST_ID.into()).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(delete().await.status(), StatusCode::NO_CONTENT);
    error_name(running.await.unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancel_ends_it_also_when_it_comes_first_and_leaves_nothing() {
    for before in [false, true] {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(cancel(&root, before).await, "RequestCancelled", "before: {before}");
        let library = test_support::folders(&root).library.join("library");
        assert!(!library.exists() || std::fs::read_dir(library).unwrap().next().is_none());
    }
}
