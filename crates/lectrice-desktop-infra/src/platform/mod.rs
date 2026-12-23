//! What differs per OS. Each OS has its own module; only the composition root picks one.

pub mod adapters;
pub mod device_names;
pub mod helper;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod notice;
pub mod power;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub use linux::system::{
    create_private_dir, host_name, is_file_in_use, make_private_file, may_name_a_file, open_key, open_without_waiting, seal_key, write_private_file,
};
#[cfg(target_os = "linux")]
pub use linux::{quiet_command, start_folder};
#[cfg(target_os = "windows")]
pub use windows::helper::{
    create_private_dir, host_name, is_file_in_use, make_private_file, may_name_a_file, open_key, open_without_waiting, seal_key, write_private_file,
};
#[cfg(target_os = "windows")]
pub use windows::{quiet_command, start_folder};

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What `FfmpegExporter` needs to make an M4B: the AAC encoder and the `ipod` (M4B) muxer.
const REQUIRED_ENCODERS: &[&str] = &["aac"];
const REQUIRED_MUXERS: &[&str] = &["ipod"];
/// A file until all of it is written.
const TEMP_EXTENSION: &str = "tmp";
const HIDE_BANNER: &str = "-hide_banner";
const ENCODERS_FLAG: &str = "-encoders";
const MUXERS_FLAG: &str = "-muxers";

/// Finds the ffmpeg program the exporter runs and checks that it can make M4B files.
pub trait FfmpegLocator: Send + Sync {
    fn locate(&self) -> Result<PathBuf, FfmpegUnavailable>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfmpegProblem {
    NotFound,
    NotRunnable { program: PathBuf },
    MissingComponents { program: PathBuf, missing: Vec<&'static str> },
}

/// Why exports can't run, and what the user can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegUnavailable {
    pub problem: FfmpegProblem,
    pub fix: &'static str,
}

impl fmt::Display for FfmpegUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.problem {
            FfmpegProblem::NotFound => write!(f, "ffmpeg is missing")?,
            FfmpegProblem::NotRunnable { program } => write!(f, "{} doesn't run", program.display())?,
            FfmpegProblem::MissingComponents { program, missing } => write!(f, "{} lacks {}", program.display(), missing.join(", "))?,
        }
        write!(f, ". {}", self.fix)
    }
}

/// Writes into a temporary file next to `path` (`create` makes it the OS way) and renames that over it. When it can't be
/// done, nothing of it stays: a full disk would only get fuller.
fn write_beside(path: &Path, bytes: &[u8], create: impl FnOnce(&Path) -> io::Result<File>) -> io::Result<()> {
    let temp = path.with_extension(TEMP_EXTENSION);
    let mut file = create(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    // Windows neither renames nor deletes an open file.
    drop(file);
    written.and_then(|()| fs::rename(&temp, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// `command` builds the process the OS way (on Windows: without a console window).
fn probe(program: &Path, command: fn(&Path) -> Command) -> Result<(), FfmpegProblem> {
    let encoders = listing(program, command, ENCODERS_FLAG)?;
    let muxers = listing(program, command, MUXERS_FLAG)?;
    let missing: Vec<&'static str> =
        REQUIRED_ENCODERS.iter().filter(|name| !lists(&encoders, name)).chain(REQUIRED_MUXERS.iter().filter(|name| !lists(&muxers, name))).copied().collect();
    if missing.is_empty() { Ok(()) } else { Err(FfmpegProblem::MissingComponents { program: program.to_path_buf(), missing }) }
}

fn listing(program: &Path, command: fn(&Path) -> Command, flag: &str) -> Result<String, FfmpegProblem> {
    let not_runnable = || FfmpegProblem::NotRunnable { program: program.to_path_buf() };
    let output = command(program).args([HIDE_BANNER, flag]).stdin(Stdio::null()).stderr(Stdio::null()).output().map_err(|_| not_runnable())?;
    if !output.status.success() {
        return Err(not_runnable());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// ffmpeg's lists have one entry per line: flags, then the name (` A....D aac   AAC (Advanced Audio Coding)`).
fn lists(listing: &str, name: &str) -> bool {
    listing.lines().any(|line| line.split_whitespace().nth(1) == Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As on a full disk: the second half can't be written, or the finished file can't take its place.
    #[test]
    fn a_write_that_fails_leaves_nothing_behind() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("value.json");
        fs::write(&path, "old").unwrap();
        let read_only = |temp: &Path| {
            fs::write(temp, "half")?;
            File::open(temp)
        };

        assert!(write_beside(&path, b"new", read_only).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(write_private_file(&path, b"new").is_err());

        let names: Vec<_> = fs::read_dir(root.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        assert_eq!(names, ["value.json"]);
    }

    #[test]
    fn an_entry_is_matched_by_its_name_column_only() {
        let listing = " A..... = Audio\n ------\n A....D aac                  AAC (Advanced Audio Coding)\n A....D libfdk_aac   Fraunhofer\n";

        assert!(lists(listing, "aac"));
        assert!(!lists(listing, "Audio"));
        assert!(!lists(listing, "fdk"));
    }

    #[test]
    fn the_message_names_the_problem_and_the_fix() {
        let unavailable = FfmpegUnavailable {
            problem: FfmpegProblem::MissingComponents { program: "/usr/bin/ffmpeg".into(), missing: vec!["aac", "ipod"] },
            fix: "Install it.",
        };

        assert_eq!(unavailable.to_string(), "/usr/bin/ffmpeg lacks aac, ipod. Install it.");
    }
}
