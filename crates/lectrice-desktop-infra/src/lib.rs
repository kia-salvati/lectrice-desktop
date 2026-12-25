//! Desktop adapters that don't need Tauri, so their tests run anywhere. Per-OS code lives only in [`platform`].

pub mod bounded_worker;
pub mod dialog_folders;
pub mod exporter;
pub mod file_move;
pub mod folders;
pub mod fs_util;
pub mod hex;
pub mod library_owner;
pub mod licenses;
pub mod link;
pub mod logging;
pub mod models;
pub mod native;
pub mod pdf_reader;
pub mod platform;
pub mod speech;
pub mod voice;
pub mod window_theme;

pub use exporter::{SwappableExporter, UnavailableExporter};
pub use file_move::{Moved, move_file};
pub use folders::{BaseDirs, DesktopFolders};
pub use licenses::{LicenseBundle, LicenseText};
pub use pdf_reader::BlamingPdfReader;
pub use platform::{FfmpegLocator, FfmpegProblem, FfmpegUnavailable};
pub use speech::{BundleSpeechEngine, CpuGateTurns};
