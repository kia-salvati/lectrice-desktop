/// Each command gets an `allow-<command>` permission; `capabilities/main.json` grants them to the main window.
const COMMANDS: &[&str] = &[
    "app_info",
    "open_link",
    "licenses",
    "book_removal_facts",
    "book_remove",
    "book_restore",
    "book_purge",
    "export_list",
    "export_save_as",
    "export_reveal",
    "export_availability",
    "export_awake",
    "model_status",
    "model_download_start",
    "model_download_pause",
    "model_download_cancel",
    "model_import",
    "model_activate",
    "model_delete",
    "model_setup_dismiss",
    "phone_helper_status",
    "phone_helper_set_enabled",
    "phone_helper_pair_start",
    "phone_helper_pair_cancel",
    "phone_helper_forget",
    "phone_helper_rename",
    "phone_helper_set_download_voices",
    "phone_helper_set_port",
    "phone_helper_dismiss_model_request",
    "phone_helper_dismiss_version_mismatch",
    "phone_helper_allow_this_network",
    "window_theme",
];

fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))).expect("tauri-build failed");
}
