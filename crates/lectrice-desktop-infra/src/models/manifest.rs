//! The voice-model bundles the app knows, compiled in. The app trusts only these sizes and hashes.

use serde::{Deserialize, Serialize};

use lectrice_domain::{AppError, AppResult, ErrorName};

const BUILTIN: &str = include_str!("manifest.json");
/// The page where the bundles can be downloaded by hand ("Import a model…").
pub const MODEL_DOWNLOADS_PAGE: &str = "https://github.com/kia-salvati/lectrice/releases?q=Kokoro-82M&expanded=true";
const PATH_SEPARATOR: char = '/';

/// Which build of Kokoro a bundle holds. `Fp32` is the official model file; the others are named `model.int8.onnx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelVariant {
    /// Lectrice's own: 39 vocoder layers run in int8.
    Fast,
    /// The official sherpa-onnx fp32 model.
    Fp32,
    /// Lectrice's own: smaller stored weights, fp32 maths.
    Small,
    /// The official sherpa-onnx int8 model (dynamic quantization; retired, kept for existing installs).
    Int8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub id: String,
    pub variant: ModelVariant,
    /// The name the UI shows ("Full quality").
    pub name: String,
    /// The model itself, shown under the name ("Kokoro 82M v1.0").
    pub model_name: String,
    /// Which build of that model it is ("original, 32-bit").
    pub build_name: String,
    /// What the engine reports for this bundle: the key of its cached clips and of its exports, so models never mix.
    pub engine_id: String,
    pub archive_name: String,
    /// `None`: nobody offers this exact file any more. Installed copies and imports keep working.
    pub url: Option<String>,
    /// Where app versions that didn't note the address of a partial download ([`super::store`]) loaded this archive from.
    pub previous_url: Option<String>,
    pub archive_bytes: u64,
    pub archive_sha256: String,
    /// The folder at the top of the archive; every kept entry is inside it.
    pub archive_root: String,
    /// The size of the kept files, i.e. the installed bundle.
    pub installed_bytes: u64,
    /// The digest of the kept files ([`super::files::FilesDigest`]), for imports of an unpacked folder.
    pub files_sha256: String,
    pub model_file: String,
    /// Files kept from this bundle only, next to the shared ones (our bundles' `NOTICE`).
    #[serde(default)]
    pub extra_files: Vec<String>,
    /// No longer offered: shown only while installed or partly downloaded, so existing installs keep working.
    #[serde(default)]
    pub retired: bool,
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
            || bundle.extra_files.iter().any(|file| file == path)
            || self.shared_files.iter().any(|file| file == path)
            || self.shared_folders.iter().any(|folder| path.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with(PATH_SEPARATOR)))
    }

    /// The single files every installed bundle must have.
    pub fn required_files<'a>(&'a self, bundle: &'a Bundle) -> impl Iterator<Item = &'a str> {
        std::iter::once(bundle.model_file.as_str()).chain(bundle.extra_files.iter().map(String::as_str)).chain(self.shared_files.iter().map(String::as_str))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: &str = "kokoro-en-v1_0-fast";
    const FP32: &str = "kokoro-en-v1_0-fp32";
    const SMALL: &str = "kokoro-en-v1_0-small";
    const INT8: &str = "kokoro-en-v1_0-int8";
    /// Our own releases only: a file of another project can be replaced at any time, and then no download passes the check.
    const OUR_RELEASES: &str = "https://github.com/kia-salvati/lectrice/releases/download/";

    #[test]
    fn the_builtin_manifest_offers_fast_first_and_keeps_the_old_int8_retired() {
        let manifest = Manifest::builtin().unwrap();

        let offered: Vec<(&str, ModelVariant)> =
            manifest.bundles.iter().filter(|bundle| !bundle.retired).map(|bundle| (bundle.id.as_str(), bundle.variant)).collect();
        assert_eq!(offered, [(FAST, ModelVariant::Fast), (FP32, ModelVariant::Fp32), (SMALL, ModelVariant::Small)]);
        assert!(manifest.bundle(INT8).unwrap().retired);
        assert_eq!(manifest.bundle(INT8).unwrap().variant, ModelVariant::Int8);
    }

    #[test]
    fn every_bundle_has_full_hashes_and_its_own_ids_and_the_offered_ones_our_address() {
        let manifest = Manifest::builtin().unwrap();

        for bundle in &manifest.bundles {
            assert_eq!(bundle.archive_sha256.len(), 64);
            assert_eq!(bundle.files_sha256.len(), 64);
            assert_eq!(bundle.url.is_none(), bundle.retired, "{}", bundle.id);
            assert!(bundle.url.iter().all(|url| url.starts_with(OUR_RELEASES) && url.ends_with(&bundle.archive_name)), "{:?}", bundle.url);
            let same_ids = manifest.bundles.iter().filter(|other| other.id == bundle.id || other.engine_id == bundle.engine_id).count();
            assert_eq!(same_ids, 1, "{}", bundle.id);
        }
    }

    #[test]
    fn every_bundle_says_which_model_and_build_it_is() {
        let manifest = Manifest::builtin().unwrap();

        for bundle in &manifest.bundles {
            assert!(!bundle.model_name.is_empty() && !bundle.build_name.is_empty(), "{}", bundle.id);
            let same_line = manifest.bundles.iter().filter(|other| (&other.model_name, &other.build_name) == (&bundle.model_name, &bundle.build_name)).count();
            assert_eq!(same_line, 1, "{}", bundle.id);
        }
    }

    #[test]
    fn our_bundles_keep_and_require_their_notice() {
        let manifest = Manifest::builtin().unwrap();

        for id in [FAST, SMALL] {
            let bundle = manifest.bundle(id).unwrap();
            assert!(manifest.keeps(bundle, "NOTICE"), "{id}");
            assert!(manifest.required_files(bundle).any(|file| file == "NOTICE"), "{id}");
        }
        assert!(!manifest.keeps(manifest.bundle(FP32).unwrap(), "NOTICE"));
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
