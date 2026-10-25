use std::env::consts::{DLL_PREFIX, DLL_SUFFIX};
use std::path::{Path, PathBuf};

/// The bundle's folder for native files, inside Tauri's resource folder.
pub const NATIVE_DIR: &str = "native";
const PDFIUM_NAME: &str = "pdfium";

/// `libpdfium.so` on Linux, `pdfium.dll` on Windows.
pub fn pdfium_file_name() -> String {
    format!("{DLL_PREFIX}{PDFIUM_NAME}{DLL_SUFFIX}")
}

/// `<resources>/native/<pdfium file>`.
pub fn pdfium_library(resource_dir: &Path) -> PathBuf {
    resource_dir.join(NATIVE_DIR).join(pdfium_file_name())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdfium_sits_in_the_native_folder_with_the_os_library_name() {
        let path = pdfium_library(Path::new("/opt/lectrice"));

        assert_eq!(path, Path::new("/opt/lectrice/native").join(format!("{DLL_PREFIX}pdfium{DLL_SUFFIX}")));
    }
}
