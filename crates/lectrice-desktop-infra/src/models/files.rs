//! Copying the kept files of an unpacked bundle folder (the "import a folder" path), with the digest that identifies
//! them: SHA-256 over one line `<sha256 hex>  <bytes>  <path>\n` per file, sorted by path.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path};

use lectrice_domain::{AppError, AppResult, ErrorName};
use sha2::{Digest, Sha256};

use super::manifest::{Bundle, Manifest};
use crate::fs_util::io_error;
use crate::hex;

const COPY_BUFFER_BYTES: usize = 1024 * 1024;
const PATH_SEPARATOR: &str = "/";

#[derive(Default)]
pub struct FilesDigest {
    lines: Vec<(String, String)>,
}

impl FilesDigest {
    pub fn add(&mut self, path: &str, bytes: u64, sha256: &str) {
        self.lines.push((path.to_string(), format!("{sha256}  {bytes}  {path}\n")));
    }

    pub fn finish(mut self) -> String {
        self.lines.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
        let mut hasher = Sha256::new();
        for (_, line) in &self.lines {
            hasher.update(line.as_bytes());
        }
        hex::encode(&hasher.finalize())
    }
}

/// What [`copy_kept_files`] copied.
pub struct CopiedFiles {
    pub digest: String,
    pub bytes: u64,
}

/// Copies `bundle`'s kept files from `source` (a bundle folder) into `target`, hashing them on the way.
/// `FileUnreadable` when a file can't be read, `ModelChecksumMismatch` when a required file is missing or a kept
/// path is a link (never followed).
/// `stop` is asked before each file; `RequestCancelled` when it says yes.
pub fn copy_kept_files(source: &Path, manifest: &Manifest, bundle: &Bundle, target: &Path, stop: Stop<'_>) -> AppResult<CopiedFiles> {
    let mut digest = FilesDigest::default();
    let mut bytes = 0;
    for file in manifest.required_files(bundle) {
        bytes += copy_one(source, file, target, &mut digest, stop)?;
    }
    for folder in &manifest.shared_folders {
        let mut pending = vec![folder.clone()];
        while let Some(relative) = pending.pop() {
            let dir = source.join(&relative);
            for entry in fs::read_dir(&dir).map_err(|error| unreadable(&relative, error))? {
                let entry = entry.map_err(|error| unreadable(&relative, error))?;
                let name = entry.file_name().into_string().map_err(|_| not_a_model(format!("a file name in {relative} isn't UTF-8")))?;
                let child = format!("{relative}{PATH_SEPARATOR}{name}");
                let kind = entry.file_type().map_err(|error| unreadable(&child, error))?;
                if kind.is_dir() {
                    pending.push(child);
                } else {
                    bytes += copy_one(source, &child, target, &mut digest, stop)?;
                }
            }
        }
    }
    Ok(CopiedFiles { digest: digest.finish(), bytes })
}

fn copy_one(source: &Path, relative: &str, target: &Path, digest: &mut FilesDigest, stop: Stop<'_>) -> AppResult<u64> {
    if stop() {
        return Err(cancelled());
    }
    let from = source.join(relative);
    let metadata = fs::symlink_metadata(&from).map_err(|_| not_a_model(format!("{relative} is missing")))?;
    if !metadata.is_file() {
        return Err(not_a_model(format!("{relative} is not a plain file")));
    }
    let mut reader = File::open(&from).map_err(|error| unreadable(relative, error))?;
    let mut writer = create_file(target, relative)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; COPY_BUFFER_BYTES];
    let mut copied = 0;
    loop {
        let read = reader.read(&mut buffer).map_err(|error| unreadable(relative, error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        writer.write_all(&buffer[..read]).map_err(|error| io_error(error, format!("cannot write {relative}")))?;
        copied += read as u64;
    }
    writer.sync_all().map_err(|error| io_error(error, format!("cannot write {relative}")))?;
    digest.add(relative, copied, &hex::encode(&hasher.finalize()));
    Ok(copied)
}

/// Creates `target/relative` with its folders. `relative` must be plain names only.
pub fn create_file(target: &Path, relative: &str) -> AppResult<File> {
    let relative_path = Path::new(relative);
    if !relative_path.components().all(|component| matches!(component, Component::Normal(_))) {
        return Err(not_a_model(format!("unsafe path {relative:?}")));
    }
    let path = target.join(relative_path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| io_error(error, format!("cannot create {}", parent.display())))?;
    }
    File::create(&path).map_err(|error| io_error(error, format!("cannot create {}", path.display())))
}

/// The registry's "damaged / not a voice model" name.
/// Asked during a long copy or unpack: the user cancelled the import.
pub type Stop<'a> = &'a dyn Fn() -> bool;

pub fn cancelled() -> AppError {
    AppError::new(ErrorName::RequestCancelled).with_detail("the model import was cancelled")
}

pub fn not_a_model(detail: String) -> AppError {
    AppError::new(ErrorName::ModelChecksumMismatch).with_detail(detail)
}

/// `what` is a path inside the bundle or a description, never the user's own path (it can name a book).
pub fn unreadable(what: &str, error: io::Error) -> AppError {
    AppError::new(ErrorName::FileUnreadable).with_detail(format!("cannot read {what}")).with_source(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::test_fixtures::{FakeBundleFiles, fake_manifest};

    #[test]
    fn copies_only_the_kept_files_and_gives_the_manifest_digest() {
        let root = tempfile::tempdir().unwrap();
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        let source = FakeBundleFiles::write(root.path().join("source"));
        let target = root.path().join("target");

        let copied = copy_kept_files(&source, &manifest, bundle, &target, &|| false).unwrap();

        assert_eq!(copied.digest, bundle.files_sha256);
        assert_eq!(copied.bytes, bundle.installed_bytes);
        assert!(target.join("espeak-ng-data/voices/en").is_file());
        assert!(!target.join(FakeBundleFiles::SKIPPED).exists());
    }

    #[test]
    fn a_missing_required_file_is_not_a_model() {
        let root = tempfile::tempdir().unwrap();
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        let source = FakeBundleFiles::write(root.path().join("source"));
        fs::remove_file(source.join("voices.bin")).unwrap();

        let error = copy_kept_files(&source, &manifest, bundle, &root.path().join("target"), &|| false).err().unwrap();

        assert_eq!(error.primary(), ErrorName::ModelChecksumMismatch);
    }

    #[cfg(unix)]
    #[test]
    fn a_kept_link_is_refused_and_never_followed() {
        let root = tempfile::tempdir().unwrap();
        let manifest = fake_manifest();
        let bundle = &manifest.bundles[0];
        let source = FakeBundleFiles::write(root.path().join("source"));
        fs::remove_file(source.join("tokens.txt")).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", source.join("tokens.txt")).unwrap();

        let error = copy_kept_files(&source, &manifest, bundle, &root.path().join("target"), &|| false).err().unwrap();

        assert_eq!(error.primary(), ErrorName::ModelChecksumMismatch);
    }

    #[test]
    fn unsafe_relative_paths_are_refused() {
        let root = tempfile::tempdir().unwrap();

        for path in ["../x", "/etc/x", "a/../../x"] {
            assert_eq!(create_file(root.path(), path).err().unwrap().primary(), ErrorName::ModelChecksumMismatch, "{path}");
        }
    }
}
