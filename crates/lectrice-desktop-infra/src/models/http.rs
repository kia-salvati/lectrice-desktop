//! [`ModelSource`] over HTTPS: follows redirects (GitHub sends release assets to its asset host), resumes with
//! `Range`, gives up on a read that stalls. TLS uses the OS certificate store; `HTTPS_PROXY` is honoured.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use lectrice_domain::{AppError, AppResult, ErrorName};
use reqwest::StatusCode;
use reqwest::header::{RANGE, USER_AGENT};
use tokio::runtime::Runtime;

use super::source::{ModelSource, ModelStream, Opened, SourceError};

#[derive(Debug, Clone)]
pub struct HttpSettings {
    /// A neutral product name such as `Lectrice/0.1.0`, never anything about the user.
    pub user_agent: String,
    pub connect_timeout: Duration,
    /// The longest wait for the next bytes before the connection counts as lost.
    pub read_timeout: Duration,
}

pub struct HttpModelSource {
    client: reqwest::Client,
    user_agent: String,
    runtime: Arc<Runtime>,
}

impl HttpModelSource {
    pub fn new(settings: HttpSettings) -> AppResult<Self> {
        // Process-wide; an Err only means a provider is installed already, which reqwest then uses.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot start the download runtime").with_source(error))?;
        let client = {
            let _inside_runtime = runtime.enter();
            reqwest::Client::builder().connect_timeout(settings.connect_timeout).read_timeout(settings.read_timeout).build()
        }
        .map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot create the download client").with_source(error.without_url()))?;
        Ok(Self { client, user_agent: settings.user_agent, runtime: Arc::new(runtime) })
    }
}

impl ModelSource for HttpModelSource {
    fn open(&self, url: &str, offset: u64) -> Result<Opened, SourceError> {
        let mut request = self.client.get(url).header(USER_AGENT, &self.user_agent);
        if offset > 0 {
            request = request.header(RANGE, format!("bytes={offset}-"));
        }
        // The futures are made inside the runtime: reqwest arms its timers when they are created.
        let response = self.runtime.block_on(async { request.send().await }).map_err(network)?;
        let resumed = match response.status() {
            StatusCode::PARTIAL_CONTENT => true,
            StatusCode::OK => false,
            status => return Err(SourceError::Status { code: status.as_u16() }),
        };
        Ok(Opened { resumed, stream: Box::new(HttpStream { response, runtime: self.runtime.clone() }) })
    }
}

struct HttpStream {
    response: reqwest::Response,
    runtime: Arc<Runtime>,
}

impl ModelStream for HttpStream {
    fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, SourceError> {
        let chunk = self.runtime.block_on(async { self.response.chunk().await }).map_err(network)?;
        Ok(chunk.map(|bytes| bytes.to_vec()))
    }
}

/// With its causes ("connection reset", a refused certificate) but without the URL: the logs never carry addresses.
fn network(error: reqwest::Error) -> SourceError {
    let error = error.without_url();
    let causes = std::iter::successors(Some(&error as &dyn Error), |&cause| cause.source()).map(ToString::to_string).collect::<Vec<_>>();
    SourceError::Network { detail: causes.join(": ") }
}

#[cfg(test)]
mod tests;
