//! Unpacks the kept entries of a checked `.tar.bz2` model archive. Any entry that is a link or whose path leaves the
//! archive (absolute, `..`) refuses the whole archive.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path};

use bzip2::read::BzDecoder;
use lectrice_domain::{AppError, AppResult, ErrorName};
use tar::{Archive, EntryType};

use super::files::{Stop, cancelled, create_file, not_a_model, unreadable};
use super::manifest::{Bundle, Manifest};
use crate::fs_util::{io_error, is_out_of_space};

const PATH_SEPARATOR: &str = "/";
const ARCHIVE: &str = "the model archive";
/// More than any real first entry's headers; a made-up file can't unpack more than this before it is refused.
const FIRST_ENTRY_MAX_BYTES: u64 = 64 * 1024;
/// A cancel is noticed after at most this much more is unpacked.
const STOP_CHECK_BYTES: usize = 4 * 1024 * 1024;

/// Returns the bytes written. `Internal` when a checked archive lacks a required file (a manifest mistake);
/// `RequestCancelled` when `stop` says yes (it is asked every few megabytes).
pub fn unpack_archive(archive: &Path, manifest: &Manifest, bundle: &Bundle, target: &Path, stop: Stop<'_>) -> AppResult<u64> {
    let file = File::open(archive).map_err(|error| unreadable(ARCHIVE, error))?;
    let mut entries = Archive::new(BzDecoder::new(BufReader::new(file)));
    let mut written = 0;
    for entry in entries.entries().map_err(|error| unreadable(ARCHIVE, error))? {
        let mut entry = entry.map_err(|error| unreadable(ARCHIVE, error))?;
        let path = entry.path().map_err(|error| unreadable(ARCHIVE, error))?.into_owned();
        let kind = entry.header().entry_type();
        if kind.is_symlink() || kind.is_hard_link() {
            return Err(not_a_model(format!("the archive has a link: {}", path.display())));
        }
        let Some(relative) = inside_root(&path, &bundle.archive_root)? else { continue };
        if kind != EntryType::Regular || !manifest.keeps(bundle, &relative) {
            continue;
        }
        let mut output = create_file(target, &relative)?;
        written +=
            copy_until_stopped(&mut entry, &mut output, stop).map_err(|error| if stop() { cancelled() } else { write_or_read_error(error, &relative) })?;
        output.sync_all().map_err(|error| io_error(error, format!("cannot write {relative}")))?;
    }
    check_required(target, manifest, bundle)?;
    Ok(written)
}

/// The top folder of an unchecked archive's first entry, from its first bytes only; `None` when it isn't a readable
/// `.tar.bz2`.
pub fn first_folder(archive: &Path) -> Option<String> {
    let unpacked = BzDecoder::new(BufReader::new(File::open(archive).ok()?)).take(FIRST_ENTRY_MAX_BYTES);
    let mut entries = Archive::new(unpacked);
    let first = entries.entries().ok()?.next()?.ok()?;
    let path = first.path().ok()?;
    path.components().find_map(|component| match component {
        Component::Normal(name) => name.to_str().map(str::to_string),
        _ => None,
    })
}

/// The path below the archive's root folder, `/`-separated; `None` for the root itself and anything outside it.
fn inside_root(path: &Path, root: &str) -> AppResult<Option<String>> {
    let mut names = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => names.push(name.to_str().ok_or_else(|| not_a_model(format!("a path in the archive isn't UTF-8: {}", path.display())))?),
            Component::CurDir => {}
            _ => return Err(not_a_model(format!("the archive has an unsafe path: {}", path.display()))),
        }
    }
    Ok(match names.split_first() {
        Some((first, rest)) if *first == root && !rest.is_empty() => Some(rest.join(PATH_SEPARATOR)),
        _ => None,
    })
}

