/// Each command gets an `allow-<command>` permission; `capabilities/main.json` grants them to the main window.
const COMMANDS: &[&str] = &[
    "app_info",
    "open_link",
    "licenses",
    "export_list",
    "export_save_as",
    "export_reveal",
    "export_availability",
    "model_status",
    "model_download_start",
    "model_download_pause",
    "model_download_cancel",
    "model_import",
    "model_activate",
    "model_delete",
    "model_setup_dismiss",
];

fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS))).expect("tauri-build failed");
}
