//! The voice in a program of its own, `lectrice-voice`, beside the app. The speech library ends the program that uses it when a
//! voice file is damaged or an allocation fails; here that is never the app.
//!
//! [`protocol`] is what the app and the program say to each other. `program` is the program itself, behind the feature of
//! that name, so the app can speak to it without the speech library.

pub mod protocol;

#[cfg(feature = "program")]
mod confine;
#[cfg(feature = "program")]
pub mod program;

/// The program's name, without the system's `.exe`.
pub const PROGRAM_NAME: &str = "lectrice-voice";

/// The program's command line. Everything else comes as messages, because others can read a command line.
pub mod flags {
    /// Prints the build and ends.
    pub const VERSION: &str = "--version";
    /// The process that started the program, which it must not outlive.
    pub const PARENT: &str = "--parent-pid";
}