fn check_required(target: &Path, manifest: &Manifest, bundle: &Bundle) -> AppResult<()> {
    let missing: Vec<&str> = manifest.required_files(bundle).filter(|file| !target.join(file).is_file()).collect();
    let missing_folders: Vec<&str> = manifest.shared_folders.iter().map(String::as_str).filter(|folder| !target.join(folder).is_dir()).collect();
    if missing.is_empty() && missing_folders.is_empty() {
        return Ok(());
    }
    Err(AppError::new(ErrorName::Internal).with_detail(format!("bundle {} unpacked without {:?}", bundle.id, [missing, missing_folders].concat())))
}

/// `io::copy` that stops between chunks when `stop` says yes.
fn copy_until_stopped(from: &mut impl Read, to: &mut impl Write, stop: Stop<'_>) -> io::Result<u64> {
    let mut buffer = vec![0; STOP_CHECK_BYTES];
    let mut copied = 0;
    loop {
        if stop() {
            return Err(io::Error::other("cancelled"));
        }
        let read = from.read(&mut buffer)?;
        if read == 0 {
            return Ok(copied);
        }
        to.write_all(&buffer[..read])?;
        copied += read as u64;
    }
}

/// A decode error means the archive is bad; a write error is about the disk.
fn write_or_read_error(error: io::Error, relative: &str) -> AppError {
    if is_out_of_space(&error) {
        return io_error(error, format!("cannot write {relative}"));
    }
    AppError::new(ErrorName::FileUnreadable).with_detail(format!("cannot unpack {relative}")).with_source(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::test_fixtures::{Extra, FakeBundleFiles, ROOT, fake_archive, fake_manifest, write_archive};

    fn unpack(extra: &[Extra]) -> (tempfile::TempDir, AppResult<u64>) {
        let root = tempfile::tempdir().unwrap();
        let manifest = fake_manifest();
        let archive = write_archive(root.path(), &fake_archive(extra));
        let target = root.path().join("target");
        let result = unpack_archive(&archive, &manifest, &manifest.bundles[0], &target, &|| false);
        (root, result)
    }

    #[test]
    fn unpacks_only_the_kept_files() {
        let (root, written) = unpack(&[]);

        let manifest = fake_manifest();
        assert_eq!(written.unwrap(), manifest.bundles[0].installed_bytes);
        let target = root.path().join("target");
        assert!(target.join("model.onnx").is_file() && target.join("espeak-ng-data/voices/en").is_file());
        assert!(!target.join(FakeBundleFiles::SKIPPED).exists());
    }

    #[test]
    fn a_parent_dir_entry_refuses_the_archive() {
        let (root, result) = unpack(&[Extra::ParentDir]);

        assert_eq!(result.unwrap_err().primary(), ErrorName::ModelChecksumMismatch);
        assert!(!root.path().join("escaped").exists());
    }

    #[test]
    fn a_symlink_entry_refuses_the_archive() {
        let (_root, result) = unpack(&[Extra::Symlink]);

        assert_eq!(result.unwrap_err().primary(), ErrorName::ModelChecksumMismatch);
    }

    #[test]
    fn paths_are_taken_below_the_root_folder_only() {
        assert_eq!(inside_root(Path::new(&format!("./{ROOT}/espeak-ng-data/x")), ROOT).unwrap().as_deref(), Some("espeak-ng-data/x"));
        assert_eq!(inside_root(Path::new(ROOT), ROOT).unwrap(), None);
        assert_eq!(inside_root(Path::new("other/x"), ROOT).unwrap(), None);
        assert!(inside_root(Path::new("/abs/x"), ROOT).is_err());
    }

    #[test]
    fn a_cancel_stops_the_unpack() {
        let root = tempfile::tempdir().unwrap();
        let manifest = fake_manifest();
        let archive = write_archive(root.path(), &fake_archive(&[]));
        let target = root.path().join("target");
        let error = unpack_archive(&archive, &manifest, &manifest.bundles[0], &target, &|| true).unwrap_err();
        assert_eq!(error.primary(), ErrorName::RequestCancelled);
    }
}
