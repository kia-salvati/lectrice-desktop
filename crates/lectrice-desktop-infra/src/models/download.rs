//! The download job: one archive into `<id>.download/archive.part`, resumed with `Range`, hashed while it streams
//! (the bytes already on disk are hashed first), retried with backoff on network errors while that brings new bytes, and
//! fetched again once when it arrives damaged. The archive's size is known: at that size the download is complete,
//! whatever the connection does. A server that announces another size has another file, which is not loaded at all.

use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::time::{Duration, Instant};

use lectrice_domain::{AppError, ErrorName};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use super::installer::{InstallState, InstallStep, Outcome, Shared, Wait, WaitReason};
use super::manifest::Bundle;
use super::source::{ModelStream, NetworkFault, SourceError};
use super::store::InstallSource;
use crate::fs_util::{elapsed_ms, hash_reader, io_error};
use crate::hex::encode as hex;

const SERVICE: &str = "model_download";
/// The second damaged copy ends the download.
const DAMAGED_LIMIT: u32 = 2;
const BACKOFF_FACTOR: u32 = 2;

enum FetchError {
    Source(SourceError),
    Stopped,
    /// The server announces another size than the archive's.
    OtherFile {
        announced: u64,
    },
    /// The server has no more bytes although some are missing: not the file we want.
    TooShort,
    Storage(AppError),
}

pub(super) fn run(shared: &Shared, bundle: &Bundle) -> Outcome {
    let Some(url) = &bundle.url else {
        warn!(service = SERVICE, bundle_id = %bundle.id, "This model can't be downloaded any more");
        return Outcome::Done(failed(bundle, InstallStep::Request, ErrorName::ModelDownloadFailed));
    };
    let started = Instant::now();
    let mut damaged = 0;
    let mut failed_tries = 0;
    let mut delay = shared.settings.first_retry_delay;
    loop {
        let before = shared.store.partial_bytes(&bundle.id);
        let needed = shared.space_needed(bundle, bundle.archive_bytes.saturating_sub(before));
        if let Err(no_space) = shared.check_space(bundle, InstallSource::Download, needed) {
            return Outcome::Done(no_space);
        }
        let fetched = fetch(shared, bundle, url, damaged > 0);
        if shared.store.partial_bytes(&bundle.id) > before {
            failed_tries = 0;
            delay = shared.settings.first_retry_delay;
        }
        match fetched {
            Ok(sha256) if sha256 == bundle.archive_sha256 => break,
            Ok(_) | Err(FetchError::TooShort) => {
                damaged += 1;
                warn!(service = SERVICE, bundle_id = %bundle.id, damaged, "The downloaded model archive is damaged");
                if let Err(error) = shared.store.delete_download(&bundle.id) {
                    return Outcome::Done(shared.failed(bundle, InstallSource::Download, InstallStep::Check, &error));
                }
                if damaged >= DAMAGED_LIMIT {
                    return Outcome::Done(failed(bundle, InstallStep::Check, ErrorName::ModelChecksumMismatch));
                }
            }
            Err(FetchError::OtherFile { announced }) => {
                warn!(service = SERVICE, bundle_id = %bundle.id, announced, bytes_expected = bundle.archive_bytes, "The server has another file at the model's address");
                return Outcome::Done(failed(bundle, InstallStep::Request, ErrorName::ModelDownloadFailed));
            }
            Err(FetchError::Stopped) => return Outcome::Stopped,
            Err(FetchError::Storage(error)) => return Outcome::Done(shared.failed(bundle, InstallSource::Download, InstallStep::Download, &error)),
            Err(FetchError::Source(error)) => {
                let (reason, step) = match &error {
                    SourceError::Network { fault, .. } => (wait_reason(*fault), InstallStep::Connection),
                    SourceError::Status { .. } if error.is_transient_status() => (WaitReason::Server, InstallStep::Download),
                    SourceError::Status { .. } => {
                        warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "The server refused the model download");
                        return Outcome::Done(failed(bundle, InstallStep::Request, ErrorName::ModelDownloadFailed));
                    }
                };
                let bytes_done = shared.store.partial_bytes(&bundle.id);
                failed_tries += 1;
                if failed_tries >= shared.settings.tries_without_progress {
                    warn!(
                        service = SERVICE, bundle_id = %bundle.id, reason = ?reason, error = %error, failed_tries, bytes_done,
                        bytes_expected = bundle.archive_bytes, "The model download gave up; the bytes are kept"
                    );
                    return Outcome::Done(failed(bundle, step, ErrorName::ModelDownloadFailed));
                }
                info!(service = SERVICE, bundle_id = %bundle.id, reason = ?reason, error = %error, failed_tries, retry_in_seconds = delay.as_secs(), "Model download waiting to retry");
                let waiting = InstallState::WaitingForNetwork {
                    bundle_id: bundle.id.clone(),
                    bytes_done,
                    bytes_total: bundle.archive_bytes,
                    retry_in_seconds: delay.as_secs(),
                    reason,
                };
                match shared.wait_retry(waiting, delay) {
                    Wait::Elapsed => delay = (delay * BACKOFF_FACTOR).min(shared.settings.max_retry_delay),
                    Wait::TryNow => {
                        failed_tries = 0;
                        delay = shared.settings.first_retry_delay;
                    }
                    Wait::Stop => return Outcome::Stopped,
                }
            }
        }
    }
    info!(service = SERVICE, bundle_id = %bundle.id, bytes = bundle.archive_bytes, damaged, download_ms = elapsed_ms(started), "Model archive downloaded and checked");
    if shared.stop_requested() {
        return Outcome::Stopped;
    }
    Outcome::Done(shared.install_archive(bundle, &shared.store.part_path(&bundle.id), InstallSource::Download))
}

