//! The download job: one archive into `<id>.download/archive.part`, resumed with `Range`, hashed while it streams
//! (the bytes already on disk are hashed first), retried with backoff on network errors, and fetched again once
//! when it arrives damaged.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use lectrice_domain::{AppError, ErrorName};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use super::files::hex;
use super::installer::{InstallState, Outcome, Shared, Wait, elapsed_ms};
use super::manifest::Bundle;
use super::source::SourceError;
use super::store::{InstallSource, io_error};

const SERVICE: &str = "model_download";
/// The second damaged copy ends the download.
const DAMAGED_LIMIT: u32 = 2;
const HASH_BUFFER_BYTES: usize = 1024 * 1024;
const BACKOFF_FACTOR: u32 = 2;

enum FetchError {
    Source(SourceError),
    Stopped,
    /// More bytes than the archive has: not the file we want.
    TooLong,
    Storage(AppError),
}

pub(super) fn run(shared: &Shared, bundle: &Bundle) -> Outcome {
    let started = Instant::now();
    let mut damaged = 0;
    let mut transient = 0;
    let mut delay = shared.settings.first_retry_delay;
    loop {
        let before = shared.store.partial_bytes(&bundle.id);
        let needed = shared.space_needed(bundle, bundle.archive_bytes.saturating_sub(before));
        if let Err(no_space) = shared.check_space(bundle, InstallSource::Download, needed) {
            return Outcome::Done(no_space);
        }
        let fetched = fetch(shared, bundle, damaged > 0);
        if shared.store.partial_bytes(&bundle.id) > before {
            delay = shared.settings.first_retry_delay;
        }
        match fetched {
            Ok(sha256) if sha256 == bundle.archive_sha256 => break,
            Ok(_) | Err(FetchError::TooLong) => {
                damaged += 1;
                warn!(service = SERVICE, bundle_id = %bundle.id, damaged, "The downloaded model archive is damaged");
                if let Err(error) = shared.store.delete_download(&bundle.id) {
                    return Outcome::Done(shared.failed(bundle, InstallSource::Download, &error));
                }
                if damaged >= DAMAGED_LIMIT {
                    return Outcome::Done(failed(bundle, ErrorName::ModelChecksumMismatch));
                }
            }
            Err(FetchError::Stopped) => return Outcome::Stopped,
            Err(FetchError::Storage(error)) => return Outcome::Done(shared.failed(bundle, InstallSource::Download, &error)),
            Err(FetchError::Source(error)) => {
                transient += u32::from(error.is_transient_status());
                let retryable =
                    matches!(error, SourceError::Network { .. }) || (error.is_transient_status() && transient <= shared.settings.transient_status_retries);
                if !retryable {
                    warn!(service = SERVICE, bundle_id = %bundle.id, error = %error, "The model download failed");
                    return Outcome::Done(failed(bundle, ErrorName::ModelDownloadFailed));
                }
                info!(service = SERVICE, bundle_id = %bundle.id, error = %error, retry_in_seconds = delay.as_secs(), "Model download waiting to retry");
                let bytes_done = shared.store.partial_bytes(&bundle.id);
                let waiting = InstallState::WaitingForNetwork {
                    bundle_id: bundle.id.clone(),
                    bytes_done,
                    bytes_total: bundle.archive_bytes,
                    retry_in_seconds: delay.as_secs(),
                };
                shared.publish(waiting);
                if let Wait::Stop = shared.wait_retry(delay) {
                    return Outcome::Stopped;
                }
                delay = (delay * BACKOFF_FACTOR).min(shared.settings.max_retry_delay);
            }
        }
    }
    info!(service = SERVICE, bundle_id = %bundle.id, bytes = bundle.archive_bytes, damaged, download_ms = elapsed_ms(started), "Model archive downloaded and checked");
    if shared.stop_requested() {
        return Outcome::Stopped;
    }
    Outcome::Done(shared.install_archive(bundle, &shared.store.part_path(&bundle.id), InstallSource::Download))
}

fn failed(bundle: &Bundle, error: ErrorName) -> InstallState {
    InstallState::Failed { bundle_id: Some(bundle.id.clone()), source: InstallSource::Download, error }
}

/// Appends to the partial file until the archive is complete; returns the SHA-256 of the whole file.
fn fetch(shared: &Shared, bundle: &Bundle, retrying: bool) -> Result<String, FetchError> {
    let part = shared.store.part_path(&bundle.id);
    let storage = |error: std::io::Error| FetchError::Storage(io_error(error, format!("cannot write {}", part.display())));
    if let Some(folder) = part.parent() {
        fs::create_dir_all(folder).map_err(storage)?;
    }
    let mut file = OpenOptions::new().create(true).read(true).append(true).open(&part).map_err(storage)?;
    let (mut hasher, mut done) = hash_existing(&mut file).map_err(storage)?;
    if done > bundle.archive_bytes {
        file.set_len(0).map_err(storage)?;
        (hasher, done) = (Sha256::new(), 0);
    }
    if done == bundle.archive_bytes {
        return Ok(hex(&hasher.finalize()));
    }

    shared.publish(InstallState::Starting { bundle_id: bundle.id.clone(), bytes_done: done, bytes_total: bundle.archive_bytes });
    let opened = shared.source.open(&bundle.url, done).map_err(FetchError::Source)?;
    if !opened.resumed && done > 0 {
        info!(service = SERVICE, bundle_id = %bundle.id, discarded_bytes = done, "The server ignored the range; downloading from the start");
        file.set_len(0).map_err(storage)?;
        (hasher, done) = (Sha256::new(), 0);
    }
    info!(service = SERVICE, bundle_id = %bundle.id, offset = done, resumed = opened.resumed, "Model archive connection open");

    let mut stream = opened.stream;
    let mut meter = ProgressMeter::new(&shared.settings, done);
    loop {
        if shared.stop_requested() {
            file.sync_all().map_err(storage)?;
            return Err(FetchError::Stopped);
        }
        let Some(chunk) = stream.next_chunk().map_err(FetchError::Source)? else { break };
        if done + chunk.len() as u64 > bundle.archive_bytes {
            return Err(FetchError::TooLong);
        }
        file.write_all(&chunk).map_err(storage)?;
        hasher.update(&chunk);
        done += chunk.len() as u64;
        if let Some(estimate) = meter.tick(done, bundle.archive_bytes) {
            shared.publish(InstallState::Downloading {
                bundle_id: bundle.id.clone(),
                bytes_done: done,
                bytes_total: bundle.archive_bytes,
                bytes_per_second: estimate.bytes_per_second,
                seconds_left: estimate.seconds_left,
                retrying,
            });
        }
    }
    file.sync_all().map_err(storage)?;
    if done < bundle.archive_bytes {
        return Err(FetchError::Source(SourceError::Network { detail: format!("the connection ended after {done} of {} bytes", bundle.archive_bytes) }));
    }
    Ok(hex(&hasher.finalize()))
}

fn hash_existing(file: &mut File) -> std::io::Result<(Sha256, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; HASH_BUFFER_BYTES];
    let mut done = 0;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok((hasher, done));
        }
        hasher.update(&buffer[..read]);
        done += read as u64;
    }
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
        if self.last_report.is_some_and(|last| now.duration_since(last) < self.interval) && done < total {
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
