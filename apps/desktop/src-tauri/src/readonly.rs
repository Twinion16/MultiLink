//! Read-only Windows adapter discovery, doctor checks, and interface probes via
//! `multilink-core`, plus injectable unit-test hooks.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::control::PipeMode;
#[cfg(windows)]
use crate::control::{
    ControlRequest, ControlResponse, ControlState, PipeTransport, ServiceTracker, map_refusal,
    plan_to_dto, unexpected_response_error,
};
use crate::ipc::{self, Validate};
use crate::model::{
    AggregateMetrics, AnalyticsSeries, AppSettingsView, BackendCapabilities, BackendFeatureFlags,
    BondedPathView, ConnectDryRunPlan, ConnectionState, ContractError, DashboardSnapshot,
    DesktopPreferences, DiagnosticBundlePreview, DiagnosticEvent, DiscoverySnapshot, DoctorReport,
    FreshnessMeta, LifecycleEvent, PathLabel, ProbeReport, ServerStatus,
};
use crate::prefs::{
    apply_preferences_patch, build_settings_view, load_preferences, save_preferences,
};
use crate::redact::{DiagnosticExportInput, build_diagnostic_preview};

#[cfg(windows)]
use multilink_core::{
    AdapterClass as CoreAdapterClass, AddressFamily, Config as CoreConfig, DiscoveryOptions,
    InterfaceStatus as CoreInterfaceStatus, ProbeTarget, default_targets, discover_with_options,
    doctor_with_options, probe_adapters_with_options,
};

const MAX_EVENTS: usize = 120;
const HANDSHAKE_PROTOCOL: &str = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
#[cfg(windows)]
const DISCOVERY_CACHE_TTL: Duration = Duration::from_secs(5);

#[cfg(windows)]
pub(crate) fn to_core_class(value: ipc::AdapterClass) -> CoreAdapterClass {
    match value {
        ipc::AdapterClass::Wifi => CoreAdapterClass::Wifi,
        ipc::AdapterClass::Ethernet => CoreAdapterClass::Ethernet,
        ipc::AdapterClass::UsbTether => CoreAdapterClass::UsbTether,
        ipc::AdapterClass::Bluetooth => CoreAdapterClass::Bluetooth,
        ipc::AdapterClass::Virtual => CoreAdapterClass::Virtual,
        ipc::AdapterClass::Loopback => CoreAdapterClass::Loopback,
        ipc::AdapterClass::Tunnel => CoreAdapterClass::Tunnel,
        ipc::AdapterClass::Other => CoreAdapterClass::Other,
    }
}

pub(crate) trait ReadOnlyProvider: Send + Sync {
    #[cfg(windows)]
    fn discover(&self, options: &DiscoveryOptions) -> Result<DiscoverySnapshot, String>;
    #[cfg(windows)]
    fn doctor(&self, options: &DiscoveryOptions) -> Result<DoctorReport, String>;
    #[cfg(windows)]
    fn probes(
        &self,
        selector: Option<&str>,
        targets: &[ProbeTarget],
        timeout_ms: u64,
        options: &DiscoveryOptions,
    ) -> Result<ProbeReport, String>;
}

#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct NativeWindowsProvider;

#[cfg(windows)]
impl ReadOnlyProvider for NativeWindowsProvider {
    fn discover(&self, options: &DiscoveryOptions) -> Result<DiscoverySnapshot, String> {
        discover_with_options(options).map_err(|err| format!("{err:#}"))
    }

    fn doctor(&self, options: &DiscoveryOptions) -> Result<DoctorReport, String> {
        doctor_with_options(options).map_err(|err| format!("{err:#}"))
    }

    fn probes(
        &self,
        selector: Option<&str>,
        targets: &[ProbeTarget],
        timeout_ms: u64,
        options: &DiscoveryOptions,
    ) -> Result<ProbeReport, String> {
        probe_adapters_with_options(selector, targets, timeout_ms, options)
            .map_err(|err| format!("{err:#}"))
    }
}

pub(crate) struct BackendState {
    instance_id: String,
    sequence: u64,
    mode: PipeMode,
    prefs_dir: Option<PathBuf>,
    preferences: DesktopPreferences,
    analytics_window_seconds: u32,
    #[cfg(windows)]
    overrides: BTreeMap<String, CoreAdapterClass>,
    #[cfg(windows)]
    last_discovery: Option<(DiscoverySnapshot, Instant)>,
    #[cfg(windows)]
    service: ServiceTracker,
    last_doctor: Option<DoctorReport>,
    last_probes: Option<ProbeReport>,
    events: VecDeque<DiagnosticEvent>,
    next_event_id: u64,
}

impl Default for BackendState {
    fn default() -> Self {
        Self::new(PipeMode::Service)
    }
}

impl BackendState {
    pub(crate) fn new(mode: PipeMode) -> Self {
        let now_millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let mut events = VecDeque::with_capacity(MAX_EVENTS);
        let init_msg = if mode.is_simulation() {
            "Simulation mode (--simulation) active; looking for multilinkd simulate pipe."
        } else {
            "Desktop backend ready; checking MultiLink service pipe and Windows adapters."
        };
        events.push_front(DiagnosticEvent {
            id: "evt-1".to_owned(),
            timestamp_utc: utc_now_rfc3339(),
            severity: "info",
            component: "discovery",
            message: init_msg.to_owned(),
            redacted: true,
        });
        Self {
            instance_id: format!("desktop-{}-{now_millis}", std::process::id()),
            sequence: 0,
            mode,
            prefs_dir: None,
            preferences: DesktopPreferences::default(),
            analytics_window_seconds: 60,
            #[cfg(windows)]
            overrides: BTreeMap::new(),
            #[cfg(windows)]
            last_discovery: None,
            #[cfg(windows)]
            service: ServiceTracker::new(mode),
            last_doctor: None,
            last_probes: None,
            events,
            next_event_id: 2,
        }
    }

    pub(crate) fn mode(&self) -> PipeMode {
        self.mode
    }

    pub(crate) fn init_preferences(&mut self, dir: Option<PathBuf>) -> Option<DiagnosticEvent> {
        self.prefs_dir = dir;
        match load_preferences(self.prefs_dir.as_deref()) {
            Ok(prefs) => {
                self.preferences = prefs;
                None
            }
            Err(err) => Some(self.push_event(
                "warn",
                "system",
                format!("Could not load saved desktop preferences: {}", err.message),
            )),
        }
    }

    pub(crate) fn refresh_interval(&self) -> Duration {
        Duration::from_millis(u64::from(self.preferences.refresh_interval_ms))
    }
    fn next_sequence(&mut self) -> u64 {
        self.sequence = self.sequence.saturating_add(1);
        self.sequence
    }

    fn push_event(
        &mut self,
        severity: &'static str,
        component: &'static str,
        message: String,
    ) -> DiagnosticEvent {
        let event = DiagnosticEvent {
            id: format!("evt-{}", self.next_event_id),
            timestamp_utc: utc_now_rfc3339(),
            severity,
            component,
            message,
            redacted: true,
        };
        self.next_event_id = self.next_event_id.saturating_add(1);
        self.events.push_front(event.clone());
        while self.events.len() > MAX_EVENTS {
            self.events.pop_back();
        }
        event
    }
}

pub fn capabilities() -> BackendCapabilities {
    #[cfg(windows)]
    {
        BackendCapabilities {
            adapter_id: "multilink-core-readonly",
            backend_version: Some(env!("CARGO_PKG_VERSION")),
            protocol_version: 1,
            evidence_source: "local",
            max_paths_supported: None,
            features: BackendFeatureFlags {
                discovery: true,
                doctor: true,
                probes: true,
                tunnel_control: false,
                wintun_routing: false,
                secret_storage: false,
                live_analytics: false,
                diagnostic_export: true,
                local_preferences: true,
            },
            unavailable_reason: Some(
                "Read-only Windows discovery is active via multilink-core; background service pipe is not running or unreachable."
                    .into(),
            ),
        }
    }
    #[cfg(not(windows))]
    {
        BackendCapabilities {
            adapter_id: "multilink-core-unsupported",
            backend_version: Some(env!("CARGO_PKG_VERSION")),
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
                diagnostic_export: true,
                local_preferences: true,
            },
            unavailable_reason: Some(
                "Windows native adapter discovery requires a Windows host.".into(),
            ),
        }
    }
}

