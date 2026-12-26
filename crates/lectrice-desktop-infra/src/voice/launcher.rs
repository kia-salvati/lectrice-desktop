//! Starting the program. The engine only needs two pipes and a way to end it, so tests can put something else there.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use lectrice_desktop_voice::flags;

use super::VoiceTrouble;
use crate::platform::quiet_command;

const EXIT_POLL: Duration = Duration::from_millis(5);
/// What Windows' own libraries look up; nothing else of the app's environment is the program's business.
#[cfg(windows)]
const KEPT_VARIABLES: [&str; 2] = ["SystemRoot", "windir"];
#[cfg(not(windows))]
const KEPT_VARIABLES: [&str; 0] = [];

/// A started program.
pub struct VoicePipes {
    pub to_voice: Box<dyn Write + Send>,
    pub from_voice: Box<dyn Read + Send>,
    pub control: Arc<dyn VoiceControl>,
}

pub trait VoiceControl: Send + Sync {
    /// Whether it has ended by itself.
    fn has_ended(&self) -> bool;
    /// Gives it `grace` to end by itself, then ends it. Returns once the system has taken back all it had. Safe to call again,
    /// but only the first answer knows whether the app or somebody else ended it.
    fn end(&self, grace: Duration) -> Ending;
}

/// How the program ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ending {
    /// For the log.
    pub text: String,
    /// Killed from outside, and not by the app: so does Linux when no memory is left. Looking at the memory afterwards says nothing, since
    /// the program's part is free then.
    pub is_killed: bool,
}

impl From<String> for Ending {
    fn from(text: String) -> Self {
        Self { text, is_killed: false }
    }
}

pub trait VoiceLauncher: Send + Sync {
    /// Called on a thread that lives as long as the program is wanted: Linux ends the program with the thread that started it.
    fn start(&self) -> Result<VoicePipes, StartProblem>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartProblem {
    pub trouble: VoiceTrouble,
    /// For the log.
    pub detail: String,
}

/// Learns the process id of each program right after its start.
pub type OnStarted = Box<dyn Fn(u32) + Send + Sync>;

/// The program beside the app.
pub struct VoiceProgram {
    program: PathBuf,
    on_started: Option<OnStarted>,
}

impl VoiceProgram {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into(), on_started: None }
    }

    pub fn with_on_started(self, on_started: OnStarted) -> Self {
        Self { on_started: Some(on_started), ..self }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    fn command(&self) -> Command {
        let mut command = quiet_command(&self.program);
        command
            .args([flags::PARENT, &std::process::id().to_string()])
            .env_clear()
            .envs(KEPT_VARIABLES.iter().filter_map(|name| Some((name, std::env::var_os(name)?))))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The speech library prints the words it doesn't know there.
            .stderr(Stdio::null());
        command
    }
}

impl VoiceLauncher for VoiceProgram {
    fn start(&self) -> Result<VoicePipes, StartProblem> {
        let mut child = self.command().spawn().map_err(|error| StartProblem {
            trouble: if error.kind() == io::ErrorKind::OutOfMemory { VoiceTrouble::Memory } else { VoiceTrouble::Program },
            detail: format!("cannot start {}: {error}", self.program.display()),
        })?;
        if let Some(on_started) = &self.on_started {
            on_started(child.id());
        }
        let pipes = (child.stdin.take(), child.stdout.take());
        let control = Arc::new(ChildControl(Mutex::new(child)));
        let (Some(to_voice), Some(from_voice)) = pipes else {
            return Err(StartProblem { trouble: VoiceTrouble::Program, detail: "the program started without its pipes".into() });
        };
        Ok(VoicePipes { to_voice: Box::new(to_voice), from_voice: Box::new(from_voice), control })
    }
}

/// Its pipes are taken out, so the lock is only held while someone waits for its end.
struct ChildControl(Mutex<Child>);

impl ChildControl {
    fn lock(&self) -> MutexGuard<'_, Child> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl VoiceControl for ChildControl {
    fn has_ended(&self) -> bool {
        !matches!(self.lock().try_wait(), Ok(None))
    }

