//! The programs beside the app (the PDF worker, the voice) must be of the app's own build. After an update that couldn't replace one
//! still at work, or that came while the app runs, it can be another one: it may understand the app and still work differently.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use lectrice_desktop_infra::platform::quiet_command;
use lectrice_desktop_infra::voice::{StartProblem, VoiceLauncher, VoicePipes, VoiceProgram, VoiceTrouble};
use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_infra::pdf::worker::{WorkerLauncher, WorkerPipes, WorkerProgram};
use tracing::error;

const SERVICE: &str = "worker_build";
/// Answered by both programs; an older one answers nothing.
const VERSION_FLAG: &str = "--version";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Asks a program for its version before its first start, and again when the file has changed.
#[derive(Default)]
struct SameBuild {
    checked: Mutex<Option<FileState>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileState {
    modified: SystemTime,
    bytes: u64,
}

impl SameBuild {
    /// Whether `program` may be started. One that is missing is told by starting it.
    fn is_ours(&self, program: &Path) -> bool {
        let Some(state) = file_state(program) else { return true };
        let mut checked = self.checked.lock().unwrap_or_else(PoisonError::into_inner);
        if *checked == Some(state) {
            return true;
        }
        let its_version = version_of(program);
        if its_version.as_deref() != Some(APP_VERSION) {
            error!(service = SERVICE, app_version = APP_VERSION, its_version, program = %program.display(), "A program beside the app is of another build");
            return false;
        }
        *checked = Some(state);
        true
    }
}

pub struct SameBuildWorker {
    program: WorkerProgram,
    build: SameBuild,
}

impl SameBuildWorker {
    pub fn new(program: WorkerProgram) -> Self {
        Self { program, build: SameBuild::default() }
    }
}

impl WorkerLauncher for SameBuildWorker {
    fn start(&self) -> AppResult<WorkerPipes> {
        if !self.build.is_ours(self.program.program()) {
            return Err(AppError::new(ErrorName::PdfReaderMissing).with_detail("the PDF worker is of another build"));
        }
        self.program.start()
    }

    fn room_for_cleaning(&self) -> Option<u64> {
        self.program.room_for_cleaning()
    }
}

pub struct SameBuildVoice {
    program: VoiceProgram,
    build: SameBuild,
}

impl SameBuildVoice {
    pub fn new(program: VoiceProgram) -> Self {
        Self { program, build: SameBuild::default() }
    }
}

impl VoiceLauncher for SameBuildVoice {
    fn start(&self) -> Result<VoicePipes, StartProblem> {
        if !self.build.is_ours(self.program.program()) {
            return Err(StartProblem { trouble: VoiceTrouble::Program, detail: "it is of another build".into() });
        }
        self.program.start()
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
    fn a_voice_of_another_build_is_not_started() {
        let folder = tempfile::tempdir().unwrap();
        let voice = SameBuildVoice::new(VoiceProgram::new(folder.path().join("worker")));
        install(folder.path(), &format!("echo {APP_VERSION}"));
        assert!(voice.start().is_ok());

        install(folder.path(), "echo 0.0.1");
        let problem = voice.start().err().unwrap();
        assert_eq!((problem.trouble, problem.detail.as_str()), (VoiceTrouble::Program, "it is of another build"));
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
