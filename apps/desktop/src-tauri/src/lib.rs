pub mod ipc;
pub mod model;
pub mod readonly;

use std::sync::{Arc, Mutex};

use model::{
    BackendCapabilities, ContractError, DashboardSnapshot, DiscoverySnapshot, DoctorReport,
    ProbeReport,
};
use readonly::{BackendState, validate_args};
use tauri::{AppHandle, Emitter, State};

#[cfg(windows)]
use readonly::{
    NativeWindowsProvider, discover_with_provider, doctor_with_provider, probes_with_provider,
    snapshot_with_provider,
};

type SharedState = Arc<Mutex<BackendState>>;

fn not_connected_error(command: &str) -> ContractError {
    ContractError {
        code: "BACKEND_NOT_CONNECTED",
        message: format!(
            "Command '{command}' cannot run yet because the MultiLink background service is not wired yet."
        ),
        action_hint: Some(
            "Wire multilink-control named-pipe IPC in the service connection step (PR 2).".into(),
        ),
        retryable: false,
    }
}

/// Checks the arguments first, so a contract mistake is visible before the backend exists.
fn not_connected(
    command: &str,
    args: &impl ipc::Validate,
) -> Result<serde_json::Value, ContractError> {
    validate_args(args)?;
    Err(not_connected_error(command))
}

#[cfg(windows)]
async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ContractError> + Send + 'static,
) -> Result<T, ContractError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|err| ContractError {
            code: "INTERNAL_ERROR",
            message: format!("Background backend task failed: {err}"),
            action_hint: None,
            retryable: true,
        })?
}

#[cfg(not(windows))]
fn unsupported_platform_error(command: &str) -> ContractError {
    ContractError {
        code: "SERVICE_UNAVAILABLE",
        message: format!("Command '{command}' requires a Windows host."),
        action_hint: None,
        retryable: false,
    }
}

#[tauri::command]
fn ml_get_capabilities() -> BackendCapabilities {
    readonly::capabilities()
}

#[tauri::command]
async fn ml_get_snapshot(
    state: State<'_, SharedState>,
    request: ipc::SnapshotRequest,
) -> Result<DashboardSnapshot, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        run_blocking(move || snapshot_with_provider(&shared, &NativeWindowsProvider, request)).await
    }
    #[cfg(not(windows))]
    {
        let _ = state;
        validate_args(&request)?;
        Err(unsupported_platform_error("ml_get_snapshot"))
    }
}

#[tauri::command]
async fn ml_discover_adapters(
    app: AppHandle,
    state: State<'_, SharedState>,
    request: ipc::DiscoveryRequest,
) -> Result<DiscoverySnapshot, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (snapshot, event) =
            run_blocking(move || discover_with_provider(&shared, &NativeWindowsProvider, request))
                .await?;
        let _ = app.emit("multilink://log", &event);
        Ok(snapshot)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        validate_args(&request)?;
        Err(unsupported_platform_error("ml_discover_adapters"))
    }
}

#[tauri::command]
async fn ml_run_doctor(
    app: AppHandle,
    state: State<'_, SharedState>,
    request: ipc::DiscoveryRequest,
) -> Result<DoctorReport, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (report, event) =
            run_blocking(move || doctor_with_provider(&shared, &NativeWindowsProvider, request))
                .await?;
        let _ = app.emit("multilink://log", &event);
        Ok(report)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        validate_args(&request)?;
        Err(unsupported_platform_error("ml_run_doctor"))
    }
}

#[tauri::command]
async fn ml_run_probes(
    app: AppHandle,
    state: State<'_, SharedState>,
    request: ipc::ProbeRequest,
) -> Result<ProbeReport, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (report, event) =
            run_blocking(move || probes_with_provider(&shared, &NativeWindowsProvider, request))
                .await?;
        let _ = app.emit("multilink://log", &event);
        Ok(report)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        validate_args(&request)?;
        Err(unsupported_platform_error("ml_run_probes"))
    }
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
    let shared_state: SharedState = Arc::new(Mutex::new(BackendState::default()));
    tauri::Builder::default()
        .manage(shared_state)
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
