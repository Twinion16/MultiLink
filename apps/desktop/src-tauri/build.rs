/// Commands the window may be allowed to call. Naming them here creates an `allow-…` permission
/// for each and makes Tauri refuse any command that `capabilities/default.json` does not list.
const COMMANDS: &[&str] = &[
    "ml_get_capabilities",
    "ml_get_snapshot",
    "ml_discover_adapters",
    "ml_run_doctor",
    "ml_run_probes",
    "ml_plan_connect",
    "ml_connect",
    "ml_disconnect",
    "ml_get_settings",
    "ml_update_settings",
    "ml_set_path_preference",
    "ml_export_diagnostics_preview",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run the Tauri build script");
}
