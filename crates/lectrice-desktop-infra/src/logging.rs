//! JSON lines to `<logs>/lectrice.<date>.log`, one file per day, the last week kept. Like the core: ids, counts,
//! durations, writes and errors, never book content.

use std::path::Path;

use lectrice_domain::{AppError, AppResult, ErrorName};
use tracing::Subscriber;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;

const FILE_PREFIX: &str = "lectrice";
const FILE_SUFFIX: &str = "log";
const KEPT_FILES: usize = 7;
const DEFAULT_FILTER: &str = "info";

/// Keep the guard for the life of the app: dropping it flushes and stops the writer. `RUST_LOG` overrides the level.
pub fn init(logs_dir: &Path) -> AppResult<WorkerGuard> {
    let (subscriber, guard) = file_subscriber(logs_dir)?;
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|error| AppError::new(ErrorName::Internal).with_detail("logging already set up").with_source(error))?;
    Ok(guard)
}

fn file_subscriber(logs_dir: &Path) -> AppResult<(impl Subscriber + Send + Sync, WorkerGuard)> {
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(FILE_PREFIX)
        .filename_suffix(FILE_SUFFIX)
        .max_log_files(KEPT_FILES)
        .build(logs_dir)
        .map_err(|error| AppError::new(ErrorName::StorageFailed).with_detail(format!("cannot open the log in {}", logs_dir.display())).with_source(error))?;
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    let subscriber = tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(false)
        .with_ansi(false)
        .with_env_filter(filter)
        .with_writer(writer)
        .finish();
    Ok((subscriber, guard))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn events_are_written_as_json_lines_to_the_log_folder() {
        let logs = tempfile::tempdir().unwrap();
        let (subscriber, guard) = file_subscriber(logs.path()).unwrap();

        tracing::subscriber::with_default(subscriber, || tracing::info!(service = "test", documents = 3, "library opened"));
        drop(guard);

        let files: Vec<_> = fs::read_dir(logs.path()).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().unwrap().to_str().unwrap().to_string();
        assert!(name.starts_with(FILE_PREFIX) && name.ends_with(FILE_SUFFIX), "{name}");
        let line = fs::read_to_string(&files[0]).unwrap();
        assert!(line.contains(r#""message":"library opened""#) && line.contains(r#""documents":3"#), "{line}");
    }
}
