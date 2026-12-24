//! The web UI's HTTP calls, served in process: each `lectrice://` request goes straight into the web layer's router
//! (no TCP port), so the desktop keeps the web server's contract, DTOs and errors.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Response};
use axum::response::IntoResponse;
use http_body_util::{BodyExt, Limited};
use lectrice_api::error::ApiError;
use lectrice_api::routes::REQUESTS_PREFIX;
use lectrice_domain::{AppError, ErrorName};
use tokio::sync::{RwLock, RwLockWriteGuard};
use tower::ServiceExt;

/// The scheme the UI fetches: `lectrice://localhost/api/...` on Linux, `http://lectrice.localhost/api/...` on Windows.
pub const SCHEME: &str = "lectrice";
const ALLOWED_HOSTS: [&str; 2] = ["localhost", "lectrice.localhost"];
/// A sentence's audio is ~0.5 MB and a document a few MB; exported books never go through here.
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

/// The router sits behind a lock so an engine reload can swap in one built on new services.
pub struct Bridge {
    router: RwLock<Router>,
    /// Cancels requests, also while the other routes wait for a new engine: what is to be cancelled may hold that up.
    cancels: Router,
}

/// While it is held, new requests wait (they aren't refused); the engine reload swaps the router through it.
pub struct ClosedBridge<'a>(RwLockWriteGuard<'a, Router>);

impl ClosedBridge<'_> {
    pub fn set(&mut self, router: Router) {
        *self.0 = router;
    }
}

impl Bridge {
    pub fn new(router: Router) -> Self {
        Self { router: RwLock::new(router), cancels: Router::new() }
    }

    pub fn with_cancels(self, cancels: Router) -> Self {
        Self { cancels, ..self }
    }

    /// Blocks until the requests being routed have their router: call it from a plain thread, never from async code.
    pub fn close(&self) -> ClosedBridge<'_> {
        ClosedBridge(self.router.blocking_write())
    }

    pub async fn handle(&self, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
        if !request.uri().host().is_some_and(|host| ALLOWED_HOSTS.contains(&host)) {
            let detail = format!("host {:?} is not served", request.uri().host());
            return error_response(AppError::new(ErrorName::RouteNotFound).with_detail(detail)).await;
        }
        let is_cancel = request.uri().path().starts_with(REQUESTS_PREFIX);
        let router = if is_cancel { self.cancels.clone() } else { self.router.read().await.clone() };
        let response = match router.oneshot(to_router_request(request)).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        let (parts, body) = response.into_parts();
        match Limited::new(body, MAX_RESPONSE_BYTES).collect().await {
            Ok(collected) => Response::from_parts(parts, collected.to_bytes().to_vec()),
            Err(error) => {
                let detail = format!("the response body failed or is larger than {MAX_RESPONSE_BYTES} bytes: {error}");
                error_response(AppError::new(ErrorName::Internal).with_detail(detail)).await
            }
        }
    }
}

/// The router matches on the path, so the scheme and host are dropped.
fn to_router_request(request: Request<Vec<u8>>) -> Request<Body> {
    let (mut parts, body) = request.into_parts();
    if let Some(path_and_query) = parts.uri.path_and_query().cloned() {
        parts.uri = path_and_query.into();
    }
    Request::from_parts(parts, Body::from(body))
}

/// The registry's error body, as the router would answer.
async fn error_response(error: AppError) -> Response<Vec<u8>> {
    let (parts, body) = ApiError(error).into_response().into_parts();
    let bytes = body.collect().await.map(|collected| collected.to_bytes().to_vec()).unwrap_or_default();
    Response::from_parts(parts, bytes)
}

#[cfg(test)]
mod tests;
