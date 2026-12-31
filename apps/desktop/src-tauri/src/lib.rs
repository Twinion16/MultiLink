pub mod control;
pub mod ipc;
pub mod model;
pub mod readonly;

use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::time::{Duration, Instant};

use control::PipeMode;
use model::{
    BackendCapabilities, ConnectDryRunPlan, ContractError, DashboardSnapshot, DiscoverySnapshot,
    DoctorReport, ProbeReport,
};
use readonly::{BackendState, validate_args};
use tauri::{AppHandle, Emitter, RunEvent, State};

#[cfg(windows)]
use control::WindowsPipeTransport;
#[cfg(windows)]
use readonly::{
    NativeWindowsProvider, connect_with, disconnect_with, discover_with_provider,
    doctor_with_provider, plan_connect_with, poll_tick_with, probes_with_provider,
    query_capabilities_with, query_snapshot_with, utc_now_rfc3339,
};

type SharedState = Arc<Mutex<BackendState>>;

fn not_connected_error(command: &str) -> ContractError {
    ContractError {
        code: "BACKEND_NOT_CONNECTED",
        message: format!(
            "Command '{command}' cannot run yet because settings/export wiring (PR 3) is not completed."
        ),
        action_hint: Some("Wire preferences/export handlers in PR 3.".into()),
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

#[cfg(windows)]
fn emit_events(
    app: &AppHandle,
    snapshot: Option<&DashboardSnapshot>,
    lifecycle: Option<&model::LifecycleEvent>,
    log: Option<&model::DiagnosticEvent>,
) {
    if let Some(evt) = log {
        let _ = app.emit("multilink://log", evt);
    }
    if let Some(evt) = lifecycle {
        let _ = app.emit("multilink://lifecycle", evt);
    }
    if let Some(snap) = snapshot {
        let _ = app.emit("multilink://snapshot", snap);
    }
}

#[cfg(windows)]
fn spawn_service_poller(
    app: AppHandle,
    state: SharedState,
    stop: Arc<std::sync::atomic::AtomicBool>,
) {
    use std::sync::atomic::Ordering;

    let _ = std::thread::Builder::new()
        .name("multilink-service-poll".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(800));
            while !stop.load(Ordering::Relaxed) {
                let outcome = poll_tick_with(
                    &state,
                    &NativeWindowsProvider,
                    &WindowsPipeTransport,
                    Instant::now(),
                    &utc_now_rfc3339(),
                );
                emit_events(
                    &app,
                    outcome.snapshot.as_ref(),
                    outcome.lifecycle.as_ref(),
                    outcome.log.as_ref(),
                );
                for _ in 0..10 {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
}

#[tauri::command]
async fn ml_get_capabilities(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<BackendCapabilities, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (caps, lifecycle_evt, log_evt) = run_blocking(move || {
            Ok(query_capabilities_with(
                &shared,
                &WindowsPipeTransport,
                Instant::now(),
                &utc_now_rfc3339(),
            ))
        })
        .await?;
        emit_events(&app, None, lifecycle_evt.as_ref(), log_evt.as_ref());
        Ok(caps)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        Ok(readonly::capabilities())
    }
}

#[tauri::command]
async fn ml_get_snapshot(
    app: AppHandle,
    state: State<'_, SharedState>,
    request: ipc::SnapshotRequest,
) -> Result<DashboardSnapshot, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (snapshot, lifecycle_evt, log_evt) = run_blocking(move || {
            query_snapshot_with(
                &shared,
                &NativeWindowsProvider,
                &WindowsPipeTransport,
                request,
                true,
                Instant::now(),
                &utc_now_rfc3339(),
            )
        })
        .await?;
        emit_events(&app, None, lifecycle_evt.as_ref(), log_evt.as_ref());
        Ok(snapshot)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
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
async fn ml_plan_connect(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<ConnectDryRunPlan, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (plan, log_evt) = run_blocking(move || {
            plan_connect_with(
                &shared,
                &NativeWindowsProvider,
                &WindowsPipeTransport,
                Instant::now(),
            )
        })
        .await?;
        emit_events(&app, None, None, Some(&log_evt));
        Ok(plan)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        Err(unsupported_platform_error("ml_plan_connect"))
    }
}

#[tauri::command]
async fn ml_connect(
    app: AppHandle,
    state: State<'_, SharedState>,
    request: ipc::ConnectRequest,
) -> Result<DashboardSnapshot, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (snapshot, lifecycle_evt, log_evt) = run_blocking(move || {
            connect_with(
                &shared,
                &NativeWindowsProvider,
                &WindowsPipeTransport,
                request,
                Instant::now(),
                &utc_now_rfc3339(),
            )
        })
        .await?;
        emit_events(&app, None, lifecycle_evt.as_ref(), Some(&log_evt));
        Ok(snapshot)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        validate_args(&request)?;
        Err(unsupported_platform_error("ml_connect"))
    }
}

#[tauri::command]
async fn ml_disconnect(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<DashboardSnapshot, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (snapshot, lifecycle_evt, log_evt) = run_blocking(move || {
            disconnect_with(
                &shared,
                &NativeWindowsProvider,
                &WindowsPipeTransport,
                Instant::now(),
                &utc_now_rfc3339(),
            )
        })
        .await?;
        emit_events(&app, None, lifecycle_evt.as_ref(), Some(&log_evt));
        Ok(snapshot)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, state);
        Err(unsupported_platform_error("ml_disconnect"))
    }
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
    let mode = PipeMode::from_args(std::env::args());
    let shared_state: SharedState = Arc::new(Mutex::new(BackendState::new(mode)));
    let stop_poller = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let poller_state = Arc::clone(&shared_state);
    let poller_stop = Arc::clone(&stop_poller);

    let app = tauri::Builder::default()
        .manage(shared_state)
        .setup(move |app| {
            #[cfg(windows)]
            spawn_service_poller(app.handle().clone(), poller_state, poller_stop);
            #[cfg(not(windows))]
            let _ = (app, poller_state, poller_stop);
            Ok(())
        })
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
        .build(tauri::generate_context!())
        .expect("error while building MultiLink desktop application");

    app.run(move |_app, event| {
        if matches!(event, RunEvent::Exit) {
            stop_poller.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    });
}