pub(crate) fn validate_args(args: &impl Validate) -> Result<(), ContractError> {
    args.validate().map_err(|message| ContractError {
        code: "VALIDATION_ERROR",
        message,
        action_hint: None,
        retryable: false,
    })
}

#[cfg(windows)]
fn resolve_options(
    state: &Mutex<BackendState>,
    overrides: Option<BTreeMap<String, ipc::AdapterClass>>,
) -> Result<DiscoveryOptions, ContractError> {
    if let Some(raw) = overrides {
        let converted: BTreeMap<String, CoreAdapterClass> = raw
            .into_iter()
            .map(|(k, v)| (k, to_core_class(v)))
            .collect();
        let config = CoreConfig {
            adapter_overrides: converted.clone(),
        };
        config.validate().map_err(|err| ContractError {
            code: "VALIDATION_ERROR",
            message: format!("{err:#}"),
            action_hint: Some("Use an adapter alias, decimal ifIndex, or LUID selector.".into()),
            retryable: false,
        })?;
        let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.overrides = converted;
        return Ok(DiscoveryOptions {
            class_overrides: config.into_overrides(),
        });
    }

    let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    let config = CoreConfig {
        adapter_overrides: guard.overrides.clone(),
    };
    Ok(DiscoveryOptions {
        class_overrides: config.into_overrides(),
    })
}

#[cfg(windows)]
fn current_options(state: &Mutex<BackendState>) -> DiscoveryOptions {
    let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    DiscoveryOptions {
        class_overrides: CoreConfig {
            adapter_overrides: guard.overrides.clone(),
        }
        .into_overrides(),
    }
}

#[cfg(windows)]
pub(crate) fn discover_with_provider(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    request: ipc::DiscoveryRequest,
) -> Result<(DiscoverySnapshot, DiagnosticEvent), ContractError> {
    validate_args(&request)?;
    let options = resolve_options(state, request.overrides)?;
    let snapshot = provider.discover(&options).map_err(|err| ContractError {
        code: "DISCOVERY_FAILED",
        message: format!("Windows adapter discovery failed: {err}"),
        action_hint: Some("Verify host networking subsystem health and retry.".into()),
        retryable: true,
    })?;
    let now = Instant::now();
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.last_discovery = Some((snapshot.clone(), now));
    let event = guard.push_event(
        if snapshot.warnings.is_empty() {
            "info"
        } else {
            "warn"
        },
        "discovery",
        format!(
            "Refreshed Windows adapter discovery ({} interfaces, {} warnings).",
            snapshot.adapters.len(),
            snapshot.warnings.len()
        ),
    );
    Ok((snapshot, event))
}

#[cfg(windows)]
pub(crate) fn doctor_with_provider(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    request: ipc::DiscoveryRequest,
) -> Result<(DoctorReport, DiagnosticEvent), ContractError> {
    validate_args(&request)?;
    let options = resolve_options(state, request.overrides)?;
    let report = provider.doctor(&options).map_err(|err| ContractError {
        code: "DISCOVERY_FAILED",
        message: format!("Doctor diagnostics failed: {err}"),
        action_hint: Some("Retry doctor checks or inspect Windows environment.".into()),
        retryable: true,
    })?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.last_doctor = Some(report.clone());
    let event = guard.push_event(
        if report.ok { "info" } else { "warn" },
        "system",
        format!(
            "Completed doctor diagnostics ({} checks, status={}).",
            report.checks.len(),
            if report.ok { "ok" } else { "attention_needed" }
        ),
    );
    Ok((report, event))
}

#[cfg(windows)]
pub(crate) fn build_probe_targets(request: &ipc::ProbeRequest) -> Vec<ProbeTarget> {
    let mut targets = default_targets();
    if let Some(addr) = request.ipv4_target
        && let Some(slot) = targets
            .iter_mut()
            .find(|target| target.family == AddressFamily::Ipv4)
    {
        *slot = ProbeTarget {
            family: AddressFamily::Ipv4,
            address: addr.ip().to_string(),
            port: addr.port(),
        };
    }
    if let Some(addr) = request.ipv6_target
        && let Some(slot) = targets
            .iter_mut()
            .find(|target| target.family == AddressFamily::Ipv6)
    {
        *slot = ProbeTarget {
            family: AddressFamily::Ipv6,
            address: addr.ip().to_string(),
            port: addr.port(),
        };
    }
    targets
}

#[cfg(windows)]
pub(crate) fn probes_with_provider(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    request: ipc::ProbeRequest,
) -> Result<(ProbeReport, DiagnosticEvent), ContractError> {
    validate_args(&request)?;
    let options = current_options(state);
    let targets = build_probe_targets(&request);
    let timeout_ms = request.timeout_ms.unwrap_or(1_000);
    let report = provider
        .probes(request.interface.as_deref(), &targets, timeout_ms, &options)
        .map_err(|err| ContractError {
            code: "PROBE_FAILED",
            message: format!("Interface probe failed: {err}"),
            action_hint: Some("Check the adapter state or selector and retry.".into()),
            retryable: true,
        })?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.last_probes = Some(report.clone());
    let event = guard.push_event(
        if report.summary.failed == 0 {
            "info"
        } else {
            "warn"
        },
        "probe",
        format!(
            "Completed interface-bound TCP probes ({}/{} succeeded).",
            report.summary.succeeded, report.summary.total
        ),
    );
    Ok((report, event))
}

#[cfg(all(windows, test))]
pub(crate) fn snapshot_with_provider(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    request: ipc::SnapshotRequest,
) -> Result<DashboardSnapshot, ContractError> {
    validate_args(&request)?;
    let options = current_options(state);
    let discovery = provider.discover(&options).map_err(|err| ContractError {
        code: "DISCOVERY_FAILED",
        message: format!("Windows adapter discovery failed: {err}"),
        action_hint: Some("Verify host networking subsystem health and retry.".into()),
        retryable: true,
    })?;

    let (instance_id, sequence, doctor, probes, events) = {
        let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        let seq = guard.next_sequence();
        (
            guard.instance_id.clone(),
            seq,
            guard.last_doctor.clone(),
            guard.last_probes.clone(),
            guard.events.iter().cloned().collect::<Vec<_>>(),
        )
    };

    Ok(assemble_readonly_snapshot(
        discovery,
        doctor,
        probes,
        events,
        instance_id,
        sequence,
        request.window_seconds.unwrap_or(60),
    ))
}

#[cfg(windows)]
fn resolve_discovery(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    force_refresh: bool,
    now: Instant,
) -> Result<DiscoverySnapshot, ContractError> {
    let (cached, options) = {
        let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        let cached = if force_refresh {
            None
        } else {
            guard.last_discovery.as_ref().and_then(|(snap, captured)| {
                (now.saturating_duration_since(*captured) < DISCOVERY_CACHE_TTL)
                    .then(|| snap.clone())
            })
        };
        let options = DiscoveryOptions {
            class_overrides: CoreConfig {
                adapter_overrides: guard.overrides.clone(),
            }
            .into_overrides(),
        };
        (cached, options)
    };
    if let Some(snap) = cached {
        return Ok(snap);
    }
    let fresh = provider.discover(&options).map_err(|err| ContractError {
        code: "DISCOVERY_FAILED",
        message: format!("Windows adapter discovery failed: {err}"),
        action_hint: Some("Verify host networking subsystem health and retry.".into()),
        retryable: true,
    })?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.last_discovery = Some((fresh.clone(), now));
    Ok(fresh)
}

