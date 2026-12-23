//! The PDF worker program beside the app must be of the app's own build. After an update that couldn't replace a worker still at
//! work, or that came while the app runs, it can be another one: it may understand the jobs and still read PDFs differently.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use lectrice_desktop_infra::platform::quiet_command;
use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_infra::pdf::worker::{WorkerLauncher, WorkerPipes, WorkerProgram};
use tracing::error;

const SERVICE: &str = "worker_build";
/// Answered by `lectrice-desktop-pdf-worker`; an older one answers nothing.
const VERSION_FLAG: &str = "--version";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Asks the program for its version before the first job, and again when the file has changed.
pub struct SameBuildWorker {
    program: WorkerProgram,
    checked: Mutex<Option<FileState>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileState {
    modified: SystemTime,
    bytes: u64,
}

impl SameBuildWorker {
    pub fn new(program: WorkerProgram) -> Self {
        Self { program, checked: Mutex::default() }
    }

    fn check(&self) -> AppResult<()> {
        let program = self.program.program();
        // One that is missing is told by starting it.
        let Some(state) = file_state(program) else { return Ok(()) };
        let mut checked = self.checked.lock().unwrap_or_else(PoisonError::into_inner);
        if *checked == Some(state) {
            return Ok(());
        }
        let worker_version = version_of(program);
        if worker_version.as_deref() != Some(APP_VERSION) {
            error!(service = SERVICE, app_version = APP_VERSION, worker_version, "The PDF worker is of another build");
            return Err(AppError::new(ErrorName::PdfReaderMissing).with_detail("the PDF worker is of another build"));
        }
        *checked = Some(state);
        Ok(())
    }
}

impl WorkerLauncher for SameBuildWorker {
    fn start(&self) -> AppResult<WorkerPipes> {
        self.check()?;
        self.program.start()
    }

    fn room_for_cleaning(&self) -> Option<u64> {
        self.program.room_for_cleaning()
    }
}

fn file_state(program: &Path) -> Option<FileState> {
    let metadata = program.metadata().ok()?;
    Some(FileState { modified: metadata.modified().ok()?, bytes: metadata.len() })
}

fn version_of(program: &Path) -> Option<String> {
    let output = quiet_command(program).arg(VERSION_FLAG).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let version = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| version.trim().to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    use lectrice_infra::pdf::worker::WorkerBudget;

    use super::*;
    use crate::test_support::FakeMemory;

    /// Writes down that it was asked, and answers `version`.
    fn install(folder: &Path, version: &str) {
        let program = folder.join("worker");
        let script = format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ echo asked >> '{}/asked'; {version}; }}\nexit\n", folder.display());
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn start(worker: &SameBuildWorker) -> Option<ErrorName> {
        worker.start().err().map(|error| error.primary())
    }

    /// Without an answer the core cleans a book however little memory is left.
    #[test]
    fn the_core_still_learns_how_much_memory_there_is_for_cleaning() {
        const GB: u64 = 1024 * 1024 * 1024;
        let memory = Arc::new(FakeMemory(AtomicU64::new(GB)));
        let program = || WorkerProgram::new(Path::new("worker"), Path::new("pdfium"), WorkerBudget::DESKTOP, memory.clone());

        let room = SameBuildWorker::new(program()).room_for_cleaning();

        assert!(room.is_some_and(|room| room < GB), "{room:?}");
        assert_eq!(room, program().room_for_cleaning());
    }

    #[test]
    fn only_a_worker_of_this_build_gets_a_job_and_it_is_asked_once() {
        let folder = tempfile::tempdir().unwrap();
        let program = WorkerProgram::new(&folder.path().join("worker"), Path::new("pdfium"), WorkerBudget::DESKTOP, FakeMemory::plenty());
        let worker = SameBuildWorker::new(program);
        assert_eq!(start(&worker), Some(ErrorName::PdfReaderMissing), "no worker at all");

        install(folder.path(), &format!("echo {APP_VERSION}"));
        assert_eq!((start(&worker), start(&worker)), (None, None));
        assert_eq!(fs::read_to_string(folder.path().join("asked")).unwrap().lines().count(), 1);

        for other in ["echo 0.0.1", "exit 2", &format!("echo {APP_VERSION}; exit 1")] {
            install(folder.path(), other);
            assert_eq!(start(&worker), Some(ErrorName::PdfReaderMissing), "{other}");
        }
    }
}