    fn end(&self, grace: Duration) -> Ending {
        let deadline = Instant::now() + grace;
        let mut child = self.lock();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ending { text: describe(status), is_killed: is_killed(status) },
                Ok(None) if Instant::now() < deadline => std::thread::sleep(EXIT_POLL),
                _ => break,
            }
        }
        // It fails only when the program has just ended.
        let _ = child.kill();
        child.wait().map_or_else(|error| format!("not waited for: {error}"), |status| format!("ended by the app ({})", describe(status))).into()
    }
}

impl Drop for ChildControl {
    /// No program outlives its engine, whatever path that took.
    fn drop(&mut self) {
        self.end(Duration::ZERO);
    }
}

#[cfg(unix)]
fn describe(status: ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit code {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        (None, None) => status.to_string(),
    }
}

#[cfg(target_os = "linux")]
const SIGKILL: i32 = 9;

#[cfg(target_os = "linux")]
fn is_killed(status: ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal() == Some(SIGKILL)
}

/// Windows ends nobody for want of memory: a program is refused more, and breaks by itself.
#[cfg(not(target_os = "linux"))]
const fn is_killed(_: ExitStatus) -> bool {
    false
}

#[cfg(not(unix))]
fn describe(status: ExitStatus) -> String {
    status.code().map_or_else(|| status.to_string(), |code| format!("exit code {code:#x}"))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn program(folder: &Path, script: &str) -> VoiceProgram {
        let program = folder.join("voice");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        VoiceProgram::new(program)
    }

    fn printed(pipes: &mut VoicePipes) -> String {
        let mut printed = String::new();
        pipes.from_voice.read_to_string(&mut printed).unwrap();
        printed
    }

    #[test]
    fn the_program_gets_the_apps_id_and_nothing_else_of_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut pipes = program(folder.path(), "echo \"$@\"\nexport -p").start().unwrap();
        assert!(std::env::var_os("PATH").is_some());

        let printed = printed(&mut pipes);

        // The shell itself exports these.
        let own = ["PWD", "OLDPWD", "SHLVL"];
        let lines: Vec<&str> = printed.lines().filter(|line| !own.iter().any(|name| line.contains(name))).collect();
        assert_eq!(lines, [format!("--parent-pid {}", std::process::id())]);
        assert_eq!(pipes.control.end(Duration::from_secs(5)), "exit code 0".to_string().into());
        assert!(pipes.control.has_ended());
    }

    #[test]
    fn a_program_that_doesnt_end_is_ended_and_gone_afterwards() {
        let folder = tempfile::tempdir().unwrap();
        let mut pipes = program(folder.path(), "echo $$\nexec 1>&-\nexec sleep 60").start().unwrap();
        let id = printed(&mut pipes).trim().to_string();
        assert!(!pipes.control.has_ended());

        assert_eq!(pipes.control.end(Duration::from_millis(20)), "ended by the app (signal 9)".to_string().into());

        assert!(!Path::new("/proc").join(&id).exists());
        assert_eq!(pipes.control.end(Duration::ZERO).text, "signal 9", "asked again");
    }

    /// What Linux does when no memory is left.
    #[test]
    fn a_program_that_is_killed_from_outside_is_told_apart_from_one_that_breaks() {
        let folder = tempfile::tempdir().unwrap();
        let ending = |script: &str| program(folder.path(), script).start().unwrap().control.end(Duration::from_secs(5));

        assert_eq!(ending("kill -KILL $$"), Ending { text: "signal 9".into(), is_killed: cfg!(target_os = "linux") });
        assert_eq!(ending("kill -ABRT $$"), Ending { text: "signal 6".into(), is_killed: false });
    }

    #[test]
    fn a_missing_program_is_the_programs_trouble() {
        let problem = VoiceProgram::new("/nonexistent/lectrice-voice").start().err().unwrap();
        assert_eq!(problem.trouble, VoiceTrouble::Program);
    }
}