fn failed(bundle: &Bundle, step: InstallStep, error: ErrorName) -> InstallState {
    InstallState::Failed { bundle_id: Some(bundle.id.clone()), source: InstallSource::Download, step, error }
}

fn wait_reason(fault: NetworkFault) -> WaitReason {
    match fault {
        NetworkFault::Unreachable => WaitReason::Unreachable,
        NetworkFault::Stalled => WaitReason::Stalled,
        NetworkFault::Cut => WaitReason::Cut,
    }
}

/// Appends to the partial file until the archive is complete; returns the SHA-256 of the whole file.
fn fetch(shared: &Shared, bundle: &Bundle, url: &str, retrying: bool) -> Result<String, FetchError> {
    let part = shared.store.part_path(&bundle.id);
    let storage = |error: std::io::Error| FetchError::Storage(io_error(error, format!("cannot write {}", part.display())));
    let checking = || InstallState::Checking { bundle_id: Some(bundle.id.clone()), source: InstallSource::Download };
    shared.store.begin_download(&bundle.id, url).map_err(FetchError::Storage)?;
    // Reading back a finished file takes a moment, too.
    if shared.store.partial_bytes(&bundle.id) == bundle.archive_bytes {
        shared.publish(checking());
    }
    let mut file = OpenOptions::new().create(true).read(true).append(true).open(&part).map_err(storage)?;
    let (mut hasher, mut done) = hash_reader(&mut file).map_err(storage)?;
    if done > bundle.archive_bytes {
        file.set_len(0).map_err(storage)?;
        (hasher, done) = (Sha256::new(), 0);
    }
    if done == bundle.archive_bytes {
        return Ok(hex(&hasher.finalize()));
    }

    shared.publish(InstallState::Starting { bundle_id: bundle.id.clone(), bytes_done: done, bytes_total: bundle.archive_bytes });
    let before = done;
    let started = Instant::now();
    let opened = match shared.source.open(url, done) {
        Err(error) => {
            log_attempt(bundle, before, done, started, "no file", Some(&error));
            return Err(if done > 0 && error.is_past_the_end() { FetchError::TooShort } else { FetchError::Source(error) });
        }
        Ok(opened) => opened,
    };
    info!(
        service = SERVICE, bundle_id = %bundle.id, offset = done, resumed = opened.resumed, status = opened.answer.status,
        content_length = opened.answer.content_length, protocol = opened.answer.protocol, open_ms = elapsed_ms(started), "Model archive connection open"
    );
    if let Some(announced) = opened.answer.file_bytes.filter(|bytes| *bytes != bundle.archive_bytes) {
        return Err(FetchError::OtherFile { announced });
    }
    if !opened.resumed && done > 0 {
        info!(service = SERVICE, bundle_id = %bundle.id, discarded_bytes = done, "The server ignored the range; downloading from the start");
        file.set_len(0).map_err(storage)?;
        (hasher, done) = (Sha256::new(), 0);
    }

    let offset = done;
    let mut meter = ProgressMeter::new(&shared.settings, done);
    let received = receive(shared, opened.stream, bundle.archive_bytes - offset, |chunk| {
        file.write_all(chunk).map_err(storage)?;
        hasher.update(chunk);
        done += chunk.len() as u64;
        // At the full size the next state is `Checking`: a bar never stands at 100 %.
        if done < bundle.archive_bytes
            && let Some(estimate) = meter.tick(done, bundle.archive_bytes)
        {
            shared.publish(InstallState::Downloading {
                bundle_id: bundle.id.clone(),
                bytes_done: done,
                bytes_total: bundle.archive_bytes,
                bytes_per_second: estimate.bytes_per_second,
                seconds_left: estimate.seconds_left,
                retrying,
            });
        }
        Ok(())
    });
    let complete = done == bundle.archive_bytes;
    let (result, error) = match &received {
        Ok(()) if complete => ("complete", None),
        Ok(()) => ("closed early", None),
        Err(FetchError::Source(error)) => ("failed", Some(error)),
        Err(FetchError::Stopped) => ("paused or cancelled", None),
        Err(FetchError::Storage(_) | FetchError::TooShort | FetchError::OtherFile { .. }) => ("not saved", None),
    };
    log_attempt(bundle, offset, done, started, result, error);
    if complete {
        shared.publish(checking());
    }
    if !matches!(received, Err(FetchError::Storage(_))) {
        file.sync_all().map_err(storage)?;
    }
    received?;
    if complete {
        return Ok(hex(&hasher.finalize()));
    }
    if done <= before {
        return Err(FetchError::TooShort);
    }
    let detail = format!("the connection ended after {done} of {} bytes", bundle.archive_bytes);
    Err(FetchError::Source(SourceError::Network { fault: NetworkFault::Cut, os_error: None, detail }))
}

