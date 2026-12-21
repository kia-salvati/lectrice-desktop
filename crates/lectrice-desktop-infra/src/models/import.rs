//! The import job, for installs without the network: a model archive (identified by its size and SHA-256) or an
//! unpacked bundle folder (identified by its model file and the digest of its kept files).

use std::fs::{self, File};
use std::path::Path;

use lectrice_domain::{AppError, ErrorName};
use sha2::Digest;
use tracing::info;

use super::files::unreadable;
use super::installer::{InstallState, InstallStep, Outcome, Shared};
use super::manifest::Bundle;
use super::store::InstallSource;
use super::unpack::first_folder;
use crate::fs_util::hash_reader;
use crate::hex;

const SERVICE: &str = "model_import";
const PICKED: &str = "the picked file or folder";

pub(super) fn run(shared: &Shared, path: &Path) -> Outcome {
    shared.publish(InstallState::Checking { bundle_id: None, source: InstallSource::Import });
    let state = match fs::metadata(path) {
        Ok(metadata) if metadata.is_dir() => import_folder(shared, path),
        Ok(metadata) => import_archive(shared, path, metadata.len()),
        Err(error) => refused(&unreadable(PICKED, error)),
    };
    Outcome::Done(state)
}

fn import_archive(shared: &Shared, path: &Path, bytes: u64) -> InstallState {
    if !shared.manifest.bundles.iter().any(|bundle| bundle.archive_bytes == bytes) {
        return unknown_archive(shared, path, format!("no model archive has {bytes} bytes"));
    }
    let sha256 = match sha256_of(path) {
        Ok(sha256) => sha256,
        Err(error) => return refused(&error),
    };
    let Some(bundle) = shared.manifest.bundles.iter().find(|bundle| bundle.archive_bytes == bytes && bundle.archive_sha256 == sha256) else {
        return unknown_archive(shared, path, "the archive's SHA-256 matches no model".into());
    };
    info!(service = SERVICE, bundle_id = %bundle.id, "Model archive identified");
    if shared.stop_requested() {
        return InstallState::Idle;
    }
    if shared.store.installed(bundle).is_some() {
        return already_installed(bundle);
    }
    shared.publish(InstallState::Checking { bundle_id: Some(bundle.id.clone()), source: InstallSource::Import });
    if let Err(no_space) = shared.check_space(bundle, InstallSource::Import, shared.space_needed(bundle, 0)) {
        return no_space;
    }
    shared.install_archive(bundle, path, InstallSource::Import)
}

/// A file that begins like one of the archives is a cut-off or damaged copy of it: the refusal names that bundle.
fn unknown_archive(shared: &Shared, path: &Path, detail: String) -> InstallState {
    let root = first_folder(path);
    let copied = shared.manifest.bundles.iter().find(|bundle| root.as_deref() == Some(bundle.archive_root.as_str()));
    let bundle_id = copied.map(|bundle| bundle.id.clone());
    info!(service = SERVICE, bundle_id, detail, "Model import refused: not a whole model archive");
    InstallState::Failed { bundle_id, source: InstallSource::Import, step: InstallStep::Check, error: ErrorName::ModelChecksumMismatch }
}

/// Tries each bundle whose single files are all in the folder (several bundles share the model file name).
fn import_folder(shared: &Shared, folder: &Path) -> InstallState {
    let has_files = |bundle: &&Bundle| shared.manifest.required_files(bundle).all(|file| folder.join(file).is_file());
    let candidates: Vec<&Bundle> = shared.manifest.bundles.iter().filter(has_files).collect();
    for bundle in candidates {
        if shared.stop_requested() {
            return InstallState::Idle;
        }
        if let Err(no_space) = shared.check_space(bundle, InstallSource::Import, shared.space_needed(bundle, 0)) {
            return no_space;
        }
        match shared.install_folder(bundle, folder) {
            Ok(state) => return state,
            Err(error) if error.primary() == ErrorName::ModelChecksumMismatch => {
                info!(service = SERVICE, bundle_id = %bundle.id, detail = error.detail().unwrap_or_default(), "The folder isn't this bundle");
            }
            Err(error) if error.primary() == ErrorName::RequestCancelled => return InstallState::Idle,
            Err(error) => return shared.failed(bundle, InstallSource::Import, InstallStep::Unpack, &error),
        }
    }
    not_a_model("the folder holds no known bundle".into())
}

fn sha256_of(path: &Path) -> Result<String, AppError> {
    let mut file = File::open(path).map_err(|error| unreadable(PICKED, error))?;
    let (hasher, _) = hash_reader(&mut file).map_err(|error| unreadable(PICKED, error))?;
    Ok(hex::encode(&hasher.finalize()))
}

/// Installing it again would change nothing: the screen says so.
pub(super) fn already_installed(bundle: &Bundle) -> InstallState {
    info!(service = SERVICE, bundle_id = %bundle.id, "Imported model is installed already; nothing changed");
    InstallState::AlreadyInstalled { bundle_id: bundle.id.clone() }
}

fn not_a_model(detail: String) -> InstallState {
    refused(&AppError::new(ErrorName::ModelChecksumMismatch).with_detail(detail))
}

/// Before the bundle is known.
fn refused(error: &AppError) -> InstallState {
    info!(service = SERVICE, error = %error, "Model import refused");
    InstallState::Failed { bundle_id: None, source: InstallSource::Import, step: InstallStep::Check, error: error.primary() }
}
