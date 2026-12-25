//! Linux: the system ffmpeg on `PATH` (not shipped with the app), the phone helper's adapters, power, notifications and units for our
//! own programs.

pub mod desktop_bus;
pub mod firewall;
pub mod network;
pub mod notifications;
pub mod own_unit;
pub mod power;
pub mod system;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{FfmpegLocator, FfmpegProblem, FfmpegUnavailable, probe};

const FFMPEG_PROGRAM: &str = "ffmpeg";
const PATH_VARIABLE: &str = "PATH";
/// Set by the AppImage's runtime: where its content is mounted, and the folder it was started from.
const APPIMAGE_CONTENT_VARIABLE: &str = "APPDIR";
const APPIMAGE_START_VARIABLE: &str = "OWD";
const ANY_EXECUTE_BIT: u32 = 0o111;
const INSTALL_FFMPEG: &str = "Install ffmpeg: on Fedora `sudo dnf install ffmpeg-free`, on Debian or Ubuntu `sudo apt install ffmpeg`.";

pub struct SystemFfmpeg {
    search_path: Option<OsString>,
}

impl SystemFfmpeg {
    pub fn from_env() -> Self {
        Self::new(env::var_os(PATH_VARIABLE))
    }

    /// `search_path` has the `PATH` format.
    pub fn new(search_path: Option<OsString>) -> Self {
        Self { search_path }
    }

    fn find(&self) -> Option<PathBuf> {
        let search_path = self.search_path.as_ref()?;
        env::split_paths(search_path).map(|folder| folder.join(FFMPEG_PROGRAM)).find(|candidate| is_executable(candidate))
    }
}

impl FfmpegLocator for SystemFfmpeg {
    fn locate(&self) -> Result<PathBuf, FfmpegUnavailable> {
        let unavailable = |problem| FfmpegUnavailable { problem, fix: INSTALL_FFMPEG };
        let program = self.find().ok_or_else(|| unavailable(FfmpegProblem::NotFound))?;
        probe(&program, quiet_command).map_err(unavailable)?;
        Ok(program)
    }
}

pub fn quiet_command(program: &Path) -> Command {
    Command::new(program)
}

/// The folder the app was started from: names without a folder are looked up there. An AppImage's start script goes to another one, and
/// has to stay there, because the web view finds its own programs by it.
pub fn start_folder() -> PathBuf {
    let original = original_folder(env::var_os(APPIMAGE_CONTENT_VARIABLE), env::var_os(APPIMAGE_START_VARIABLE), env::current_exe().ok());
    original.or_else(|| env::current_dir().ok()).unwrap_or_default()
}

/// Only for our own AppImage: a program that an AppImage started inherits its variables.
fn original_folder(content: Option<OsString>, started_from: Option<OsString>, program: Option<PathBuf>) -> Option<PathBuf> {
    program?.starts_with(content.filter(|content| !content.is_empty())?).then_some(started_from.map(PathBuf::from)).flatten()
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & ANY_EXECUTE_BIT != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_ENCODERS: &str = " A....D aac                  AAC (Advanced Audio Coding)";
    const FULL_MUXERS: &str = "  E  ipod            iPod H.264 MP4 (MPEG-4 Part 14)";

    #[test]
    fn only_our_own_appimage_tells_where_it_was_started() {
        let started =
            |content: Option<&str>, from: Option<&str>, program: &str| original_folder(content.map(Into::into), from.map(Into::into), Some(program.into()));

        assert_eq!(started(Some("/tmp/.mount_x"), Some("/home/a/Books"), "/tmp/.mount_x/usr/bin/lectrice"), Some("/home/a/Books".into()));
        assert_eq!(started(Some("/tmp/.mount_x"), None, "/tmp/.mount_x/usr/bin/lectrice"), None, "a runtime that doesn't tell");
        assert_eq!(started(Some("/tmp/.mount_terminal"), Some("/home/a"), "/usr/bin/lectrice"), None, "started from another AppImage");
        assert_eq!(started(Some(""), Some("/home/a"), "/usr/bin/lectrice"), None);
        assert_eq!(started(None, None, "/usr/bin/lectrice"), None);
    }

    /// A fake ffmpeg that prints the given lists for `-encoders` / `-muxers` and exits with `status`.
    fn fake_ffmpeg(folder: &Path, encoders: &str, muxers: &str, status: u8) {
        let script =
            format!("#!/bin/sh\ncase \"$2\" in\n  -encoders) printf '%s\\n' '{encoders}' ;;\n  -muxers) printf '%s\\n' '{muxers}' ;;\nesac\nexit {status}\n");
        let path = folder.join(FFMPEG_PROGRAM);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn locate_in(folders: &[&Path]) -> Result<PathBuf, FfmpegUnavailable> {
        SystemFfmpeg::new(Some(env::join_paths(folders).unwrap())).locate()
    }

    #[test]
    fn finds_the_first_ffmpeg_on_the_path_that_can_make_m4b() {
        let empty = tempfile::tempdir().unwrap();
        let bin = tempfile::tempdir().unwrap();
        fake_ffmpeg(bin.path(), FULL_ENCODERS, FULL_MUXERS, 0);

        assert_eq!(locate_in(&[empty.path(), bin.path()]).unwrap(), bin.path().join(FFMPEG_PROGRAM));
    }

    #[test]
    fn missing_ffmpeg_says_how_to_install_it() {
        let empty = tempfile::tempdir().unwrap();

        let unavailable = locate_in(&[empty.path()]).unwrap_err();

        assert_eq!(unavailable.problem, FfmpegProblem::NotFound);
        assert!(unavailable.to_string().contains("sudo dnf install ffmpeg-free"));
        assert_eq!(SystemFfmpeg::new(None).locate().unwrap_err().problem, FfmpegProblem::NotFound);
    }

    #[test]
    fn a_file_without_the_execute_bit_is_skipped() {
        let bin = tempfile::tempdir().unwrap();
        fake_ffmpeg(bin.path(), FULL_ENCODERS, FULL_MUXERS, 0);
        fs::set_permissions(bin.path().join(FFMPEG_PROGRAM), fs::Permissions::from_mode(0o644)).unwrap();

        assert_eq!(locate_in(&[bin.path()]).unwrap_err().problem, FfmpegProblem::NotFound);
    }

    #[test]
    fn ffmpeg_without_aac_or_ipod_is_reported() {
        let bin = tempfile::tempdir().unwrap();
        fake_ffmpeg(bin.path(), " A....D libopus   Opus", "  E  mp4   MP4", 0);

        let unavailable = locate_in(&[bin.path()]).unwrap_err();

        assert_eq!(unavailable.problem, FfmpegProblem::MissingComponents { program: bin.path().join(FFMPEG_PROGRAM), missing: vec!["aac", "ipod"] });
    }

    #[test]
    fn ffmpeg_that_fails_is_not_runnable() {
        let bin = tempfile::tempdir().unwrap();
        fake_ffmpeg(bin.path(), FULL_ENCODERS, FULL_MUXERS, 1);

        assert_eq!(locate_in(&[bin.path()]).unwrap_err().problem, FfmpegProblem::NotRunnable { program: bin.path().join(FFMPEG_PROGRAM) });
    }
}