/// Hands on the next `wanted` bytes and then drops the connection, without waiting for its end; `Ok` with fewer bytes
/// when the connection ended first.
fn receive(shared: &Shared, mut stream: Box<dyn ModelStream>, wanted: u64, mut save: impl FnMut(&[u8]) -> Result<(), FetchError>) -> Result<(), FetchError> {
    let mut left = wanted;
    while left > 0 {
        if shared.stop_requested() {
            return Err(FetchError::Stopped);
        }
        let Some(chunk) = stream.next_chunk().map_err(FetchError::Source)? else { break };
        let kept = &chunk[..chunk.len().min(usize::try_from(left).unwrap_or(usize::MAX))];
        save(kept)?;
        left -= kept.len() as u64;
    }
    Ok(())
}

/// One line per connection: how it ended and what it brought.
fn log_attempt(bundle: &Bundle, offset: u64, done: u64, started: Instant, result: &str, error: Option<&SourceError>) {
    let (fault, os_error, status) = match error {
        Some(SourceError::Network { fault, os_error, .. }) => (Some(*fault), *os_error, None),
        Some(SourceError::Status { code }) => (None, None, Some(*code)),
        None => (None, None, None),
    };
    info!(
        service = SERVICE, bundle_id = %bundle.id, result, fault = fault.map(tracing::field::debug), status, os_error,
        error = error.map(tracing::field::display), offset, bytes_received = done.saturating_sub(offset), bytes_done = done,
        bytes_expected = bundle.archive_bytes, attempt_ms = elapsed_ms(started), "Model archive connection ended"
    );
}

struct Estimate {
    bytes_per_second: Option<u64>,
    seconds_left: Option<u64>,
}

/// Throttles progress reports and measures the speed over a sliding window.
struct ProgressMeter {
    started: Instant,
    last_report: Option<Instant>,
    samples: VecDeque<(Instant, u64)>,
    interval: Duration,
    window: Duration,
    estimate_after: Duration,
}

impl ProgressMeter {
    fn new(settings: &super::installer::InstallerSettings, done: u64) -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last_report: None,
            samples: VecDeque::from([(now, done)]),
            interval: settings.progress_interval,
            window: settings.speed_window,
            estimate_after: settings.estimate_after,
        }
    }

    fn tick(&mut self, done: u64, total: u64) -> Option<Estimate> {
        let now = Instant::now();
        self.samples.push_back((now, done));
        while self.samples.len() > 2 && self.samples.front().is_some_and(|(at, _)| now.duration_since(*at) > self.window) {
            self.samples.pop_front();
        }
        if self.last_report.is_some_and(|last| now.duration_since(last) < self.interval) {
            return None;
        }
        self.last_report = Some(now);
        if now.duration_since(self.started) < self.estimate_after {
            return Some(Estimate { bytes_per_second: None, seconds_left: None });
        }
        let (since, bytes_then) = self.samples.front().copied().unwrap_or((self.started, done));
        let seconds = now.duration_since(since).as_secs_f64();
        let speed = if seconds > 0.0 { ((done - bytes_then) as f64 / seconds) as u64 } else { 0 };
        let seconds_left = (speed > 0).then(|| (total - done).div_ceil(speed));
        Some(Estimate { bytes_per_second: Some(speed), seconds_left })
    }
}