#[cfg(windows)]
fn apply_status_response(
    guard: &mut BackendState,
    response: Result<ControlResponse, ContractError>,
    now: Instant,
    utc: &str,
) -> (Option<&'static str>, Option<DiagnosticEvent>) {
    match response {
        Ok(ControlResponse::Status(status)) => {
            let (changed, _) = guard.service.record_status(status, now, utc);
            let log = changed.map(|next| {
                guard.push_event(
                    "info",
                    "ipc",
                    format!("MultiLink service transitioned to '{next}'."),
                )
            });
            (changed, log)
        }
        Ok(ControlResponse::Refused(refusal)) => {
            let err = map_refusal(&refusal);
            let (changed, _) = guard.service.record_error(err, now, utc);
            let log = changed.map(|next| {
                guard.push_event(
                    "warn",
                    "ipc",
                    format!("MultiLink service refused status check ({next})."),
                )
            });
            (changed, log)
        }
        Ok(_) => {
            let err = unexpected_response_error();
            let (changed, _) = guard.service.record_error(err, now, utc);
            (changed, None)
        }
        Err(err) => {
            let (changed, _) = guard.service.record_error(err, now, utc);
            let log = changed.map(|next| {
                guard.push_event(
                    "warn",
                    "ipc",
                    format!("MultiLink service pipe unreachable (state={next})."),
                )
            });
            (changed, log)
        }
    }
}

#[cfg(windows)]
fn build_lifecycle_event(
    state: &BackendState,
    lifecycle: &'static str,
    reason: Option<String>,
    utc: &str,
    sequence: u64,
) -> LifecycleEvent {
    LifecycleEvent {
        lifecycle,
        reason,
        timestamp_utc: utc.to_owned(),
        instance_id: Some(state.instance_id.clone()),
        sequence: Some(sequence),
    }
}

#[cfg(windows)]
pub(crate) fn query_capabilities_with(
    state: &Mutex<BackendState>,
    pipe: &dyn PipeTransport,
    now: Instant,
    utc: &str,
) -> (
    BackendCapabilities,
    Option<LifecycleEvent>,
    Option<DiagnosticEvent>,
) {
    let mode = state.lock().unwrap_or_else(PoisonError::into_inner).mode();
    let response = pipe.send(mode, &ControlRequest::Status {});
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    let (changed, log) = apply_status_response(&mut guard, response, now, utc);
    let lifecycle_evt = changed.map(|next| {
        let seq = guard.next_sequence();
        build_lifecycle_event(&guard, next, None, utc, seq)
    });
    let caps = guard.service.capabilities();
    (caps, lifecycle_evt, log)
}

#[cfg(windows)]
pub(crate) fn query_snapshot_with(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    pipe: &dyn PipeTransport,
    request: ipc::SnapshotRequest,
    force_discovery: bool,
    now: Instant,
    utc: &str,
) -> Result<
    (
        DashboardSnapshot,
        Option<LifecycleEvent>,
        Option<DiagnosticEvent>,
    ),
    ContractError,
> {
    validate_args(&request)?;
    let discovery = resolve_discovery(state, provider, force_discovery, now)?;
    let mode = state.lock().unwrap_or_else(PoisonError::into_inner).mode();
    let response = pipe.send(mode, &ControlRequest::Status {});

    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    let window_seconds = request.window_seconds.unwrap_or(60);
    guard.analytics_window_seconds = window_seconds;
    let (changed, log) = apply_status_response(&mut guard, response, now, utc);
    let seq = guard.next_sequence();
    let lifecycle_evt = changed.map(|next| build_lifecycle_event(&guard, next, None, utc, seq));
    let snapshot = guard.service.build_snapshot(
        now,
        discovery,
        guard.last_doctor.clone(),
        guard.last_probes.clone(),
        guard.events.iter().cloned().collect(),
        guard.instance_id.clone(),
        seq,
        window_seconds,
    );
    Ok((snapshot, lifecycle_evt, log))
}

#[cfg(windows)]
pub(crate) fn plan_connect_with(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    pipe: &dyn PipeTransport,
    now: Instant,
) -> Result<(ConnectDryRunPlan, DiagnosticEvent), ContractError> {
    let discovery = resolve_discovery(state, provider, false, now).ok();
    let mode = state.lock().unwrap_or_else(PoisonError::into_inner).mode();
    match pipe.send(mode, &ControlRequest::Plan {})? {
        ControlResponse::Plan(plan) => {
            let network_count = plan.networks.len();
            let simulated = plan.simulated;
            let dto = plan_to_dto(plan, discovery.as_ref());
            let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            let event = guard.push_event(
                "info",
                "handshake",
                format!(
                    "Prepared connection dry-run plan ({network_count} configured networks, simulated={simulated})."
                ),
            );
            Ok((dto, event))
        }
        ControlResponse::Refused(refusal) => Err(map_refusal(&refusal)),
        _ => Err(unexpected_response_error()),
    }
}

#[cfg(windows)]
pub(crate) fn connect_with(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    pipe: &dyn PipeTransport,
    request: ipc::ConnectRequest,
    now: Instant,
    utc: &str,
) -> Result<(DashboardSnapshot, Option<LifecycleEvent>, DiagnosticEvent), ContractError> {
    validate_args(&request)?;
    let mode = state.lock().unwrap_or_else(PoisonError::into_inner).mode();
    let response = pipe.send(
        mode,
        &ControlRequest::Connect {
            plan_id: request.plan_id,
            confirmed: request.confirmed,
        },
    )?;

    let status = match response {
        ControlResponse::Status(status) => status,
        ControlResponse::Refused(refusal) => {
            let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = guard.push_event(
                "warn",
                "handshake",
                format!("Connection request refused: {}", refusal.message),
            );
            return Err(map_refusal(&refusal));
        }
        _ => return Err(unexpected_response_error()),
    };

    let discovery = resolve_discovery(state, provider, false, now)?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.service.reset_rates();
    let (changed, _) = guard.service.record_status(status, now, utc);
    let seq = guard.next_sequence();
    let lifecycle_evt = changed.map(|next| build_lifecycle_event(&guard, next, None, utc, seq));
    let log = guard.push_event(
        "info",
        "handshake",
        "Confirmed connection plan; service started tunnel attempt.".to_owned(),
    );
    let window_seconds = guard.analytics_window_seconds;
    let snapshot = guard.service.build_snapshot(
        now,
        discovery,
        guard.last_doctor.clone(),
        guard.last_probes.clone(),
        guard.events.iter().cloned().collect(),
        guard.instance_id.clone(),
        seq,
        window_seconds,
    );
    Ok((snapshot, lifecycle_evt, log))
}

#[cfg(windows)]
pub(crate) fn disconnect_with(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    pipe: &dyn PipeTransport,
    now: Instant,
    utc: &str,
) -> Result<(DashboardSnapshot, Option<LifecycleEvent>, DiagnosticEvent), ContractError> {
    let mode = state.lock().unwrap_or_else(PoisonError::into_inner).mode();
    let response = pipe.send(mode, &ControlRequest::Disconnect {})?;
    let status = match response {
        ControlResponse::Status(status) => status,
        ControlResponse::Refused(refusal) => {
            let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = guard.push_event(
                "warn",
                "handshake",
                format!("Disconnect request refused: {}", refusal.message),
            );
            return Err(map_refusal(&refusal));
        }
        _ => return Err(unexpected_response_error()),
    };

    let discovery = resolve_discovery(state, provider, false, now)?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    if status.state == ControlState::Disconnected {
        guard.service.reset_rates();
    }
    let (changed, _) = guard.service.record_status(status, now, utc);
    let seq = guard.next_sequence();
    let lifecycle_evt = changed.map(|next| build_lifecycle_event(&guard, next, None, utc, seq));
    let log = guard.push_event(
        "info",
        "handshake",
        "Sent disconnect request to MultiLink service.".to_owned(),
    );
    let window_seconds = guard.analytics_window_seconds;
    let snapshot = guard.service.build_snapshot(
        now,
        discovery,
        guard.last_doctor.clone(),
        guard.last_probes.clone(),
        guard.events.iter().cloned().collect(),
        guard.instance_id.clone(),
        seq,
        window_seconds,
    );
    Ok((snapshot, lifecycle_evt, log))
}

