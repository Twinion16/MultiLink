pub mod ipc;

use serde::Serialize;

/// Error returned when the Rust networking backend / named-pipe service is not yet wired.
/// Mirrors `ContractError` in `docs/UI_BACKEND_CONTRACT.md`.
#[derive(Debug, Clone, Serialize)]
pub struct ContractError {
    pub code: &'static str,
    pub message: String,
    pub action_hint: Option<String>,
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackendFeatureFlags {
    pub discovery: bool,
    pub doctor: bool,
    pub probes: bool,
    pub tunnel_control: bool,
    pub wintun_routing: bool,
    pub secret_storage: bool,
    pub live_analytics: bool,
    pub diagnostic_export: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackendCapabilities {
    pub adapter_id: &'static str,
    pub backend_version: Option<&'static str>,
    pub protocol_version: u8,
    pub evidence_source: &'static str,
    pub max_paths_supported: Option<u8>,
    pub features: BackendFeatureFlags,
    pub unavailable_reason: Option<String>,
}

fn not_connected_error(command: &str) -> ContractError {
    ContractError {
        code: "BACKEND_NOT_CONNECTED",
        message: format!(
            "Command '{command}' cannot run yet because the Rust networking service is not connected."
        ),
        action_hint: Some(
            "Wire multilink-core and multilinkd named-pipe IPC in apps/desktop/src-tauri/src/lib.rs."
                .into(),
        ),
        retryable: false,
    }
}

/// Checks the arguments first, so a contract mistake is visible before the backend exists.
fn not_connected(
    command: &str,
    args: &impl ipc::Validate,
) -> Result<serde_json::Value, ContractError> {
    args.validate().map_err(|message| ContractError {
        code: "VALIDATION_ERROR",
        message,
        action_hint: None,
        retryable: false,
    })?;
    Err(not_connected_error(command))
}

#[tauri::command]
fn ml_get_capabilities() -> BackendCapabilities {
    BackendCapabilities {
        adapter_id: "tauri-ipc-stub",
        backend_version: None,
        protocol_version: 1,
        evidence_source: "unavailable",
        max_paths_supported: None,
        features: BackendFeatureFlags {
            discovery: false,
            doctor: false,
            probes: false,
            tunnel_control: false,
            wintun_routing: false,
            secret_storage: false,
            live_analytics: false,
            diagnostic_export: false,
        },
        unavailable_reason: Some(
            "Tauri IPC host shell is ready, awaiting OpenCode M3/M4 backend and service IPC wiring."
                .into(),
        ),
    }
}

#[tauri::command]
fn ml_get_snapshot(request: ipc::SnapshotRequest) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_get_snapshot", &request)
}

#[tauri::command]
fn ml_discover_adapters(
    request: ipc::DiscoveryRequest,
) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_discover_adapters", &request)
}

#[tauri::command]
fn ml_run_doctor(request: ipc::DiscoveryRequest) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_run_doctor", &request)
}

#[tauri::command]
fn ml_run_probes(request: ipc::ProbeRequest) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_run_probes", &request)
}

#[tauri::command]
fn ml_plan_connect() -> Result<serde_json::Value, ContractError> {
    Err(not_connected_error("ml_plan_connect"))
}

#[tauri::command]
fn ml_connect(request: ipc::ConnectRequest) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_connect", &request)
}

#[tauri::command]
fn ml_disconnect() -> Result<serde_json::Value, ContractError> {
    Err(not_connected_error("ml_disconnect"))
}

#[tauri::command]
fn ml_get_settings() -> Result<serde_json::Value, ContractError> {
    Err(not_connected_error("ml_get_settings"))
}

#[tauri::command]
fn ml_update_settings(patch: ipc::SettingsPatch) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_update_settings", &patch)
}

#[tauri::command]
fn ml_set_path_preference(
    patch: ipc::PathPreferencePatch,
) -> Result<serde_json::Value, ContractError> {
    not_connected("ml_set_path_preference", &patch)
}

#[tauri::command]
fn ml_export_diagnostics_preview() -> Result<serde_json::Value, ContractError> {
    Err(not_connected_error("ml_export_diagnostics_preview"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            ml_get_capabilities,
            ml_get_snapshot,
            ml_discover_adapters,
            ml_run_doctor,
            ml_run_probes,
            ml_plan_connect,
            ml_connect,
            ml_disconnect,
            ml_get_settings,
            ml_update_settings,
            ml_set_path_preference,
            ml_export_diagnostics_preview,
        ])
        .run(tauri::generate_context!())
        .expect("error while running MultiLink desktop application");
}
