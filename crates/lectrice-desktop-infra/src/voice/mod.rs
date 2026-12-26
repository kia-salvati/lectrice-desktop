//! The app's side of the voice program (`lectrice-desktop-voice`): an engine like any other to everything above it, while the
//! speech library works in a process of its own. Whatever happens there, a sentence is answered or refused, and the app goes on.
//!
//! - [`launcher`]: starting and ending the program.
//! - `process`: one running program, asked with a time limit.
//! - `deaths`: how often it may break.
//! - [`engine`]: the tries. One program speaks on one device; when there is a choice of devices, another one's program stands
//!   between the last try and `VoiceDeps::on_lost`.

mod deaths;
pub mod engine;
pub mod launcher;
mod process;

pub use engine::{IsolatedSpeechEngine, VoiceDeps, VoiceFacts, VoiceLimits};
pub use launcher::{Ending, OnStarted, StartProblem, VoiceControl, VoiceLauncher, VoicePipes, VoiceProgram};

/// Why there is no voice, as far as it is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceTrouble {
    /// Too little is free to load it.
    Memory,
    /// They are missing, or it breaks while it loads them.
    VoiceFiles,
    /// The program isn't there, can't be started or is of another build.
    Program,
    /// It starts, and breaks again and again.
    Unknown,
}
