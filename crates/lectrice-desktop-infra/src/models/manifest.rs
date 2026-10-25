//! The voice-model bundles the app knows, compiled in. The app trusts only these sizes and hashes.

use serde::{Deserialize, Serialize};

use lectrice_domain::{AppError, AppResult, ErrorName};

const BUILTIN: &str = include_str!("manifest.json");
const PATH_SEPARATOR: char = '/';

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelVariant {
    Fp32,
    Int8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub id: String,
    pub variant: ModelVariant,
    /// The name the UI shows ("Full quality").
    pub name: String,
    pub archive_name: String,
    pub url: String,
    pub archive_bytes: u64,
    pub archive_sha256: String,
    /// The folder at the top of the archive; every kept entry is inside it.
    pub archive_root: String,
    /// The size of the kept files, i.e. the installed bundle.
    pub installed_bytes: u64,
    /// The digest of the kept files ([`super::files::FilesDigest`]), for imports of an unpacked folder.
    pub files_sha256: String,
    pub model_file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub bundles: Vec<Bundle>,
    /// Kept from every bundle, next to its model file.
    pub shared_files: Vec<String>,
    /// Kept from every bundle with everything inside them.
    pub shared_folders: Vec<String>,
}

impl Manifest {
    pub fn builtin() -> AppResult<Self> {
        serde_json::from_str(BUILTIN)
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("the built-in model manifest is invalid").with_source(error))
    }

    /// `RequestInvalid` for an id the app doesn't know.
    pub fn bundle(&self, id: &str) -> AppResult<&Bundle> {
        self.bundles
            .iter()
            .find(|bundle| bundle.id == id)
            .ok_or_else(|| AppError::new(ErrorName::RequestInvalid).with_detail(format!("unknown model bundle {id:?}")))
    }

    /// Whether a path inside a bundle (`/`-separated, relative) is one of the files the app keeps.
    pub fn keeps(&self, bundle: &Bundle, path: &str) -> bool {
        path == bundle.model_file
            || self.shared_files.iter().any(|file| file == path)
            || self.shared_folders.iter().any(|folder| path.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with(PATH_SEPARATOR)))
    }

    /// The single files every installed bundle must have.
    pub fn required_files<'a>(&'a self, bundle: &'a Bundle) -> impl Iterator<Item = &'a str> {
        std::iter::once(bundle.model_file.as_str()).chain(self.shared_files.iter().map(String::as_str))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP32: &str = "kokoro-en-v1_0-fp32";
    const INT8: &str = "kokoro-en-v1_0-int8";

    #[test]
    fn the_builtin_manifest_has_both_bundles_with_full_hashes() {
        let manifest = Manifest::builtin().unwrap();

        assert_eq!(manifest.bundle(FP32).unwrap().variant, ModelVariant::Fp32);
        assert_eq!(manifest.bundle(INT8).unwrap().variant, ModelVariant::Int8);
        for bundle in &manifest.bundles {
            assert_eq!(bundle.archive_sha256.len(), 64);
            assert_eq!(bundle.files_sha256.len(), 64);
            assert!(bundle.url.starts_with("https://github.com/k2-fsa/sherpa-onnx/releases/download/"));
            assert!(bundle.url.ends_with(&bundle.archive_name));
        }
    }

    #[test]
    fn an_unknown_bundle_is_an_invalid_request() {
        assert_eq!(Manifest::builtin().unwrap().bundle("other").unwrap_err().primary(), ErrorName::RequestInvalid);
    }

    #[test]
    fn keeps_the_model_the_shared_files_and_the_espeak_folder_only() {
        let manifest = Manifest::builtin().unwrap();
        let int8 = manifest.bundle(INT8).unwrap();

        for kept in ["model.int8.onnx", "voices.bin", "LICENSE", "espeak-ng-data/phontab", "espeak-ng-data/voices/!v/f1"] {
            assert!(manifest.keeps(int8, kept), "{kept}");
        }
        for skipped in ["model.onnx", "lexicon-zh.txt", "dict/jieba.dict.utf8", "espeak-ng-data", "espeak-ng-data-old/x"] {
            assert!(!manifest.keeps(int8, skipped), "{skipped}");
        }
    }
}