#[cfg(windows)]
pub(crate) struct PollTickOutcome {
    pub(crate) snapshot: Option<DashboardSnapshot>,
    pub(crate) lifecycle: Option<LifecycleEvent>,
    pub(crate) log: Option<DiagnosticEvent>,
}

#[cfg(windows)]
pub(crate) fn poll_tick_with(
    state: &Mutex<BackendState>,
    provider: &dyn ReadOnlyProvider,
    pipe: &dyn PipeTransport,
    now: Instant,
    utc: &str,
) -> PollTickOutcome {
    let mode = state.lock().unwrap_or_else(PoisonError::into_inner).mode();
    let response = pipe.send(mode, &ControlRequest::Status {});

    let should_discover = {
        let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.last_discovery.as_ref().is_none_or(|(_, captured)| {
            guard.preferences.auto_refresh_discovery
                && now.saturating_duration_since(*captured) >= DISCOVERY_CACHE_TTL
        })
    };
    let discovery = if should_discover {
        resolve_discovery(state, provider, true, now).ok()
    } else {
        state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last_discovery
            .as_ref()
            .map(|(snap, _)| snap.clone())
    };

    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    let (changed, log) = apply_status_response(&mut guard, response, now, utc);
    let emit_snap = changed.is_some() || guard.service.should_emit_periodic_snapshot();
    if !emit_snap {
        return PollTickOutcome {
            snapshot: None,
            lifecycle: None,
            log,
        };
    }
    let seq = guard.next_sequence();
    let lifecycle = changed.map(|next| build_lifecycle_event(&guard, next, None, utc, seq));
    let window_seconds = guard.analytics_window_seconds;
    let snapshot = discovery.map(|disc| {
        guard.service.build_snapshot(
            now,
            disc,
            guard.last_doctor.clone(),
            guard.last_probes.clone(),
            guard.events.iter().cloned().collect(),
            guard.instance_id.clone(),
            seq,
            window_seconds,
        )
    });
    PollTickOutcome {
        snapshot,
        lifecycle,
        log,
    }
}

pub(crate) fn get_settings_with(
    state: &Mutex<BackendState>,
) -> Result<AppSettingsView, ContractError> {
    let dir = {
        state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .prefs_dir
            .clone()
    };
    let prefs = load_preferences(dir.as_deref())?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.preferences = prefs.clone();
    Ok(build_settings_view(prefs))
}

pub(crate) fn update_settings_with(
    state: &Mutex<BackendState>,
    patch: ipc::SettingsPatch,
) -> Result<(AppSettingsView, DiagnosticEvent), ContractError> {
    validate_args(&patch)?;
    if patch.touches_backend_settings() {
        let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = guard.push_event(
            "warn",
            "ipc",
            "Rejected backend configuration change: multilink-control supports only Status, Plan, Connect, and Disconnect."
                .into(),
        );
        return Err(ContractError {
            code: "NOT_IMPLEMENTED",
            message: "The MultiLink service pipe (multilink-control) deliberately exposes only Status, Plan, Connect, and Disconnect and cannot change server, key, tunnel, scheduling, MTU, or adapter override settings."
                .into(),
            action_hint: Some(
                "Edit client.toml / DPAPI key files directly until a backend settings IPC decision is implemented (see CONTRACT_MISMATCHES.md)."
                    .into(),
            ),
            retryable: false,
        });
    }

    let dir = {
        state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .prefs_dir
            .clone()
    };
    let current = load_preferences(dir.as_deref())?;
    let next = apply_preferences_patch(&current, patch.preferences.as_ref());
    if patch.preferences.is_some() {
        save_preferences(dir.as_deref(), &next)?;
    }

    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    guard.preferences = next.clone();
    let event = guard.push_event(
        "info",
        "system",
        format!(
            "Saved local desktop preferences (theme={:?}, refresh_interval_ms={}).",
            next.theme, next.refresh_interval_ms
        ),
    );
    Ok((build_settings_view(next), event))
}

pub(crate) fn set_path_preference_with(
    state: &Mutex<BackendState>,
    patch: ipc::PathPreferencePatch,
) -> Result<DashboardSnapshot, ContractError> {
    validate_args(&patch)?;
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = guard.push_event(
        "warn",
        "ipc",
        "Rejected per-path setting update: multilink-control does not expose path configuration."
            .into(),
    );
    Err(ContractError {
        code: "NOT_IMPLEMENTED",
        message: "Per-path priority, backup, enable, and data-cap settings cannot be changed over the multilink-control named pipe."
            .into(),
        action_hint: Some(
            "Configure [[path]] entries in client.toml until backend path-preference IPC is approved (see CONTRACT_MISMATCHES.md)."
                .into(),
        ),
        retryable: false,
    })
}

pub(crate) fn export_diagnostics_preview_with(
    state: &Mutex<BackendState>,
    #[cfg(windows)] provider: &dyn ReadOnlyProvider,
    now: Instant,
    utc: &str,
) -> Result<(DiagnosticBundlePreview, DiagnosticEvent), ContractError> {
    #[cfg(windows)]
    let _ = resolve_discovery(state, provider, false, now);

    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(windows)]
    let caps = guard.service.capabilities();
    #[cfg(not(windows))]
    let caps = capabilities();

    #[cfg(windows)]
    let (discovery_ref, snapshot_summary) = {
        let discovery = guard.last_discovery.as_ref().map(|(d, _)| d.clone());
        let summary = match &discovery {
            Some(disc) => {
                let seq = guard.sequence;
                let events = guard.events.iter().cloned().collect();
                let snap = guard.service.build_snapshot(
                    now,
                    disc.clone(),
                    guard.last_doctor.clone(),
                    guard.last_probes.clone(),
                    events,
                    guard.instance_id.clone(),
                    seq,
                    guard.analytics_window_seconds,
                );
                serde_json::json!({
                    "evidence_source": snap.evidence_source,
                    "freshness": snap.freshness,
                    "connection": snap.connection,
                    "server": snap.server,
                    "aggregate": snap.aggregate,
                    "path_count": snap.paths.len(),
                })
            }
            None => serde_json::json!({
                "evidence_source": caps.evidence_source,
                "lifecycle": "unavailable",
                "note": "No discovery snapshot collected yet.",
            }),
        };
        (discovery, summary)
    };
    #[cfg(not(windows))]
    let (discovery_ref, snapshot_summary): (Option<DiscoverySnapshot>, serde_json::Value) = (
        None,
        serde_json::json!({
            "evidence_source": caps.evidence_source,
            "lifecycle": "unavailable",
        }),
    );

    let events: Vec<DiagnosticEvent> = guard.events.iter().cloned().collect();
    let preview = {
        let input = DiagnosticExportInput {
            exported_at_utc: utc,
            capabilities: &caps,
            snapshot_summary: &snapshot_summary,
            discovery: discovery_ref.as_ref(),
            doctor: guard.last_doctor.as_ref(),
            probes: guard.last_probes.as_ref(),
            events: &events,
            preferences: &guard.preferences,
        };
        build_diagnostic_preview(utc, &input)
    };
    let event = guard.push_event(
        "info",
        "system",
        format!(
            "Generated redacted diagnostic bundle preview ({} redaction categories).",
            preview.redacted_fields.len()
        ),
    );
    Ok((preview, event))
}

#[cfg(windows)]
fn is_system_class(class: CoreAdapterClass) -> bool {
    matches!(
        class,
        CoreAdapterClass::Loopback | CoreAdapterClass::Virtual | CoreAdapterClass::Tunnel
    )
}

#[cfg(windows)]
fn status_rank(status: &CoreInterfaceStatus) -> u8 {
    match status {
        CoreInterfaceStatus::Up => 0,
        CoreInterfaceStatus::Dormant | CoreInterfaceStatus::Testing => 1,
        CoreInterfaceStatus::Down | CoreInterfaceStatus::Unknown => 2,
    }
}

