//! A tiny fake bundle (made-up bytes, no real model) and its `.tar.bz2`, with a manifest that pins them.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use bzip2::Compression;
use bzip2::write::BzEncoder;
use sha2::{Digest, Sha256};
use tar::{Builder, EntryType, Header};

use super::files::FilesDigest;
use super::manifest::{Bundle, Manifest, ModelVariant};
use crate::hex::encode as hex;

pub const ROOT: &str = "fake-bundle";
pub const BUNDLE_ID: &str = "fake-fp32";
const ENGINE_ID: &str = "fake-engine";
const MODEL_FILE: &str = "model.onnx";
/// Several bzip2 blocks (100 KB each here), so a cut copy still has a readable start, like the real archives.
const MODEL_BYTES: usize = 256 * 1024;
const ARCHIVE_FILE: &str = "fake.tar.bz2";
pub const URL: &str = "https://models.invalid/fake.tar.bz2";
const FILE_MODE: u32 = 0o644;

/// Entries that make an archive unsafe.
#[derive(Clone, Copy)]
pub enum Extra {
    ParentDir,
    Symlink,
}

pub struct FakeBundleFiles;

impl FakeBundleFiles {
    /// In the archive and the folder, never kept.
    pub const SKIPPED: &str = "lexicon-zh.txt";

    /// The kept files: the real names, made-up bytes.
    pub fn kept() -> Vec<(String, Vec<u8>)> {
        let shared = Manifest::builtin().unwrap().shared_files;
        let mut files = vec![(MODEL_FILE.to_string(), noise(MODEL_BYTES))];
        files.extend(shared.into_iter().map(|name| {
            let bytes = format!("fake {name}\n").into_bytes();
            (name, bytes)
        }));
        files.push(("espeak-ng-data/phontab".into(), b"fake phontab".to_vec()));
        files.push(("espeak-ng-data/voices/en".into(), b"fake voice".to_vec()));
        files
    }

    /// The bundle as an unpacked folder (plus a file that isn't kept).
    pub fn write(dir: PathBuf) -> PathBuf {
        for (name, bytes) in Self::kept().into_iter().chain([(Self::SKIPPED.to_string(), b"skip".to_vec())]) {
            let path = dir.join(&name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        dir
    }
}

/// Bytes that don't compress much, so the archive spans several chunks.
fn noise(len: usize) -> Vec<u8> {
    let mut state: u32 = 0x2545_f491;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect()
}

pub fn fake_archive(extra: &[Extra]) -> Vec<u8> {
    let mut builder = Builder::new(BzEncoder::new(Vec::new(), Compression::fast()));
    for (name, bytes) in FakeBundleFiles::kept().into_iter().chain([(FakeBundleFiles::SKIPPED.to_string(), b"skip".to_vec())]) {
        let mut header = Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(FILE_MODE);
        header.set_mtime(0);
        builder.append_data(&mut header, format!("{ROOT}/{name}"), bytes.as_slice()).unwrap();
    }
    for item in extra {
        let mut header = Header::new_gnu();
        header.set_mode(FILE_MODE);
        header.set_mtime(0);
        match item {
            Extra::ParentDir => {
                // `set_path` refuses `..`, so the name goes into the raw header.
                let name = b"../escaped";
                header.as_old_mut().name[..name.len()].copy_from_slice(name);
                header.set_size(1);
                header.set_cksum();
                builder.append(&header, &b"x"[..]).unwrap();
            }
            Extra::Symlink => {
                header.set_entry_type(EntryType::Symlink);
                header.set_size(0);
                builder.append_link(&mut header, format!("{ROOT}/espeak-ng-data/link"), "/etc/hostname").unwrap();
            }
        }
    }
    let mut encoder = builder.into_inner().unwrap();
    encoder.flush().unwrap();
    encoder.finish().unwrap()
}

pub fn write_archive(dir: &Path, bytes: &[u8]) -> PathBuf {
    let path = dir.join(ARCHIVE_FILE);
    fs::write(&path, bytes).unwrap();
    path
}

/// Pins [`fake_archive`] without extras, like the built-in manifest pins the real archives.
pub fn fake_manifest() -> Manifest {
    manifest_for(&fake_archive(&[]))
}

pub fn manifest_for(archive: &[u8]) -> Manifest {
    let builtin = Manifest::builtin().unwrap();
    let mut digest = FilesDigest::default();
    let mut installed_bytes = 0;
    for (name, bytes) in FakeBundleFiles::kept() {
        installed_bytes += bytes.len() as u64;
        digest.add(&name, bytes.len() as u64, &hex(&Sha256::digest(&bytes)));
    }
    let bundle = Bundle {
        id: BUNDLE_ID.into(),
        variant: ModelVariant::Fp32,
        name: "Fake".into(),
        model_name: "Test Model v1".into(),
        build_name: "original".into(),
        engine_id: ENGINE_ID.into(),
        archive_name: ARCHIVE_FILE.into(),
        url: Some(URL.into()),
        previous_url: None,
        archive_bytes: archive.len() as u64,
        archive_sha256: hex(&Sha256::digest(archive)),
        archive_root: ROOT.into(),
        installed_bytes,
        files_sha256: digest.finish(),
        model_file: MODEL_FILE.into(),
        extra_files: Vec::new(),
        retired: false,
    };
    Manifest { bundles: vec![bundle], shared_files: builtin.shared_files, shared_folders: builtin.shared_folders }
}
