//! JSON lines to `<logs>/lectrice.<date>.log`, one file per day, the last week kept. Like the core: ids, counts,
//! durations, writes and errors, never book content. The user's home folder is written as `~`, so a log that is sent
//! for help doesn't carry the account name.

use std::env;
use std::io::{self, Write};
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
const HOME_MARK: &str = "~";

/// Keep the guard for the life of the app: dropping it flushes and stops the writer. `RUST_LOG` overrides the level.
pub fn init(logs_dir: &Path) -> AppResult<WorkerGuard> {
    let (subscriber, guard) = file_subscriber(logs_dir, env::home_dir().as_deref())?;
    tracing::subscriber::set_global_default(subscriber)
        .map_err(|error| AppError::new(ErrorName::Internal).with_detail("logging already set up").with_source(error))?;
    Ok(guard)
}

/// Writes each line with the home folder replaced (the appender passes whole lines).
struct WithoutHome<W> {
    inner: W,
    /// As it looks inside a JSON string, where Windows' backslashes are doubled.
    home: Option<String>,
}

impl<W: Write> WithoutHome<W> {
    fn new(inner: W, home: Option<&Path>) -> Self {
        let home = home.and_then(Path::to_str).filter(|home| home.len() > 1).and_then(|home| serde_json::to_string(home).ok());
        Self { inner, home: home.map(|quoted| quoted.trim_matches('"').to_string()) }
    }
}

impl<W: Write> Write for WithoutHome<W> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        match (&self.home, std::str::from_utf8(line)) {
            (Some(home), Ok(text)) if text.contains(home.as_str()) => self.inner.write_all(text.replace(home.as_str(), HOME_MARK).as_bytes())?,
            _ => self.inner.write_all(line)?,
        }
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn file_subscriber(logs_dir: &Path, home: Option<&Path>) -> AppResult<(impl Subscriber + Send + Sync, WorkerGuard)> {
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(FILE_PREFIX)
        .filename_suffix(FILE_SUFFIX)
        .max_log_files(KEPT_FILES)
        .build(logs_dir)
        .map_err(|error| AppError::new(ErrorName::StorageFailed).with_detail(format!("cannot open the log in {}", logs_dir.display())).with_source(error))?;
    let (writer, guard) = tracing_appender::non_blocking(WithoutHome::new(appender, home));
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
        let (subscriber, guard) = file_subscriber(logs.path(), None).unwrap();

        tracing::subscriber::with_default(subscriber, || tracing::info!(service = "test", documents = 3, "library opened"));
        drop(guard);

        let files: Vec<_> = fs::read_dir(logs.path()).unwrap().map(|entry| entry.unwrap().path()).collect();
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().unwrap().to_str().unwrap().to_string();
        assert!(name.starts_with(FILE_PREFIX) && name.ends_with(FILE_SUFFIX), "{name}");
        let line = fs::read_to_string(&files[0]).unwrap();
        assert!(line.contains(r#""message":"library opened""#) && line.contains(r#""documents":3"#), "{line}");
    }

    #[test]
    fn the_home_folder_is_written_as_a_mark() {
        for (home, path, expected) in [
            (r"C:\Users\Zoë Example", r"C:\Users\Zoë Example\AppData\Local\app.lectrice.desktop", r#""path":"~\\AppData\\Local\\app.lectrice.desktop""#),
            ("/home/example", "/home/example/.local/share", r#""path":"~/.local/share""#),
        ] {
            let logs = tempfile::tempdir().unwrap();
            let (subscriber, guard) = file_subscriber(logs.path(), Some(Path::new(home))).unwrap();

            tracing::subscriber::with_default(subscriber, || tracing::warn!(path, "cannot move"));
            drop(guard);

            let file = fs::read_dir(logs.path()).unwrap().next().unwrap().unwrap().path();
            let line = fs::read_to_string(file).unwrap();
            assert!(line.contains(expected) && !line.contains("xample"), "{line}");
        }
    }
}