#[cfg(windows)]
pub(crate) fn assemble_readonly_snapshot(
    discovery: DiscoverySnapshot,
    doctor: Option<DoctorReport>,
    probes: Option<ProbeReport>,
    events: Vec<DiagnosticEvent>,
    instance_id: String,
    sequence: u64,
    window_seconds: u32,
) -> DashboardSnapshot {
    let mut sorted_indices: Vec<usize> = (0..discovery.adapters.len()).collect();
    sorted_indices.sort_by_key(|&i| {
        let a = &discovery.adapters[i];
        (
            is_system_class(a.classification.class),
            status_rank(&a.status),
            a.ipv4_metric.unwrap_or(u32::MAX),
            a.if_index,
        )
    });

    let mut path_labels = BTreeMap::new();
    let mut paths = Vec::with_capacity(sorted_indices.len());
    let mut standby_paths = 0usize;

    for (rank_zero, idx) in sorted_indices.into_iter().enumerate() {
        let adapter = &discovery.adapters[idx];
        let excluded = is_system_class(adapter.classification.class);
        if !excluded {
            standby_paths += 1;
            path_labels.insert(
                adapter.luid.clone(),
                PathLabel {
                    name: adapter.name.clone(),
                    adapter_class: adapter.classification.class,
                },
            );
        }
        let network_identity = adapter
            .ipv4_addresses
            .first()
            .or_else(|| adapter.ipv6_addresses.first())
            .map(|ip| format!("{}/{}", ip.address, ip.prefix_length));

        paths.push(BondedPathView {
            path_id: None,
            adapter_if_index: adapter.if_index,
            adapter_luid: adapter.luid.clone(),
            name: adapter.name.clone(),
            description: adapter.description.clone(),
            adapter_class: adapter.classification.class,
            network_identity,
            interface_status: adapter.status.clone(),
            bonding_state: if excluded { "excluded" } else { "standby" },
            enabled: !excluded,
            backup: false,
            priority: rank_zero + 1,
            weight_share_pct: None,
            download_bps: None,
            upload_bps: None,
            link_speed_bps: adapter.link_speed_bps,
            srtt_ms: None,
            min_rtt_ms: None,
            queue_delay_ms: None,
            loss_pct: None,
            rx_bytes: None,
            tx_bytes: None,
            inflight_bytes: None,
            inflight_cap_bytes: None,
            data_limit_bytes: None,
            observed_endpoint: None,
            warnings: adapter.notes.clone(),
            evidence: adapter.classification.evidence.clone(),
        });
    }

    let total_adapters = discovery.adapters.len();
    let captured_at_utc = discovery.timestamp_utc.clone();

    DashboardSnapshot {
        evidence_source: "local",
        freshness: FreshnessMeta {
            captured_at_utc,
            age_ms: Some(0),
            stale: false,
            note: Some(
                "Live read-only Windows adapter discovery via multilink-core; tunnel service is not connected."
                    .into(),
            ),
            instance_id: Some(instance_id),
            sequence: Some(sequence),
        },
        connection: ConnectionState {
            lifecycle: "unavailable",
            bonding_mode: "automatic",
            policy: "balanced",
            session_id: None,
            connected_since_utc: None,
            uptime_seconds: None,
            reconnect_attempts: 0,
            last_error: Some(ContractError {
                code: "SERVICE_UNAVAILABLE",
                message: "MultiLink tunnel service is not connected yet (read-only discovery mode)."
                    .into(),
                action_hint: Some(
                    "Real Windows adapters are listed below; tunnel and settings controls remain disabled until service IPC is wired."
                        .into(),
                ),
                retryable: false,
            }),
        },
        server: ServerStatus {
            endpoint: None,
            label: None,
            status: "unknown",
            rtt_ms: None,
            handshake_protocol: HANDSHAKE_PROTOCOL,
            server_key_fingerprint: None,
            psk_configured: false,
            replay_window_bits: 4096,
            effective_inner_mtu: None,
            configured_inner_mtu: 1400,
        },
        aggregate: AggregateMetrics {
            download_bps: None,
            upload_bps: None,
            combined_bps: None,
            sample_window_ms: 1000,
            active_paths: 0,
            standby_paths,
            total_adapters,
            total_rx_bytes: None,
            total_tx_bytes: None,
            protocol_overhead_ppm: None,
            wire_overhead_ppm: None,
            overhead_note: None,
            reorder: None,
            transport: None,
        },
        paths,
        discovery: Some(discovery),
        doctor,
        probes,
        analytics: AnalyticsSeries {
            window_seconds,
            path_labels,
            samples: Vec::new(),
        },
        events,
    }
}

pub(crate) fn utc_now_rfc3339() -> String {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format_unix_rfc3339(duration.as_secs(), duration.subsec_millis())
}

