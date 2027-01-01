pub mod control;
pub mod ipc;
pub mod model;
pub mod prefs;
pub mod readonly;
pub mod redact;

use std::sync::{Arc, Mutex, PoisonError};
#[cfg(windows)]
use std::time::Duration;
use std::time::Instant;

use control::PipeMode;
use model::{
    AppSettingsView, BackendCapabilities, ConnectDryRunPlan, ContractError, DashboardSnapshot,
    DiagnosticBundlePreview, DiscoverySnapshot, DoctorReport, ProbeReport,
};
#[cfg(not(windows))]
use readonly::validate_args;
use readonly::{
    BackendState, export_diagnostics_preview_with, get_settings_with, set_path_preference_with,
    update_settings_with, utc_now_rfc3339,
};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

#[cfg(windows)]
use control::WindowsPipeTransport;
#[cfg(windows)]
use readonly::{
    NativeWindowsProvider, connect_with, disconnect_with, discover_with_provider,
    doctor_with_provider, plan_connect_with, poll_tick_with, probes_with_provider,
    query_capabilities_with, query_snapshot_with,
};

type SharedState = Arc<Mutex<BackendState>>;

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
            let mut init_slept = Duration::ZERO;
            while init_slept < Duration::from_millis(800) && !stop.load(Ordering::Relaxed) {
                let step =
                    (Duration::from_millis(800) - init_slept).min(Duration::from_millis(100));
                std::thread::sleep(step);
                init_slept += step;
            }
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
                let mut slept = Duration::ZERO;
                while !stop.load(Ordering::Relaxed) {
                    let target_wait = state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .refresh_interval();
                    if slept >= target_wait {
                        break;
                    }
                    let step = (target_wait - slept).min(Duration::from_millis(100));
                    std::thread::sleep(step);
                    slept += step;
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
fn ml_get_settings(state: State<'_, SharedState>) -> Result<AppSettingsView, ContractError> {
    get_settings_with(&state)
}

#[tauri::command]
fn ml_update_settings(
    app: AppHandle,
    state: State<'_, SharedState>,
    patch: ipc::SettingsPatch,
) -> Result<AppSettingsView, ContractError> {
    let (view, log_evt) = update_settings_with(&state, patch)?;
    emit_events(&app, None, None, Some(&log_evt));
    Ok(view)
}

#[tauri::command]
fn ml_set_path_preference(
    state: State<'_, SharedState>,
    patch: ipc::PathPreferencePatch,
) -> Result<DashboardSnapshot, ContractError> {
    set_path_preference_with(&state, patch)
}

#[tauri::command]
async fn ml_export_diagnostics_preview(
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<DiagnosticBundlePreview, ContractError> {
    #[cfg(windows)]
    {
        let shared = Arc::clone(&state);
        let (preview, log_evt) = run_blocking(move || {
            export_diagnostics_preview_with(
                &shared,
                &NativeWindowsProvider,
                Instant::now(),
                &utc_now_rfc3339(),
            )
        })
        .await?;
        emit_events(&app, None, None, Some(&log_evt));
        Ok(preview)
    }
    #[cfg(not(windows))]
    {
        let (preview, log_evt) =
            export_diagnostics_preview_with(&state, Instant::now(), &utc_now_rfc3339())?;
        emit_events(&app, None, None, Some(&log_evt));
        Ok(preview)
    }
}

fn is_allowed_app_url(url: &tauri::Url) -> bool {
    if url.scheme() == "tauri" {
        return true;
    }
    if matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost") {
        return true;
    }
    tauri::is_dev()
        && url.scheme() == "http"
        && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
        && url.port() == Some(1420)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mode = PipeMode::from_args(std::env::args());
    let shared_state: SharedState = Arc::new(Mutex::new(BackendState::new(mode)));
    let stop_poller = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let setup_state = Arc::clone(&shared_state);
    let poller_state = Arc::clone(&shared_state);
    let poller_stop = Arc::clone(&stop_poller);

    let app = tauri::Builder::default()
        .manage(shared_state)
        .plugin(
            tauri::plugin::Builder::<tauri::Wry, ()>::new("nav-guard")
                .on_navigation(|_webview, url| is_allowed_app_url(url))
                .build(),
        )
        .setup(move |app| {
            #[cfg(debug_assertions)]
            let prefs_dir = std::env::var_os("MULTILINK_DESKTOP_CONFIG_DIR")
                .map(std::path::PathBuf::from)
                .or_else(|| app.path().app_config_dir().ok());
            #[cfg(not(debug_assertions))]
            let prefs_dir = app.path().app_config_dir().ok();
            let init_warn = setup_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .init_preferences(prefs_dir);
            if let Some(warn) = init_warn {
                let _ = app.emit("multilink://log", &warn);
            }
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

#[cfg(test)]
mod tests {
    use super::is_allowed_app_url;

    #[test]
    fn navigation_guard_allows_app_origin_and_blocks_external_urls() {
        for allowed in [
            "tauri://localhost/index.html",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/index.html",
        ] {
            let url = tauri::Url::parse(allowed).unwrap();
            assert!(is_allowed_app_url(&url), "should allow {allowed}");
        }

        for blocked in [
            "https://example.com/",
            "http://192.0.2.10/login",
            "http://tauri.localhost.attacker.example/",
            "file:///C:/Windows/System32/drivers/etc/hosts",
            "javascript:alert(1)",
        ] {
            let url = tauri::Url::parse(blocked).unwrap();
            assert!(!is_allowed_app_url(&url), "should block {blocked}");
        }
    }
}
