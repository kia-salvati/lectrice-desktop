//! What the program does to itself before it reads an order: it gives back what isn't its own, stays out of crash reports, ends
//! with the app, and is the first to go when memory runs out.

use std::fmt;

#[derive(Debug)]
pub struct ConfineError(String);

impl fmt::Display for ConfineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfineError {}

pub use platform::{close_inherited_handles, confine};

#[cfg(target_os = "linux")]
mod platform {
    use std::os::fd::RawFd;

    use rustix::process::{DumpableBehavior, Pid, Resource, Rlimit, Signal, getppid, set_dumpable_behavior, set_parent_process_death_signal, setrlimit};

    use super::ConfineError;

    const OPEN_HANDLES: &str = "/proc/self/fd";
    const LAST_STANDARD_HANDLE: RawFd = 2;
    const OOM_SCORE: &str = "/proc/self/oom_score_adj";
    /// The highest: the system ends this program before the app, the web view or anything else of the user's.
    const FIRST_TO_GO: &str = "1000";

    /// `parent`: the app. The signal comes when the thread that started this program ends, so that thread must live as long as the
    /// program is wanted.
    pub fn confine(parent: u32) -> Result<(), ConfineError> {
        // Before the program is closed to others: its own files in /proc are root's from then on. Without it the voice still works.
        let _ = std::fs::write(OOM_SCORE, FIRST_TO_GO);
        // What it has in memory is a sentence of the user's book, so no core file, and no other program may look.
        forbid(Resource::Core)?;
        set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(|error| ConfineError(format!("not readable: {error}")))?;
        // It writes to no file at all; pipes don't count.
        forbid(Resource::Fsize)?;
        set_parent_process_death_signal(Some(Signal::KILL)).map_err(|error| ConfineError(format!("parent death signal: {error}")))?;
        // An app that ended before that line sends no signal any more.
        if getppid().map(Pid::as_raw_pid) != i32::try_from(parent).ok() {
            return Err(ConfineError("the app that started the program is gone".into()));
        }
        Ok(())
    }

    fn forbid(resource: Resource) -> Result<(), ConfineError> {
        setrlimit(resource, Rlimit { current: Some(0), maximum: Some(0) }).map_err(|error| ConfineError(format!("{resource:?} limit: {error}")))
    }

    /// Closes what the app had open and didn't mark as its own. To be called first of all, before the program opens anything.
    #[allow(unsafe_code)]
    pub fn close_inherited_handles() {
        let Ok(entries) = std::fs::read_dir(OPEN_HANDLES) else { return };
        let open: Vec<RawFd> = entries.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok()).filter(|fd| *fd > LAST_STANDARD_HANDLE).collect();
        for fd in open {
            // SAFETY: the program has opened nothing of its own yet that is still open (the folder's handle above is closed,
            // which makes this call fail for it), so nothing in it owns this handle.
            unsafe { libc::close(fd) };
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOBOBJECT_BASIC_LIMIT_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, TerminateProcess, WaitForSingleObject};

    use super::ConfineError;

    /// The exit code of a program whose app is gone; no one is left to read it.
    const APP_GONE: u32 = 5;

    pub fn confine(parent: u32) -> Result<(), ConfineError> {
        end_with(parent)?;
        stay_out_of_crash_reports()
    }

    /// Windows hands over only the handles marked for it, and none can be told from the program's own.
    pub fn close_inherited_handles() {}

    /// A Job Object of its own, which ends the program without a window or a report when something in it breaks. The job's handle
    /// is kept open for the program's whole life on purpose.
    fn stay_out_of_crash_reports() -> Result<(), ConfineError> {
        // SAFETY: both arguments may be null (default security, no name); the result is checked before use.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error("CreateJobObjectW"));
        }
        let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION { LimitFlags: JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, ..Default::default() },
            ..Default::default()
        };
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).unwrap_or(u32::MAX);
        // SAFETY: `job` is a valid job handle; `limits` is a JOBOBJECT_EXTENDED_LIMIT_INFORMATION of exactly `size`
        // bytes, as the information class asks, and lives across the call.
        let set = unsafe { SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) };
        if set == 0 {
            return Err(last_error("SetInformationJobObject"));
        }
        // SAFETY: the pseudo handle of the current process needs no closing and is always valid.
        let process = unsafe { GetCurrentProcess() };
        // SAFETY: `job` is a valid job handle and `process` the current process's pseudo handle.
        let assigned = unsafe { AssignProcessToJobObject(job, process) };
        if assigned == 0 { Err(last_error("AssignProcessToJobObject")) } else { Ok(()) }
    }

    /// Windows ends no process with its parent, and a program inside the speech library looks at nothing: a thread of its own waits
    /// for the app's end. Its handle stays open for the program's whole life.
    fn end_with(parent: u32) -> Result<(), ConfineError> {
        // SAFETY: plain values; the result is checked before use.
        let app = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, parent) };
        if app.is_null() {
            return Err(last_error("OpenProcess"));
        }
        // A handle is a number the whole process shares; only its pointer type keeps it from crossing threads.
        let app = app as usize;
        let wait = move || {
            // SAFETY: the handle is open and allows waiting.
            let waited = unsafe { WaitForSingleObject(app as HANDLE, INFINITE) };
            if waited == WAIT_OBJECT_0 {
                // SAFETY: the pseudo handle of the current process is always valid.
                let program = unsafe { GetCurrentProcess() };
                // SAFETY: a process may end itself at any time; the pipes and memory go with it.
                unsafe { TerminateProcess(program, APP_GONE) };
            }
        };
        std::thread::Builder::new().spawn(wait).map(drop).map_err(|error| ConfineError(format!("the wait for the app: {error}")))
    }

    fn last_error(call: &str) -> ConfineError {
        ConfineError(format!("{call}: {}", std::io::Error::last_os_error()))
    }
}