fn format_unix_rfc3339(secs: u64, millis: u32) -> String {
    let days = (secs / 86_400) as i64;
    let seconds_of_day = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    let hour = seconds_of_day / 3_600;
    let minute = (seconds_of_day % 3_600) / 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn civil_from_days(days_since_unix_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_unix_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unix_epoch_and_leap_day() {
        assert_eq!(format_unix_rfc3339(0, 5), "1970-01-01T00:00:00.005Z");
        // 2024-02-29T12:34:56.789Z = 19782 days * 86400 + 12*3600 + 34*60 + 56
        let secs = 19_782 * 86_400 + 12 * 3_600 + 34 * 60 + 56;
        assert_eq!(format_unix_rfc3339(secs, 789), "2024-02-29T12:34:56.789Z");
    }

    #[cfg(windows)]
    mod windows_tests {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use multilink_core::{
            AdapterCounters, AdapterInfo, Classification, Evidence, IpAddressInfo, ProbeSummary,
        };

        use super::*;

        struct FakeProvider {
            adapter_count: usize,
            discover_calls: AtomicUsize,
            probe_calls: AtomicUsize,
            fail_discover: bool,
        }

        impl FakeProvider {
            fn sample_adapter(&self, index: usize) -> AdapterInfo {
                let class = if index == 0 {
                    CoreAdapterClass::Loopback
                } else if index % 2 == 1 {
                    CoreAdapterClass::UsbTether
                } else {
                    CoreAdapterClass::Wifi
                };
                AdapterInfo {
                    name: format!("Adapter {index}"),
                    description: format!("Synthetic Adapter {index}"),
                    if_index: (index + 1) as u32,
                    ipv6_if_index: None,
                    luid: format!("0x{:016X}", (index + 1) as u64),
                    mac: Some("02-00-00-00-00-01".into()),
                    status: if class == CoreAdapterClass::Loopback || !index.is_multiple_of(3) {
                        CoreInterfaceStatus::Up
                    } else {
                        CoreInterfaceStatus::Down
                    },
                    adapter_type: "ethernet_csmacd".into(),
                    classification: Classification {
                        class,
                        confidence: "high".into(),
                        evidence: vec![Evidence {
                            kind: "pnp_bus".into(),
                            detail: "USB".into(),
                        }],
                    },
                    ipv4_addresses: vec![IpAddressInfo {
                        address: format!("192.0.2.{}", (index % 200) + 1),
                        prefix_length: 24,
                    }],
                    ipv6_addresses: Vec::new(),
                    gateways: vec!["192.0.2.254".into()],
                    dns_servers: Vec::new(),
                    ipv4_metric: Some((index + 1) as u32 * 5),
                    ipv6_metric: None,
                    mtu: Some(1500),
                    link_speed_bps: Some(100_000_000),
                    receive_link_speed_bps: Some(100_000_000),
                    transmit_link_speed_bps: Some(100_000_000),
                    counters: AdapterCounters {
                        rx_bytes: Some(9_999_999),
                        tx_bytes: Some(1_111_111),
                        rx_unicast_packets: Some(100),
                        tx_unicast_packets: Some(50),
                    },
                    notes: Vec::new(),
                }
            }
        }

        impl ReadOnlyProvider for FakeProvider {
            fn discover(&self, _options: &DiscoveryOptions) -> Result<DiscoverySnapshot, String> {
                self.discover_calls.fetch_add(1, Ordering::Relaxed);
                if self.fail_discover {
                    return Err("win32 failure".into());
                }
                Ok(DiscoverySnapshot {
                    timestamp_utc: "2026-12-31T12:00:00.000Z".into(),
                    hostname: Some("HOST-REDACTED".into()),
                    os: "windows".into(),
                    adapters: (0..self.adapter_count)
                        .map(|i| self.sample_adapter(i))
                        .collect(),
                    routes: Vec::new(),
                    default_routes: Vec::new(),
                    warnings: Vec::new(),
                })
            }

            fn doctor(&self, _options: &DiscoveryOptions) -> Result<DoctorReport, String> {
                Ok(DoctorReport {
                    timestamp_utc: "2026-12-31T12:00:01.000Z".into(),
                    ok: true,
                    checks: Vec::new(),
                })
            }

            fn probes(
                &self,
                _selector: Option<&str>,
                targets: &[ProbeTarget],
                timeout_ms: u64,
                _options: &DiscoveryOptions,
            ) -> Result<ProbeReport, String> {
                self.probe_calls.fetch_add(1, Ordering::Relaxed);
                Ok(ProbeReport {
                    timestamp_utc: "2026-12-31T12:00:02.000Z".into(),
                    timeout_ms,
                    targets: targets.to_vec(),
                    results: Vec::new(),
                    summary: ProbeSummary {
                        total: 0,
                        succeeded: 0,
                        failed: 0,
                    },
                })
            }
        }

        #[test]
        fn snapshot_keeps_dynamic_paths_and_leaves_tunnel_null_without_running_probes() {
            let state = Mutex::new(BackendState::default());
            let provider = FakeProvider {
                adapter_count: 12, // More than 8 to verify no fixed device cap.
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };

            let snap = snapshot_with_provider(
                &state,
                &provider,
                ipc::SnapshotRequest {
                    window_seconds: Some(300),
                },
            )
            .unwrap();

            assert_eq!(provider.probe_calls.load(Ordering::Relaxed), 0);
            assert!(snap.probes.is_none());
            assert_eq!(snap.evidence_source, "local");
            assert_eq!(snap.connection.lifecycle, "unavailable");
            assert_eq!(snap.paths.len(), 12);
            assert_eq!(snap.aggregate.active_paths, 0);
            assert_eq!(snap.aggregate.standby_paths, 11);
            assert_eq!(snap.aggregate.download_bps, None);
            assert_eq!(snap.aggregate.upload_bps, None);
            assert_eq!(snap.aggregate.total_rx_bytes, None);
            assert_eq!(snap.aggregate.total_tx_bytes, None);
            assert_eq!(snap.analytics.window_seconds, 300);

            for path in &snap.paths {
                assert_eq!(path.download_bps, None);
                assert_eq!(path.upload_bps, None);
                assert_eq!(path.srtt_ms, None);
                assert_eq!(path.loss_pct, None);
                assert_eq!(path.rx_bytes, None);
                assert_eq!(path.tx_bytes, None);
            }
            assert_eq!(snap.paths.last().unwrap().bonding_state, "excluded");
        }

        #[test]
        fn probes_run_only_when_explicitly_requested_and_doctor_is_cached() {
            let state = Mutex::new(BackendState::default());
            let provider = FakeProvider {
                adapter_count: 2,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };

            let (doc, _) =
                doctor_with_provider(&state, &provider, ipc::DiscoveryRequest { overrides: None })
                    .unwrap();
            assert!(doc.ok);

            let (probe, event) = probes_with_provider(
                &state,
                &provider,
                ipc::ProbeRequest {
                    interface: Some("Ethernet 99".into()),
                    timeout_ms: Some(1500),
                    ipv4_target: Some("192.0.2.1:443".parse().unwrap()),
                    ipv6_target: None,
                },
            )
            .unwrap();
            assert_eq!(provider.probe_calls.load(Ordering::Relaxed), 1);
            assert_eq!(probe.targets[0].address, "192.0.2.1");
            assert!(!event.message.contains("192.0.2.1"));
            assert!(!event.message.contains("Ethernet 99"));

            let snap = snapshot_with_provider(
                &state,
                &provider,
                ipc::SnapshotRequest {
                    window_seconds: None,
                },
            )
            .unwrap();
            assert!(snap.doctor.is_some());
            assert!(snap.probes.is_some());
        }

        #[test]
        fn invalid_override_selector_is_refused_and_discovery_error_is_typed() {
            let state = Mutex::new(BackendState::default());
            let provider = FakeProvider {
                adapter_count: 1,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: true,
            };
            let mut bad = BTreeMap::new();
            bad.insert("Wi-Fi=bad".into(), ipc::AdapterClass::Wifi);
            let err = discover_with_provider(
                &state,
                &provider,
                ipc::DiscoveryRequest {
                    overrides: Some(bad),
                },
            )
            .unwrap_err();
            assert_eq!(err.code, "VALIDATION_ERROR");

            let err = discover_with_provider(
                &state,
                &provider,
                ipc::DiscoveryRequest { overrides: None },
            )
            .unwrap_err();
            assert_eq!(err.code, "DISCOVERY_FAILED");
            assert!(err.retryable);
        }

        #[test]
        fn real_windows_discovery_runs_and_events_stay_redacted() {
            let state = Mutex::new(BackendState::default());
            let snap = snapshot_with_provider(
                &state,
                &NativeWindowsProvider,
                ipc::SnapshotRequest {
                    window_seconds: Some(60),
                },
            )
            .unwrap();
            assert_eq!(snap.connection.lifecycle, "unavailable");
            assert!(snap.probes.is_none());
            for evt in &snap.events {
                assert!(evt.redacted);
            }
        }

        #[test]
        fn full_plan_connect_disconnect_and_poll_flow_over_fake_transport() {
            use std::collections::VecDeque;

            use crate::control::{
                ControlErrorCode, ControlPlan, ControlRefusal, ControlStatus, ControlTunnel,
            };

            struct ScriptPipe {
                replies: Mutex<VecDeque<Result<ControlResponse, ContractError>>>,
                sent_modes: Mutex<Vec<PipeMode>>,
            }

            impl PipeTransport for ScriptPipe {
                fn send(
                    &self,
                    mode: PipeMode,
                    _request: &ControlRequest,
                ) -> Result<ControlResponse, ContractError> {
                    self.sent_modes.lock().unwrap().push(mode);
                    self.replies.lock().unwrap().pop_front().unwrap()
                }
            }

            let connected_status = |sent: u64, rx: u64| {
                ControlResponse::Status(ControlStatus {
                    state: ControlState::Connected,
                    simulated: true,
                    tunnel: Some(ControlTunnel {
                        server: "127.0.0.1:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: sent,
                        received_bytes: rx,
                        paths: Vec::new(),
                        last_problem: None,
                    }),
                    last_error: None,
                })
            };

            let pipe = ScriptPipe {
                replies: Mutex::new(VecDeque::from([
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Disconnected,
                        simulated: true,
                        tunnel: None,
                        last_error: None,
                    })),
                    Ok(ControlResponse::Plan(ControlPlan {
                        plan_id: "plan-abc".into(),
                        simulated: true,
                        networks: vec!["Adapter 1".into()],
                        changes: vec!["add a virtual network adapter named MultiLink".into()],
                        warnings: vec!["no IPv6".into()],
                    })),
                    Ok(ControlResponse::Refused(ControlRefusal::new(
                        ControlErrorCode::ValidationError,
                        "plan already used",
                    ))),
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Disconnected,
                        simulated: true,
                        tunnel: None,
                        last_error: None,
                    })),
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Connecting,
                        simulated: true,
                        tunnel: None,
                        last_error: None,
                    })),
                    Ok(connected_status(100, 200)),
                    Ok(connected_status(1_100, 2_200)),
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Disconnected,
                        simulated: true,
                        tunnel: None,
                        last_error: None,
                    })),
                ])),
                sent_modes: Mutex::new(Vec::new()),
            };
            let provider = FakeProvider {
                adapter_count: 2,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };
            let state = Mutex::new(BackendState::new(PipeMode::Simulation));
            let t0 = Instant::now();

            let (caps, lc0, _) =
                query_capabilities_with(&state, &pipe, t0, "2026-12-31T12:00:00.000Z");
            assert_eq!(caps.evidence_source, "simulated");
            assert!(caps.features.tunnel_control);
            assert!(!caps.features.wintun_routing);
            assert_eq!(lc0.unwrap().lifecycle, "disconnected");

            let (plan, _) = plan_connect_with(&state, &provider, &pipe, t0).unwrap();
            assert_eq!(plan.plan_id, "plan-abc");

            // Refusal is returned honestly with VALIDATION_ERROR.
            let refused = connect_with(
                &state,
                &provider,
                &pipe,
                ipc::ConnectRequest {
                    plan_id: "stale".into(),
                    confirmed: true,
                },
                t0,
                "2026-12-31T12:00:00.000Z",
            )
            .unwrap_err();
            assert_eq!(refused.code, "VALIDATION_ERROR");

            // First select a 5m analytics window and verify connect/disconnect preserve it.
            let (win_snap, _, _) = query_snapshot_with(
                &state,
                &provider,
                &pipe,
                ipc::SnapshotRequest {
                    window_seconds: Some(300),
                },
                false,
                t0,
                "2026-12-31T12:00:00.500Z",
            )
            .unwrap();
            assert_eq!(win_snap.analytics.window_seconds, 300);

            // Valid confirm transitions to handshaking (`Connecting`).
            let (snap_conn, lc_conn, _) = connect_with(
                &state,
                &provider,
                &pipe,
                ipc::ConnectRequest {
                    plan_id: "plan-abc".into(),
                    confirmed: true,
                },
                t0,
                "2026-12-31T12:00:01.000Z",
            )
            .unwrap();
            assert_eq!(snap_conn.connection.lifecycle, "handshaking");
            assert_eq!(snap_conn.analytics.window_seconds, 300);
            assert_eq!(lc_conn.unwrap().lifecycle, "handshaking");

            // Poll ticks collect 2 real samples and emit snapshot/lifecycle.
            let tick1 = poll_tick_with(
                &state,
                &provider,
                &pipe,
                t0 + Duration::from_secs(1),
                "2026-12-31T12:00:02.000Z",
            );
            assert_eq!(tick1.lifecycle.unwrap().lifecycle, "connected");
            assert_eq!(tick1.snapshot.unwrap().aggregate.upload_bps, None);

            let tick2 = poll_tick_with(
                &state,
                &provider,
                &pipe,
                t0 + Duration::from_secs(2),
                "2026-12-31T12:00:03.000Z",
            );
            assert!(tick2.lifecycle.is_none());
            let snap2 = tick2.snapshot.unwrap();
            assert_eq!(snap2.aggregate.upload_bps, Some(8_000));
            assert_eq!(snap2.aggregate.download_bps, Some(16_000));

            // Disconnect returns clean disconnected snapshot.
            let (disc_snap, lc_disc, _) = disconnect_with(
                &state,
                &provider,
                &pipe,
                t0 + Duration::from_secs(3),
                "2026-12-31T12:00:04.000Z",
            )
            .unwrap();
            assert_eq!(disc_snap.connection.lifecycle, "disconnected");
            assert_eq!(disc_snap.analytics.window_seconds, 300);
            assert_eq!(lc_disc.unwrap().lifecycle, "disconnected");
            assert!(
                pipe.sent_modes
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|m| *m == PipeMode::Simulation)
            );
        }

        #[test]
        fn settings_persists_only_local_preferences_and_refuses_backend_mutations() {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "multilink-readonly-prefs-{}-{nanos}",
                std::process::id()
            ));
            let state = Mutex::new(BackendState::new(PipeMode::Service));
            assert!(
                state
                    .lock()
                    .unwrap()
                    .init_preferences(Some(dir.clone()))
                    .is_none()
            );

            let initial = get_settings_with(&state).unwrap();
            assert!(initial.local_preferences_only);
            assert!(initial.backend_config_reason.is_some());
            assert_eq!(initial.configured_inner_mtu, None);
            assert_eq!(initial.server.host, None);
            assert_eq!(initial.preferences.refresh_interval_ms, 1000);

            // Saving local UI preferences persists on disk cleanly.
            let patch: ipc::SettingsPatch = serde_json::from_value(serde_json::json!({
                "preferences": {
                    "theme": "light",
                    "refresh_interval_ms": 2500,
                    "minimize_to_tray": true,
                    "auto_refresh_discovery": false
                }
            }))
            .unwrap();
            let (updated, _) = update_settings_with(&state, patch).unwrap();
            assert_eq!(updated.preferences.theme, ipc::Theme::Light);
            assert_eq!(updated.preferences.refresh_interval_ms, 2500);

            // Reloading in a fresh state retrieves persisted UI preferences.
            let reloaded_state = Mutex::new(BackendState::new(PipeMode::Service));
            assert!(
                reloaded_state
                    .lock()
                    .unwrap()
                    .init_preferences(Some(dir.clone()))
                    .is_none()
            );
            let reloaded = get_settings_with(&reloaded_state).unwrap();
            assert_eq!(reloaded.preferences, updated.preferences);

            // Attempting to alter server/MTU/policy fails cleanly with NOT_IMPLEMENTED
            // without overwriting saved preferences.
            let mixed: ipc::SettingsPatch = serde_json::from_value(serde_json::json!({
                "configured_inner_mtu": 1300,
                "preferences": { "refresh_interval_ms": 5000 }
            }))
            .unwrap();
            let err = update_settings_with(&state, mixed).unwrap_err();
            assert_eq!(err.code, "NOT_IMPLEMENTED");
            assert_eq!(
                get_settings_with(&state)
                    .unwrap()
                    .preferences
                    .refresh_interval_ms,
                2500
            );

            let path_err = set_path_preference_with(
                &state,
                ipc::PathPreferencePatch {
                    selector: "Wi-Fi".into(),
                    enabled: Some(true),
                    priority: Some(1),
                    backup: Some(false),
                    data_limit_gb: Some(Some(100)),
                },
            )
            .unwrap_err();
            assert_eq!(path_err.code, "NOT_IMPLEMENTED");

            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn diagnostic_export_preview_scrubs_secrets_macs_ips_and_user_paths() {
            let fake_key = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
            let state = Mutex::new(BackendState::new(PipeMode::Service));
            {
                let mut guard = state.lock().unwrap();
                guard.push_event(
                    "warn",
                    "ipc",
                    format!(
                        "Leaked test psk=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA= key={fake_key} mac=aa:bb:cc:dd:ee:ff peer=203.0.113.77:51820 path=C:\\Users\\AliceHidden\\keys"
                    ),
                );
            }
            let provider = FakeProvider {
                adapter_count: 2,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };

            let (preview, _) = export_diagnostics_preview_with(
                &state,
                &provider,
                Instant::now(),
                "2026-12-31T14:05:00Z",
            )
            .unwrap();
            for needle in [
                fake_key,
                "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
                "aa:bb:cc:dd:ee:ff",
                "203.0.113.77",
                "192.0.2.",
                "AliceHidden",
            ] {
                assert!(
                    !preview.json_preview.contains(needle),
                    "exported preview retained `{needle}`:\n{}",
                    preview.json_preview
                );
            }
            assert!(preview.redacted_fields.iter().any(|f| f == "mac_addresses"));
            assert!(preview.redacted_fields.iter().any(|f| f == "ip_addresses"));
            assert!(
                preview
                    .redacted_fields
                    .iter()
                    .any(|f| f == "secrets_and_keys")
            );
        }

        #[test]
        fn empty_adapters_rejected_plan_reconnecting_and_service_disappearance_handled() {
            use std::collections::VecDeque;

            use crate::control::{
                ControlErrorCode, ControlRefusal, ControlStatus, ControlTunnel, map_pipe_io_error,
            };

            struct EdgePipe {
                replies: Mutex<VecDeque<Result<ControlResponse, ContractError>>>,
            }

            impl PipeTransport for EdgePipe {
                fn send(
                    &self,
                    _mode: PipeMode,
                    _request: &ControlRequest,
                ) -> Result<ControlResponse, ContractError> {
                    self.replies.lock().unwrap().pop_front().unwrap()
                }
            }

            let empty_provider = FakeProvider {
                adapter_count: 0,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };
            let state = Mutex::new(BackendState::new(PipeMode::Service));
            let t0 = Instant::now();

            // Missing/empty adapter discovery returns 0 adapters and 0 paths cleanly.
            let empty_snap = snapshot_with_provider(
                &state,
                &empty_provider,
                ipc::SnapshotRequest {
                    window_seconds: Some(60),
                },
            )
            .unwrap();
            assert_eq!(empty_snap.aggregate.total_adapters, 0);
            assert!(empty_snap.paths.is_empty());

            // Rejected plan, malformed/unexpected response, WaitingForNetwork -> Disconnect, Reconnecting, Disconnecting, and disappearance.
            let pipe = EdgePipe {
                replies: Mutex::new(VecDeque::from([
                    Ok(ControlResponse::Refused(ControlRefusal::new(
                        ControlErrorCode::ConfigError,
                        "no networks active",
                    ))),
                    // Unexpected response variant (`Status` when `Plan` was requested).
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Disconnected,
                        simulated: false,
                        tunnel: None,
                        last_error: None,
                    })),
                    // Transition to WaitingForNetwork (`discovering`) then Disconnect while waiting.
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::WaitingForNetwork,
                        simulated: false,
                        tunnel: None,
                        last_error: None,
                    })),
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Disconnecting,
                        simulated: false,
                        tunnel: None,
                        last_error: None,
                    })),
                    // Active Connected -> Reconnecting -> sudden pipe loss (stale=true).
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Connected,
                        simulated: false,
                        tunnel: Some(ControlTunnel {
                            server: "198.51.100.10:51820".parse().unwrap(),
                            address: "10.77.0.2".parse().unwrap(),
                            dns: "9.9.9.9".parse().unwrap(),
                            mtu: 1400,
                            sent_bytes: 500,
                            received_bytes: 900,
                            paths: Vec::new(),
                            last_problem: None,
                        }),
                        last_error: None,
                    })),
                    Ok(ControlResponse::Status(ControlStatus {
                        state: ControlState::Reconnecting,
                        simulated: false,
                        tunnel: None,
                        last_error: None,
                    })),
                    Err(map_pipe_io_error(
                        PipeMode::Service,
                        &std::io::Error::from(std::io::ErrorKind::InvalidData),
                    )),
                ])),
            };

            let plan_refused = plan_connect_with(&state, &empty_provider, &pipe, t0).unwrap_err();
            assert_eq!(plan_refused.code, "CONFIG_ERROR");

            let unexpected = plan_connect_with(&state, &empty_provider, &pipe, t0).unwrap_err();
            assert_eq!(unexpected.code, "INTERNAL_ERROR");

            let t_wait = t0 + Duration::from_secs(1);
            let wait_tick = poll_tick_with(
                &state,
                &empty_provider,
                &pipe,
                t_wait,
                "2026-12-31T15:00:01Z",
            );
            assert_eq!(wait_tick.lifecycle.unwrap().lifecycle, "discovering");

            let (disc_snap, disc_lc, _) = disconnect_with(
                &state,
                &empty_provider,
                &pipe,
                t0 + Duration::from_secs(2),
                "2026-12-31T15:00:02Z",
            )
            .unwrap();
            assert_eq!(disc_snap.connection.lifecycle, "disconnecting");
            assert_eq!(disc_lc.unwrap().lifecycle, "disconnecting");

            let conn_tick = poll_tick_with(
                &state,
                &empty_provider,
                &pipe,
                t0 + Duration::from_secs(3),
                "2026-12-31T15:00:03Z",
            );
            assert_eq!(conn_tick.lifecycle.unwrap().lifecycle, "connected");
            assert_eq!(conn_tick.snapshot.unwrap().evidence_source, "field");

            let reconn_tick = poll_tick_with(
                &state,
                &empty_provider,
                &pipe,
                t0 + Duration::from_secs(4),
                "2026-12-31T15:00:04Z",
            );
            assert_eq!(reconn_tick.lifecycle.unwrap().lifecycle, "reconnecting");

            // Malformed / vanished pipe while Reconnecting stays stale rather than pretending Disconnected.
            let lost_tick = poll_tick_with(
                &state,
                &empty_provider,
                &pipe,
                t0 + Duration::from_secs(6),
                "2026-12-31T15:00:06Z",
            );
            let stale_snap = lost_tick.snapshot.unwrap();
            assert!(stale_snap.freshness.stale);
            assert_eq!(stale_snap.connection.lifecycle, "reconnecting");
            assert_eq!(
                stale_snap.connection.last_error.unwrap().code,
                "INTERNAL_ERROR"
            );
        }

        #[test]
        fn auto_refresh_discovery_controls_background_polling_but_not_manual_refresh() {
            struct StaticPipe;

            impl PipeTransport for StaticPipe {
                fn send(
                    &self,
                    _mode: PipeMode,
                    _request: &ControlRequest,
                ) -> Result<ControlResponse, ContractError> {
                    Ok(ControlResponse::Status(crate::control::ControlStatus {
                        state: ControlState::Disconnected,
                        simulated: true,
                        tunnel: None,
                        last_error: None,
                    }))
                }
            }

            let pipe = StaticPipe;
            let t0 = Instant::now();
            let off = Mutex::new(BackendState::new(PipeMode::Simulation));
            off.lock().unwrap().preferences.auto_refresh_discovery = false;
            let provider_off = FakeProvider {
                adapter_count: 2,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };
            let _ = poll_tick_with(&off, &provider_off, &pipe, t0, "2026-12-31T16:00:00.000Z");
            assert_eq!(provider_off.discover_calls.load(Ordering::Relaxed), 1);
            let _ = poll_tick_with(
                &off,
                &provider_off,
                &pipe,
                t0 + Duration::from_secs(30),
                "2026-12-31T16:00:30.000Z",
            );
            assert_eq!(
                provider_off.discover_calls.load(Ordering::Relaxed),
                1,
                "disabled auto-refresh must not re-run background discovery"
            );

            let (snap, _, _) = query_snapshot_with(
                &off,
                &provider_off,
                &pipe,
                ipc::SnapshotRequest {
                    window_seconds: Some(60),
                },
                true,
                t0 + Duration::from_secs(31),
                "2026-12-31T16:00:31.000Z",
            )
            .unwrap();
            assert_eq!(provider_off.discover_calls.load(Ordering::Relaxed), 2);
            assert_eq!(snap.paths.len(), 2);

            let on = Mutex::new(BackendState::new(PipeMode::Simulation));
            let provider_on = FakeProvider {
                adapter_count: 2,
                discover_calls: AtomicUsize::new(0),
                probe_calls: AtomicUsize::new(0),
                fail_discover: false,
            };
            let _ = poll_tick_with(&on, &provider_on, &pipe, t0, "2026-12-31T16:00:00.000Z");
            assert_eq!(provider_on.discover_calls.load(Ordering::Relaxed), 1);
            let _ = poll_tick_with(
                &on,
                &provider_on,
                &pipe,
                t0 + Duration::from_secs(2),
                "2026-12-31T16:00:02.000Z",
            );
            assert_eq!(provider_on.discover_calls.load(Ordering::Relaxed), 1);
            let _ = poll_tick_with(
                &on,
                &provider_on,
                &pipe,
                t0 + Duration::from_secs(6),
                "2026-12-31T16:00:06.000Z",
            );
            assert_eq!(provider_on.discover_calls.load(Ordering::Relaxed), 2);
        }
    }
}
