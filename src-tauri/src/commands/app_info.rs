//! The About page: versions, the license texts the app ships, and the few pages it links to.

use std::collections::HashMap;

use lectrice_desktop_infra::models::manifest::MODEL_DOWNLOADS_PAGE;
use lectrice_desktop_infra::{LicenseBundle, LicenseText};
use lectrice_domain::{AppError, ErrorName};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use super::{CommandResult, blocking};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfoDto {
    version: String,
    core_version: &'static str,
    /// `linux` or `windows`.
    os: &'static str,
    /// `x64`, `arm64`.
    arch: &'static str,
}

#[tauri::command]
pub async fn app_info(app: AppHandle) -> CommandResult<AppInfoDto> {
    Ok(AppInfoDto { version: app.package_info().version.to_string(), core_version: lectrice_app::CORE_VERSION, os: std::env::consts::OS, arch: arch() })
}

/// The names people know the CPU types by.
fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => other,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LicensesDto {
    texts: HashMap<LicenseText, String>,
    /// The Rust crates and npm packages in the bundled list; `null` when the list wasn't generated (dev builds).
    other_packages: Option<u32>,
}

#[tauri::command]
pub async fn licenses(bundle: State<'_, LicenseBundle>) -> CommandResult<LicensesDto> {
    let bundle = bundle.inner().clone();
    blocking(move || Ok(LicensesDto { texts: bundle.texts(), other_packages: bundle.third_party_count() })).await
}

/// The only pages the app opens; the page can't ask for any other URL or file.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkId {
    Releases,
    Source,
    ModelDownloads,
    ThirdPartyLicenses,
    /// Windows' Wi-Fi settings, where a network is set to Private (the phone helper's Public-network notice).
    WindowsNetworkSettings,
}

impl LinkId {
    /// `None`: the license list bundled with the app, opened as a file.
    const fn url(self) -> Option<&'static str> {
        match self {
            Self::Releases => Some("https://github.com/kia-salvati/lectrice-desktop/releases"),
            Self::Source => Some("https://github.com/kia-salvati/lectrice-desktop"),
            Self::ModelDownloads => Some(MODEL_DOWNLOADS_PAGE),
            Self::WindowsNetworkSettings => Some("ms-settings:network-wifi"),
            Self::ThirdPartyLicenses => None,
        }
    }
}

#[tauri::command]
pub async fn open_link(link_id: LinkId, licenses: State<'_, LicenseBundle>) -> CommandResult<()> {
    let licenses = licenses.inner().clone();
    blocking(move || {
        let opened = match link_id.url() {
            Some(url) => tauri_plugin_opener::open_url(url, None::<&str>),
            None => tauri_plugin_opener::open_path(licenses.third_party_list()?, None::<&str>),
        };
        opened.map_err(|error| AppError::new(ErrorName::Internal).with_detail("cannot open the browser").with_source(error))
    })
    .await
}
