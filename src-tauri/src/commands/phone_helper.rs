//! The Phone tab's commands and the `phone-helper` event (main repo `frontend/src/desktop/commands/tauri.ts`). The
//! status goes out in the UI's own shape ([`PhoneHelperStatus`]). Starting or stopping the server blocks for up to a
//! few seconds (goodbyes to the phones), and anything touching the server waits for that, so those commands run off
//! the async runtime.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};
use tracing::warn;

use super::{CommandResult, blocking};
use crate::phone_helper::status::PhoneHelperStatus;
use crate::phone_helper::{PhoneHelper, StatusSink};

pub const PHONE_HELPER_EVENT: &str = "phone-helper";

type Helper<'a> = State<'a, Arc<PhoneHelper>>;

pub struct PhoneHelperEvents {
    pub app: AppHandle,
}

impl StatusSink for PhoneHelperEvents {
    fn publish(&self, status: &PhoneHelperStatus) {
        if let Err(error) = self.app.emit(PHONE_HELPER_EVENT, status) {
            warn!(service = "phone_helper_events", error = %error, "Cannot send the phone helper status to the window");
        }
    }
}

#[tauri::command]
pub async fn phone_helper_status(helper: Helper<'_>) -> CommandResult<PhoneHelperStatus> {
    let helper = helper.inner().clone();
    blocking(move || Ok(helper.status())).await
}

#[tauri::command]
pub async fn phone_helper_set_enabled(helper: Helper<'_>, enabled: bool) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.set_enabled(enabled)).await
}

/// Waits while the server is starting or stopping.
#[tauri::command]
pub async fn phone_helper_pair_start(helper: Helper<'_>) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.pair_start()).await
}

#[tauri::command]
pub async fn phone_helper_pair_cancel(helper: Helper<'_>) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || {
        helper.pair_cancel();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn phone_helper_forget(helper: Helper<'_>, peer_id: String) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.forget(&peer_id)).await
}

#[tauri::command]
pub async fn phone_helper_rename(helper: Helper<'_>, name: String) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.rename(&name)).await
}

#[tauri::command]
pub async fn phone_helper_set_download_voices(helper: Helper<'_>, on: bool) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.set_download_voices(on)).await
}

#[tauri::command]
pub async fn phone_helper_set_port(helper: Helper<'_>, port: u16) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.set_port(port)).await
}

#[tauri::command]
pub async fn phone_helper_dismiss_model_request(helper: Helper<'_>) -> CommandResult<()> {
    helper.dismiss_model_request();
    Ok(())
}

#[tauri::command]
pub async fn phone_helper_dismiss_version_mismatch(helper: Helper<'_>) -> CommandResult<()> {
    helper.dismiss_version_mismatch();
    Ok(())
}

#[tauri::command]
pub async fn phone_helper_allow_this_network(helper: Helper<'_>) -> CommandResult<()> {
    let helper = helper.inner().clone();
    blocking(move || helper.allow_this_network()).await
}
