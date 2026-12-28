//! PDFs opened from outside (`docs/progress/quality-of-life-desktop.md`, "the contract with the page"): the page takes
//! the tokens and imports each through the web layer's own upload route, so an import from the file manager is
//! cancelled, waits for an engine reload and fails like any other.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::Arc;

use axum::http::{Request, header};
use lectrice_api::context::REQUEST_ID_HEADER;
use lectrice_domain::{AppError, ErrorName};
use serde::Serialize;
use serde_json::Value;
use tauri::State;

use super::{CommandError, blocking};
use crate::bridge::Bridge;
use crate::composition;
use crate::engine_host::EngineHost;
use crate::open_files::{OpenFiles, OpenedFiles};

pub const OPENED_FILES_EVENT: &str = "opened-files";

const UPLOAD_URI: &str = "lectrice://localhost/api/documents";
const MAX_REQUEST_ID_CHARS: usize = 64;

/// The shell's own failure, or the web layer's answer as it is.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ImportError {
    Shell(CommandError),
    Upload(Value),
}

#[tauri::command]
pub fn take_opened_files(files: State<'_, Arc<OpenFiles>>) -> OpenedFiles {
    files.take()
}

/// Files were dropped on the window and the web view kept them from the page. Empty where it doesn't do that.
#[tauri::command]
pub async fn take_dropped_files(files: State<'_, Arc<OpenFiles>>) -> Result<OpenedFiles, CommandError> {
    let files = files.inner().clone();
    blocking(move || Ok(files.take_dropped())).await
}

/// Files the page has taken but won't import.
#[tauri::command]
pub fn drop_opened_files(files: State<'_, Arc<OpenFiles>>, tokens: Vec<String>) {
    files.give_back(&tokens);
}

/// Answers what `POST /api/documents` answers. Cancelled with `DELETE /api/requests/{request_id}`.
#[tauri::command]
pub async fn import_opened_file(
    files: State<'_, Arc<OpenFiles>>,
    engine: State<'_, Arc<EngineHost>>,
    token: String,
    request_id: String,
) -> Result<Value, ImportError> {
    import(files.inner().clone(), &engine.bridge(), token, request_id).await
}

async fn import(files: Arc<OpenFiles>, bridge: &Bridge, token: String, request_id: String) -> Result<Value, ImportError> {
    let request = blocking(move || upload(&files, &token, &request_id)).await.map_err(ImportError::Shell)?;
    let response = bridge.handle(request).await;
    let answer = serde_json::from_slice(response.body())
        .map_err(|error| ImportError::Shell(AppError::new(ErrorName::Internal).with_detail("the import's answer is no JSON").with_source(error).into()))?;
    if response.status().is_success() { Ok(answer) } else { Err(ImportError::Upload(answer)) }
}

fn upload(files: &OpenFiles, token: &str, request_id: &str) -> Result<Request<Vec<u8>>, AppError> {
    let is_id = (1..=MAX_REQUEST_ID_CHARS).contains(&request_id.len()) && request_id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    if !is_id {
        return Err(AppError::new(ErrorName::RequestInvalid).with_detail("not a request id"));
    }
    let boundary = boundary();
    let head = |name: &str| {
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/pdf\r\n\r\n").into_bytes()
    };
    let body = files.read(token, composition::upload_max_bytes() as u64, head, format!("\r\n--{boundary}--\r\n").as_bytes())?;
    Request::post(UPLOAD_URI)
        .header(header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
        .header(REQUEST_ID_HEADER, request_id)
        .body(body)
        .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot build the import request").with_source(error))
}

/// Different each time, so no PDF can hold it to end its own upload early.
fn boundary() -> String {
    let random = || RandomState::new().hash_one(0);
    format!("lectrice-{:016x}{:016x}", random(), random())
}

#[cfg(test)]
mod tests;
