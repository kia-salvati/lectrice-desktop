//! The license files the app ships in `<resources>/licenses/` (the bundle config and `scripts/licenses.sh` put them
//! there), read for the About page.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use lectrice_domain::{AppError, ErrorName};
use serde::{Deserialize, Serialize};
use tracing::warn;

const SERVICE: &str = "licenses";
const LICENSES_DIR: &str = "licenses";
const THIRD_PARTY_LIST: &str = "THIRD-PARTY-LICENSES.html";
const THIRD_PARTY_SUMMARY: &str = "third-party.json";
const TEXT_SEPARATOR: &str = "\n\n----------------------------------------\n\n";

/// The license texts the About page lists, one per row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LicenseText {
    Lectrice,
    Kokoro,
    SherpaOnnx,
    EspeakNg,
    Onnxruntime,
    Pdfium,
    Ffmpeg,
    Tauri,
    React,
}

impl LicenseText {
    const ALL: [Self; 9] =
        [Self::Lectrice, Self::Kokoro, Self::SherpaOnnx, Self::EspeakNg, Self::Onnxruntime, Self::Pdfium, Self::Ffmpeg, Self::Tauri, Self::React];

    /// Its files in the licenses folder, shown one after the other.
    const fn files(self) -> &'static [&'static str] {
        match self {
            Self::Lectrice => &["LICENSE-MIT.txt", "LICENSE-APACHE.txt"],
            Self::Kokoro => &["kokoro.txt", "LICENSE-APACHE.txt"],
            Self::SherpaOnnx => &["native/sherpa-onnx.txt"],
            Self::EspeakNg => &["GPL-3.0.txt"],
            Self::Onnxruntime => &["native/onnxruntime.txt"],
            Self::Pdfium => &["pdfium/LICENSE", "pdfium/licenses/pdfium.txt"],
            // Only the Windows bundle has FFmpeg.
            Self::Ffmpeg => &["FFmpeg-COPYING.LGPLv2.1.txt"],
            Self::Tauri => &["tauri.txt"],
            Self::React => &["react.txt"],
        }
    }
}

#[derive(Deserialize)]
struct ThirdPartySummary {
    packages: u32,
}

/// The licenses folder of one installed app.
#[derive(Debug, Clone)]
pub struct LicenseBundle {
    dir: PathBuf,
}

impl LicenseBundle {
    pub fn new(resource_dir: &Path) -> Self {
        Self { dir: resource_dir.join(LICENSES_DIR) }
    }

    /// The texts this bundle has; one with a missing file (FFmpeg on Linux) is left out.
    pub fn texts(&self) -> HashMap<LicenseText, String> {
        LicenseText::ALL.into_iter().filter_map(|text| self.read_all(text.files()).map(|joined| (text, joined))).collect()
    }

    /// How many Rust crates and npm packages the generated list names; `None` when it wasn't generated (dev builds).
    pub fn third_party_count(&self) -> Option<u32> {
        let summary = fs::read(self.dir.join(THIRD_PARTY_SUMMARY)).ok()?;
        serde_json::from_slice::<ThirdPartySummary>(&summary).ok().map(|summary| summary.packages)
    }

    /// The generated third-party license page.
    pub fn third_party_list(&self) -> Result<PathBuf, AppError> {
        let path = self.dir.join(THIRD_PARTY_LIST);
        if path.is_file() { Ok(path) } else { Err(AppError::new(ErrorName::Internal).with_detail("the third-party license list is not bundled")) }
    }

    fn read_all(&self, files: &[&str]) -> Option<String> {
        let texts = files.iter().map(|file| self.read(file)).collect::<Option<Vec<_>>>()?;
        Some(texts.join(TEXT_SEPARATOR))
    }

    fn read(&self, file: &str) -> Option<String> {
        match fs::read_to_string(self.dir.join(file)) {
            Ok(text) => Some(text.trim_end().to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                warn!(service = SERVICE, file, error = %error, "Cannot read a license file");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle_with(files: &[(&str, &str)]) -> (tempfile::TempDir, LicenseBundle) {
        let resources = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = resources.path().join(LICENSES_DIR).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let bundle = LicenseBundle::new(resources.path());
        (resources, bundle)
    }

    #[test]
    fn a_text_joins_its_files_in_order() {
        let (_resources, bundle) = bundle_with(&[("LICENSE-MIT.txt", "MIT\n"), ("LICENSE-APACHE.txt", "Apache\n")]);

        let texts = bundle.texts();

        assert_eq!(texts[&LicenseText::Lectrice], format!("MIT{TEXT_SEPARATOR}Apache"));
    }

    #[test]
    fn a_text_with_a_missing_file_is_left_out() {
        let (_resources, bundle) = bundle_with(&[("kokoro.txt", "Kokoro"), ("GPL-3.0.txt", "GPL")]);

        let texts = bundle.texts();

        assert_eq!(texts.keys().collect::<Vec<_>>(), vec![&LicenseText::EspeakNg]);
    }

    #[test]
    fn the_generated_list_and_its_count_are_found() {
        let (_resources, bundle) = bundle_with(&[(THIRD_PARTY_LIST, "<html>"), (THIRD_PARTY_SUMMARY, r#"{"packages":412,"rust":408,"npm":4}"#)]);

        assert_eq!(bundle.third_party_count(), Some(412));
        assert!(bundle.third_party_list().unwrap().ends_with(THIRD_PARTY_LIST));
    }

    #[test]
    fn without_the_generated_list_there_is_no_count_and_no_page() {
        let (_resources, bundle) = bundle_with(&[]);

        assert_eq!(bundle.third_party_count(), None);
        assert_eq!(bundle.third_party_list().unwrap_err().primary(), ErrorName::Internal);
    }
}
