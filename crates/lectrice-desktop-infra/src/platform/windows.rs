//! Windows: the `ffmpeg.exe` the installer ships in `<resources>/native/` (our LGPL build, checked against its pin in
//! `native/SHA256SUMS` before bundling; not hashed again at each start). Also the phone helper's adapters, power and
//! notifications.

pub mod helper;
pub mod memory;
pub mod notifications;
pub mod power;

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{FfmpegLocator, FfmpegProblem, FfmpegUnavailable, probe};
use crate::native::NATIVE_DIR;

const FFMPEG_FILE: &str = "ffmpeg.exe";
/// Without it, each run from the GUI app flashes a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const REINSTALL: &str = "Part of Lectrice is missing: reinstall Lectrice.";

pub struct BundledFfmpeg {
    program: PathBuf,
}

impl BundledFfmpeg {
    pub fn new(resource_dir: &Path) -> Self {
        Self { program: resource_dir.join(NATIVE_DIR).join(FFMPEG_FILE) }
    }
}

impl FfmpegLocator for BundledFfmpeg {
    fn locate(&self) -> Result<PathBuf, FfmpegUnavailable> {
        let unavailable = |problem| FfmpegUnavailable { problem, fix: REINSTALL };
        if !self.program.is_file() {
            return Err(unavailable(FfmpegProblem::NotFound));
        }
        probe(&self.program, quiet_command).map_err(unavailable)?;
        Ok(self.program.clone())
    }
}

/// A program without a window of its own.
pub fn quiet_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// The folder the app was started from: names without a folder are looked up there.
pub fn start_folder() -> PathBuf {
    std::env::current_dir().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_missing_bundled_ffmpeg_asks_for_a_reinstall() {
        let resources = tempfile::tempdir().unwrap();

        let unavailable = BundledFfmpeg::new(resources.path()).locate().unwrap_err();

        assert_eq!(unavailable.problem, FfmpegProblem::NotFound);
        assert!(unavailable.to_string().contains("reinstall Lectrice"));
    }

    #[test]
    fn a_bundled_file_that_isnt_a_program_is_not_runnable() {
        let resources = tempfile::tempdir().unwrap();
        let program = resources.path().join(NATIVE_DIR).join(FFMPEG_FILE);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, b"not a program").unwrap();

        assert_eq!(BundledFfmpeg::new(resources.path()).locate().unwrap_err().problem, FfmpegProblem::NotRunnable { program });
    }
}
