//! The voice model: the compiled-in manifest, the installer (download, import, checks, unpack) and the folder it
//! installs into. The network sits behind [`ModelSource`], free space behind [`FreeSpace`].

mod download;
pub mod files;
pub mod http;
mod import;
pub mod installer;
pub mod manifest;
pub mod prefs;
pub mod source;
pub mod space;
pub mod store;
#[cfg(test)]
mod test_fixtures;
#[cfg(test)]
mod test_server;
mod unpack;

pub use http::{HttpModelSource, HttpSettings};
pub use installer::{InstallObserver, InstallState, InstallStep, InstallerDeps, InstallerSettings, ModelInstaller, WaitReason};
pub use manifest::{Bundle, Manifest, ModelVariant};
pub use prefs::{ModelPrefs, PrefsStore};
pub use source::{Answer, ModelSource, ModelStream, NetworkFault, Opened, SourceError};
pub use space::{DiskFreeSpace, FreeSpace};
pub use store::{BundleStore, InstallSource, InstalledRecord};
