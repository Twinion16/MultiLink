//! Windows named-pipe client for `multilink-control` (`SERVICE_PIPE` or explicit `--simulation`),
//! pipe owner verification, clear error classification, counter-rate math, and state joining.

#[cfg(windows)]
use std::collections::{BTreeMap, HashSet, VecDeque};
#[cfg(windows)]
use std::io::{self, ErrorKind};
#[cfg(windows)]
use std::net::Ipv4Addr;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::model::{
    AdapterClass, AggregateMetrics, AnalyticsPathSample, AnalyticsSample, AnalyticsSeries,
    BackendCapabilities, BackendFeatureFlags, BondedPathView, ConnectDryRunPlan, ConnectionState,
    ContractError, DashboardSnapshot, DiagnosticEvent, DiscoverySnapshot, DoctorReport,
    FreshnessMeta, InterfaceStatus, PathLabel, PlannedAction, ProbeReport, SelectedPath,
    ServerStatus,
};

#[cfg(windows)]
pub use multilink_control::messages::{
    ErrorCode as ControlErrorCode, Path as ControlPath, Plan as ControlPlan,
    Refusal as ControlRefusal, Request as ControlRequest, Response as ControlResponse,
    State as ControlState, Status as ControlStatus, Tunnel as ControlTunnel,
};

#[cfg(windows)]
const HANDSHAKE_PROTOCOL: &str = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
#[cfg(windows)]
const MIN_RATE_SAMPLE_WINDOW: Duration = Duration::from_millis(50);
#[cfg(windows)]
const MAX_ANALYTICS_SAMPLES: usize = 960;
#[cfg(windows)]
const ERROR_PIPE_BUSY_RAW: i32 = 231;

/// Explicit choice at app start; never falls back silently from Service to Simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeMode {
    Service,
    Simulation,
}

impl PipeMode {
    pub fn from_args<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        if args.into_iter().any(|arg| arg.as_ref() == "--simulation") {
            Self::Simulation
        } else {
            Self::Service
        }
    }

    pub fn is_simulation(self) -> bool {
        matches!(self, Self::Simulation)
    }
}

#[cfg(windows)]
pub(crate) trait PipeTransport: Send + Sync {
    fn send(
        &self,
        mode: PipeMode,
        request: &ControlRequest,
    ) -> Result<ControlResponse, ContractError>;
}

#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct WindowsPipeTransport;

#[cfg(windows)]
impl PipeTransport for WindowsPipeTransport {
    fn send(
        &self,
        mode: PipeMode,
        request: &ControlRequest,
    ) -> Result<ControlResponse, ContractError> {
        use multilink_control::pipe::{self, Owner};
        use multilink_control::{SERVICE_PIPE, SIMULATION_PIPE};

        let result = match mode {
            PipeMode::Service => pipe::request(SERVICE_PIPE, &Owner::Service, request),
            PipeMode::Simulation => {
                let user = pipe::current_user().map_err(|err| ContractError {
                    code: "INTERNAL_ERROR",
                    message: format!(
                        "Cannot resolve current Windows user for simulation pipe: {err}"
                    ),
                    action_hint: None,
                    retryable: false,
                })?;
                pipe::request(SIMULATION_PIPE, &Owner::Me(user), request)
            }
        };
        result.map_err(|err| map_pipe_io_error(mode, &err))
    }
}

/// Convert `io::Error` from `multilink_control::pipe` into actionable `ContractError`s
/// distinguishing missing service, ACL access denied, fake pipe owner, timeout, and
/// mid-stream pipe termination.
#[cfg(windows)]
pub(crate) fn map_pipe_io_error(mode: PipeMode, error: &io::Error) -> ContractError {
    let raw = error.raw_os_error();
    let kind = error.kind();

    if kind == ErrorKind::NotFound {
        return match mode {
            PipeMode::Simulation => ContractError {
                code: "SERVICE_UNAVAILABLE",
                message: "The MultiLink simulation service is not running.".into(),
                action_hint: Some(
                    "Start `multilinkd simulate <config>` in a separate terminal, then click Recheck."
                        .into(),
                ),
                retryable: true,
            },
            PipeMode::Service => ContractError {
                code: "SERVICE_UNAVAILABLE",
                message: "The MultiLink service is not running.".into(),
                action_hint: Some(
                    "Read-only adapter discovery stays active; connect controls stay disabled until the service is started."
                        .into(),
                ),
                retryable: true,
            },
        };
    }

    if kind == ErrorKind::PermissionDenied {
        if raw.is_none() && error.to_string().contains("poses as") {
            return ContractError {
                code: "SERVICE_UNAVAILABLE",
                message:
                    "Pipe security check failed: another program poses as the MultiLink service."
                        .into(),
                action_hint: Some(
                    "Refusing to trust an unverified pipe owner. Close the unauthorized process."
                        .into(),
                ),
                retryable: false,
            };
        }
        return ContractError {
            code: "PRIVILEGE_REQUIRED",
            message:
                "Access denied: only administrators and the user who installed MultiLink can control the service."
                    .into(),
            action_hint: Some(
                "Sign in with the installing Windows account or run as an authorized administrator."
                    .into(),
            ),
            retryable: false,
        };
    }

    if kind == ErrorKind::TimedOut || raw == Some(ERROR_PIPE_BUSY_RAW) {
        return ContractError {
            code: "SERVICE_UNAVAILABLE",
            message: "Timed out waiting for the MultiLink service pipe.".into(),
            action_hint: Some("The service may be busy or unresponsive; retry shortly.".into()),
            retryable: true,
        };
    }

    if matches!(
        kind,
        ErrorKind::UnexpectedEof
            | ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
    ) {
        return ContractError {
            code: "SERVICE_UNAVAILABLE",
            message:
                "The MultiLink service closed the pipe connection unexpectedly before answering."
                    .into(),
            action_hint: Some(
                "Check whether the service stopped or restarted, then recheck.".into(),
            ),
            retryable: true,
        };
    }

    if kind == ErrorKind::InvalidData {
        return ContractError {
            code: "INTERNAL_ERROR",
            message: format!("The MultiLink service returned an invalid pipe message: {error}"),
            action_hint: Some(
                "Verify that the desktop app and service are matching builds.".into(),
            ),
            retryable: false,
        };
    }

    ContractError {
        code: "SERVICE_UNAVAILABLE",
        message: format!("Cannot reach the MultiLink service pipe: {error}"),
        action_hint: Some("Verify the service state and retry.".into()),
        retryable: true,
    }
}

#[cfg(windows)]
pub(crate) fn map_refusal(refusal: &ControlRefusal) -> ContractError {
    let code = match refusal.code {
        ControlErrorCode::ValidationError => "VALIDATION_ERROR",
        ControlErrorCode::ConfigError => "CONFIG_ERROR",
        ControlErrorCode::PrivilegeRequired => "PRIVILEGE_REQUIRED",
        ControlErrorCode::NotImplemented => "NOT_IMPLEMENTED",
        ControlErrorCode::InternalError => "INTERNAL_ERROR",
    };
    ContractError {
        code,
        message: refusal.message.clone(),
        action_hint: if refusal.retryable {
            Some("Review the message and retry when ready.".into())
        } else {
            None
        },
        retryable: refusal.retryable,
    }
}

#[cfg(windows)]
pub(crate) fn map_control_state(state: ControlState) -> &'static str {
    match state {
        ControlState::Disconnected => "disconnected",
        ControlState::WaitingForNetwork => "discovering",
        ControlState::Connecting => "handshaking",
        ControlState::Connected => "connected",
        ControlState::Reconnecting => "reconnecting",
        ControlState::Disconnecting => "disconnecting",
    }
}

#[cfg(windows)]
fn map_path_health(path: &ControlPath) -> &'static str {
    if path.interface.is_none() {
        return if path.backup { "backup" } else { "standby" };
    }
    match path.health.as_deref() {
        Some("ready") => "ready",
        Some("degraded") => "degraded",
        Some("suspect") => "suspect",
        Some("dead") => "dead",
        _ => {
            if path.backup {
                "backup"
            } else {
                "standby"
            }
        }
    }
}

#[cfg(windows)]
fn is_system_class(class: AdapterClass) -> bool {
    matches!(
        class,
        AdapterClass::Loopback | AdapterClass::Virtual | AdapterClass::Tunnel
    )
}

#[cfg(windows)]
#[derive(Debug, Clone)]
struct CounterBaseline {
    captured_at: Instant,
    sent_bytes: u64,
    received_bytes: u64,
    path_sent_bytes: BTreeMap<String, u64>,
}

#[cfg(windows)]
#[derive(Debug, Clone, Default)]
pub(crate) struct ComputedRates {
    pub(crate) upload_bps: Option<u64>,
    pub(crate) download_bps: Option<u64>,
    pub(crate) combined_bps: Option<u64>,
    pub(crate) sample_window_ms: u32,
    pub(crate) path_upload_bps: BTreeMap<String, Option<u64>>,
}

#[cfg(windows)]
fn rate_bps(delta_bytes: u64, dt: Duration) -> u64 {
    let nanos = dt.as_nanos();
    if nanos == 0 {
        return 0;
    }
    let bits_per_sec = u128::from(delta_bytes)
        .saturating_mul(8)
        .saturating_mul(1_000_000_000)
        / nanos;
    u64::try_from(bits_per_sec).unwrap_or(u64::MAX)
}

#[cfg(windows)]
fn server_evidence_source(mode: PipeMode, status: &ControlStatus) -> &'static str {
    if mode.is_simulation() || status.simulated {
        return "simulated";
    }
    match &status.tunnel {
        Some(tunnel) if is_public_ipv4(*tunnel.server.ip()) => "field",
        _ => "local",
    }
}

#[cfg(windows)]
fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback()
        && !ip.is_private()
        && !ip.is_link_local()
        && !ip.is_unspecified()
        && !ip.is_broadcast()
        && !ip.is_multicast()
}

#[cfg(windows)]
#[derive(Debug, Clone)]
struct RecordedPathSample {
    index: usize,
    interface: Option<u32>,
    name: String,
    sample: AnalyticsPathSample,
}

#[cfg(windows)]
#[derive(Debug, Clone)]
struct RecordedSample {
    captured_at: Instant,
    timestamp_utc: String,
    aggregate_download_bps: Option<u64>,
    aggregate_upload_bps: Option<u64>,
    paths: Vec<RecordedPathSample>,
}

/// Tracks service contact, counter baselines for rate calculations, uptime, and stale detection.
#[cfg(windows)]
pub(crate) struct ServiceTracker {
    mode: PipeMode,
    last_good_status: Option<ControlStatus>,
    last_good_at: Option<Instant>,
    last_good_utc: Option<String>,
    last_error: Option<ContractError>,
    last_lifecycle: Option<&'static str>,
    connected_since: Option<(Instant, String)>,
    reconnect_attempts: u32,
    counter_baseline: Option<CounterBaseline>,
    last_rates: Option<ComputedRates>,
    analytics_samples: VecDeque<RecordedSample>,
}

#[cfg(windows)]
impl ServiceTracker {
    pub(crate) fn new(mode: PipeMode) -> Self {
        Self {
            mode,
            last_good_status: None,
            last_good_at: None,
            last_good_utc: None,
            last_error: None,
            last_lifecycle: None,
            connected_since: None,
            reconnect_attempts: 0,
            counter_baseline: None,
            last_rates: None,
            analytics_samples: VecDeque::with_capacity(MAX_ANALYTICS_SAMPLES),
        }
    }

    fn push_analytics_sample(&mut self, sample: RecordedSample) {
        while self.analytics_samples.len() >= MAX_ANALYTICS_SAMPLES {
            self.analytics_samples.pop_front();
        }
        self.analytics_samples.push_back(sample);
    }

    fn record_tunnel_analytics(&mut self, status: &ControlStatus, now: Instant, utc: &str) {
        if let Some(tunnel) = &status.tunnel {
            let rates = self.last_rates.as_ref();
            let paths = tunnel
                .paths
                .iter()
                .enumerate()
                .map(|(idx, service_path)| {
                    let has_live_health =
                        service_path.interface.is_some() && service_path.health.is_some();
                    RecordedPathSample {
                        index: idx,
                        interface: service_path.interface,
                        name: service_path.name.clone(),
                        sample: AnalyticsPathSample {
                            throughput_bps: rates.and_then(|r| {
                                r.path_upload_bps.get(&service_path.name).copied().flatten()
                            }),
                            latency_ms: has_live_health
                                .then(|| service_path.rtt_us as f64 / 1_000.0),
                            loss_pct: has_live_health
                                .then(|| f64::from(service_path.loss_ppm) / 10_000.0),
                            state: map_path_health(service_path),
                        },
                    }
                })
                .collect();
            self.push_analytics_sample(RecordedSample {
                captured_at: now,
                timestamp_utc: utc.to_owned(),
                aggregate_download_bps: rates.and_then(|r| r.download_bps),
                aggregate_upload_bps: rates.and_then(|r| r.upload_bps),
                paths,
            });
        } else if matches!(status.state, ControlState::Disconnected)
            && self
                .analytics_samples
                .back()
                .is_some_and(|s| !s.paths.is_empty())
        {
            self.push_analytics_sample(RecordedSample {
                captured_at: now,
                timestamp_utc: utc.to_owned(),
                aggregate_download_bps: None,
                aggregate_upload_bps: None,
                paths: Vec::new(),
            });
        }
    }

    fn resolve_session_luids(&self, discovery: &DiscoverySnapshot) -> BTreeMap<String, String> {
        let mut remembered = BTreeMap::new();
        for recorded in &self.analytics_samples {
            if recorded.paths.is_empty() {
                remembered.clear();
                continue;
            }
            for rp in &recorded.paths {
                if let Some(if_idx) = rp.interface
                    && let Some(adapter) = discovery.adapters.iter().find(|a| a.if_index == if_idx)
                {
                    remembered.insert(rp.name.clone(), adapter.luid.clone());
                }
            }
        }
        remembered
    }

    fn build_analytics_series(
        &self,
        now: Instant,
        discovery: &DiscoverySnapshot,
        path_labels: &mut BTreeMap<String, PathLabel>,
        window_seconds: u32,
    ) -> AnalyticsSeries {
        let max_age = Duration::from_secs(u64::from(window_seconds));
        let mut remembered_luids = BTreeMap::new();
        let mut samples = Vec::new();
        for recorded in &self.analytics_samples {
            if recorded.paths.is_empty() {
                remembered_luids.clear();
            }
            let age = now.saturating_duration_since(recorded.captured_at);
            let mut per_path = BTreeMap::new();
            for rp in &recorded.paths {
                let resolved_luid = rp
                    .interface
                    .and_then(|if_idx| discovery.adapters.iter().find(|a| a.if_index == if_idx))
                    .map(|a| {
                        remembered_luids.insert(rp.name.clone(), a.luid.clone());
                        a.luid.clone()
                    });
                if age > max_age {
                    continue;
                }
                let key = resolved_luid
                    .or_else(|| remembered_luids.get(&rp.name).cloned())
                    .unwrap_or_else(|| format!("service-path-{}", rp.index));
                path_labels.entry(key.clone()).or_insert_with(|| PathLabel {
                    name: rp.name.clone(),
                    adapter_class: AdapterClass::Other,
                });
                per_path.insert(key, rp.sample.clone());
            }
            if age > max_age {
                continue;
            }
            let offset_s = -i64::try_from(age.as_secs()).unwrap_or(i64::MAX);
            samples.push(AnalyticsSample {
                timestamp_utc: recorded.timestamp_utc.clone(),
                offset_s,
                aggregate_download_bps: recorded.aggregate_download_bps,
                aggregate_upload_bps: recorded.aggregate_upload_bps,
                per_path,
            });
        }
        AnalyticsSeries {
            window_seconds,
            path_labels: path_labels.clone(),
            samples,
        }
    }

    pub(crate) fn should_emit_periodic_snapshot(&self) -> bool {
        let stale = self.last_error.is_some() && self.last_good_status.is_some();
        let active = self
            .last_good_status
            .as_ref()
            .is_some_and(|s| !matches!(s.state, ControlState::Disconnected));
        stale || active
    }

    pub(crate) fn reset_rates(&mut self) {
        self.counter_baseline = None;
        self.last_rates = None;
    }

    /// Update state after a successful `Request::Status` answer and return
    /// `(new_lifecycle, previous_lifecycle)` when lifecycle changed.
    pub(crate) fn record_status(
        &mut self,
        status: ControlStatus,
        now: Instant,
        utc: &str,
    ) -> (Option<&'static str>, Option<&'static str>) {
        let lifecycle = map_control_state(status.state);
        match status.state {
            ControlState::Connected => {
                if self.connected_since.is_none() {
                    self.connected_since = Some((now, utc.to_owned()));
                }
                self.reconnect_attempts = 0;
            }
            ControlState::Disconnected => {
                self.connected_since = None;
                self.reconnect_attempts = 0;
            }
            ControlState::WaitingForNetwork | ControlState::Connecting => {
                self.connected_since = None;
            }
            ControlState::Reconnecting => {
                if self.last_lifecycle != Some("reconnecting") {
                    self.reconnect_attempts = self.reconnect_attempts.saturating_add(1);
                }
            }
            ControlState::Disconnecting => {}
        }

        if status.state == ControlState::Disconnected || status.tunnel.is_none() {
            self.reset_rates();
        } else if let Some(tunnel) = &status.tunnel {
            self.update_rates(tunnel, now);
        }
        self.record_tunnel_analytics(&status, now, utc);

        self.last_good_status = Some(status);
        self.last_good_at = Some(now);
        self.last_good_utc = Some(utc.to_owned());
        self.last_error = None;

        let prev = self.last_lifecycle;
        let changed = if prev != Some(lifecycle) {
            self.last_lifecycle = Some(lifecycle);
            Some(lifecycle)
        } else {
            None
        };
        (changed, prev)
    }

    fn update_rates(&mut self, tunnel: &ControlTunnel, now: Instant) {
        let next_path_sent: BTreeMap<String, u64> = tunnel
            .paths
            .iter()
            .map(|p| (p.name.clone(), p.sent_bytes))
            .collect();

        let Some(prev) = &self.counter_baseline else {
            self.counter_baseline = Some(CounterBaseline {
                captured_at: now,
                sent_bytes: tunnel.sent_bytes,
                received_bytes: tunnel.received_bytes,
                path_sent_bytes: next_path_sent,
            });
            self.last_rates = Some(ComputedRates {
                sample_window_ms: 1000,
                ..ComputedRates::default()
            });
            return;
        };

        let dt = now.saturating_duration_since(prev.captured_at);
        if dt < MIN_RATE_SAMPLE_WINDOW {
            return;
        }

        let upload_bps = tunnel
            .sent_bytes
            .checked_sub(prev.sent_bytes)
            .map(|delta| rate_bps(delta, dt));
        let download_bps = tunnel
            .received_bytes
            .checked_sub(prev.received_bytes)
            .map(|delta| rate_bps(delta, dt));
        let combined_bps = upload_bps
            .zip(download_bps)
            .map(|(u, d)| u.saturating_add(d));

        let mut path_upload_bps = BTreeMap::new();
        for path in &tunnel.paths {
            let rate = if path.interface.is_some() {
                prev.path_sent_bytes
                    .get(&path.name)
                    .and_then(|&prior| path.sent_bytes.checked_sub(prior))
                    .map(|delta| rate_bps(delta, dt))
            } else {
                None
            };
            path_upload_bps.insert(path.name.clone(), rate);
        }

        self.last_rates = Some(ComputedRates {
            upload_bps,
            download_bps,
            combined_bps,
            sample_window_ms: u32::try_from(dt.as_millis()).unwrap_or(u32::MAX),
            path_upload_bps,
        });
        self.counter_baseline = Some(CounterBaseline {
            captured_at: now,
            sent_bytes: tunnel.sent_bytes,
            received_bytes: tunnel.received_bytes,
            path_sent_bytes: next_path_sent,
        });
    }

    pub(crate) fn record_error(
        &mut self,
        error: ContractError,
        now: Instant,
        utc: &str,
    ) -> (Option<&'static str>, Option<&'static str>) {
        // Keep last_good_status only when a session was active or in progress so stale data
        // can be displayed honestly; clear everything when disconnected.
        let keep_stale = self
            .last_good_status
            .as_ref()
            .is_some_and(|s| s.state != ControlState::Disconnected);

        if !keep_stale {
            self.last_good_status = None;
            self.last_good_at = None;
            self.last_good_utc = None;
            self.connected_since = None;
            self.reset_rates();
            if self
                .analytics_samples
                .back()
                .is_some_and(|s| !s.paths.is_empty())
            {
                self.push_analytics_sample(RecordedSample {
                    captured_at: now,
                    timestamp_utc: utc.to_owned(),
                    aggregate_download_bps: None,
                    aggregate_upload_bps: None,
                    paths: Vec::new(),
                });
            }
        } else {
            // Do not display stale throughput as live; reset delta baseline until service resumes.
            self.reset_rates();
            if self.last_error.is_none()
                && self
                    .analytics_samples
                    .back()
                    .is_some_and(|s| !s.paths.is_empty())
            {
                self.push_analytics_sample(RecordedSample {
                    captured_at: now,
                    timestamp_utc: utc.to_owned(),
                    aggregate_download_bps: None,
                    aggregate_upload_bps: None,
                    paths: Vec::new(),
                });
            }
        }

        self.last_error = Some(error);
        let next_lifecycle = self
            .last_good_status
            .as_ref()
            .map(|s| map_control_state(s.state))
            .unwrap_or("unavailable");
        let prev = self.last_lifecycle;
        let changed = if prev != Some(next_lifecycle) {
            self.last_lifecycle = Some(next_lifecycle);
            Some(next_lifecycle)
        } else {
            None
        };
        (changed, prev)
    }

    pub(crate) fn capabilities(&self) -> BackendCapabilities {
        let reachable = self.last_good_status.is_some() && self.last_error.is_none();
        match (self.mode, &self.last_good_status, &self.last_error) {
            (PipeMode::Simulation, Some(status), None) => BackendCapabilities {
                adapter_id: "multilinkd-simulation-pipe",
                backend_version: Some(env!("CARGO_PKG_VERSION")),
                protocol_version: 1,
                evidence_source: "simulated",
                max_paths_supported: Some(8),
                features: BackendFeatureFlags {
                    discovery: true,
                    doctor: true,
                    probes: true,
                    tunnel_control: reachable,
                    wintun_routing: false,
                    secret_storage: false,
                    live_analytics: reachable,
                    diagnostic_export: true,
                    local_preferences: true,
                },
                unavailable_reason: if status.simulated {
                    Some(
                        "Simulation mode (--simulation): uses an in-memory virtual adapter and changes nothing in Windows."
                            .into(),
                    )
                } else {
                    None
                },
            },
            (PipeMode::Simulation, _, err) => {
                BackendCapabilities {
                    adapter_id: "multilinkd-simulation-pipe",
                    backend_version: Some(env!("CARGO_PKG_VERSION")),
                    protocol_version: 1,
                    evidence_source: "simulated",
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
                        err.as_ref()
                            .map(|e| e.message.clone())
                            .unwrap_or_else(|| {
                                "Simulation pipe is not reachable. Start `multilinkd simulate <config>`."
                                    .into()
                            }),
                    ),
                }
            }
            (PipeMode::Service, Some(status), None) => {
                let simulated = status.simulated;
                BackendCapabilities {
                    adapter_id: "multilinkd-pipe",
                    backend_version: Some(env!("CARGO_PKG_VERSION")),
                    protocol_version: 1,
                    evidence_source: server_evidence_source(PipeMode::Service, status),
                    max_paths_supported: Some(8),
                    features: BackendFeatureFlags {
                        discovery: true,
                        doctor: true,
                        probes: true,
                        tunnel_control: true,
                        wintun_routing: !simulated,
                        secret_storage: false,
                        live_analytics: true,
                        diagnostic_export: true,
                        local_preferences: true,
                    },
                    unavailable_reason: if simulated {
                        Some("Service reported simulated mode.".into())
                    } else {
                        None
                    },
                }
            }
            (PipeMode::Service, Some(status), Some(err)) => {
                // Active session went stale (last_good_status retained).
                BackendCapabilities {
                    adapter_id: "multilinkd-pipe",
                    backend_version: Some(env!("CARGO_PKG_VERSION")),
                    protocol_version: 1,
                    evidence_source: server_evidence_source(PipeMode::Service, status),
                    max_paths_supported: Some(8),
                    features: BackendFeatureFlags {
                        discovery: true,
                        doctor: true,
                        probes: true,
                        tunnel_control: false,
                        wintun_routing: !status.simulated,
                        secret_storage: false,
                        live_analytics: false,
                        diagnostic_export: true,
                        local_preferences: true,
                    },
                    unavailable_reason: Some(err.message.clone()),
                }
            }
            (PipeMode::Service, None, err) => BackendCapabilities {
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
                    err.as_ref()
                        .map(|e| e.message.clone())
                        .unwrap_or_else(|| {
                            "Read-only Windows discovery is active via multilink-core; MultiLink service is not running."
                                .into()
                        }),
                ),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_snapshot(
        &self,
        now: Instant,
        discovery: DiscoverySnapshot,
        doctor: Option<DoctorReport>,
        probes: Option<ProbeReport>,
        events: Vec<DiagnosticEvent>,
        instance_id: String,
        sequence: u64,
        window_seconds: u32,
    ) -> DashboardSnapshot {
        let Some(status) = &self.last_good_status else {
            return self.build_unavailable_service_snapshot(
                now,
                discovery,
                doctor,
                probes,
                events,
                instance_id,
                sequence,
                window_seconds,
            );
        };

        let stale = self.last_error.is_some();
        let age_ms = if stale {
            self.last_good_at
                .map(|t| now.saturating_duration_since(t).as_millis() as u64)
        } else {
            Some(0)
        };
        let evidence_source = server_evidence_source(self.mode, status);
        let lifecycle = map_control_state(status.state);
        let note = match (&self.last_error, self.mode, status.simulated) {
            (Some(err), _, _) => Some(format!(
                "{} Showing last known state from {} as stale.",
                err.message,
                self.last_good_utc.as_deref().unwrap_or("earlier")
            )),
            (None, PipeMode::Simulation, _) | (None, _, true) => Some(
                "Simulation mode (multilinkd simulate): uses an in-memory adapter and changes nothing in Windows."
                    .into(),
            ),
            (None, PipeMode::Service, false) => Some(format!(
                "Connected to MultiLink service pipe (state={lifecycle})."
            )),
        };

        let uptime_seconds = if stale {
            None
        } else {
            self.connected_since
                .as_ref()
                .map(|(since, _)| now.saturating_duration_since(*since).as_secs())
        };
        let connected_since_utc = self.connected_since.as_ref().map(|(_, utc)| utc.clone());

        let last_error = self
            .last_error
            .clone()
            .or_else(|| status.last_error.as_ref().map(map_refusal))
            .or_else(|| {
                status
                    .tunnel
                    .as_ref()
                    .and_then(|t| t.last_problem.as_ref())
                    .map(|problem| ContractError {
                        code: "HANDSHAKE_FAILED",
                        message: problem.clone(),
                        action_hint: Some(
                            "Check server reachability, keys, and local paths.".into(),
                        ),
                        retryable: true,
                    })
            });

        let server = build_server_status(status, stale);
        let mut used_luids = HashSet::new();
        let mut path_labels = BTreeMap::new();
        let mut paths = Vec::new();
        let mut active_paths = 0usize;
        let mut standby_paths = 0usize;

        if let Some(tunnel) = &status.tunnel {
            let remembered_luids = self.resolve_session_luids(&discovery);
            for (idx, service_path) in tunnel.paths.iter().enumerate() {
                let adapter = service_path
                    .interface
                    .and_then(|if_idx| discovery.adapters.iter().find(|a| a.if_index == if_idx));
                if let Some(a) = adapter {
                    used_luids.insert(a.luid.clone());
                }

                let bonding_state = map_path_health(service_path);
                if matches!(bonding_state, "ready" | "degraded") {
                    active_paths += 1;
                } else if matches!(bonding_state, "backup" | "standby") {
                    standby_paths += 1;
                }

                let luid = adapter
                    .map(|a| a.luid.clone())
                    .or_else(|| remembered_luids.get(&service_path.name).cloned())
                    .unwrap_or_else(|| format!("service-path-{idx}"));
                let adapter_class = adapter
                    .map(|a| a.classification.class)
                    .unwrap_or(AdapterClass::Other);
                path_labels.insert(
                    luid.clone(),
                    PathLabel {
                        name: service_path.name.clone(),
                        adapter_class,
                    },
                );

                // `multilink_control::Path` sends placeholder 0s until interface & health exist.
                let has_live_health =
                    !stale && service_path.interface.is_some() && service_path.health.is_some();
                let srtt_ms = has_live_health.then(|| service_path.rtt_us as f64 / 1_000.0);
                let loss_pct = has_live_health.then(|| f64::from(service_path.loss_ppm) / 10_000.0);
                let upload_bps = if stale {
                    None
                } else {
                    self.last_rates
                        .as_ref()
                        .and_then(|r| r.path_upload_bps.get(&service_path.name).copied().flatten())
                };

                let network_identity = adapter.and_then(|a| {
                    a.ipv4_addresses
                        .first()
                        .or_else(|| a.ipv6_addresses.first())
                        .map(|ip| format!("{}/{}", ip.address, ip.prefix_length))
                });

                paths.push(BondedPathView {
                    path_id: u8::try_from(idx).ok(),
                    adapter_if_index: service_path
                        .interface
                        .or_else(|| adapter.map(|a| a.if_index))
                        .unwrap_or(0),
                    adapter_luid: luid,
                    name: service_path.name.clone(),
                    description: adapter.map(|a| a.description.clone()).unwrap_or_else(|| {
                        match service_path.interface {
                            Some(if_idx) => format!("Configured service path (ifIndex {if_idx})"),
                            None => "Configured service path (interface not present)".into(),
                        }
                    }),
                    adapter_class,
                    network_identity,
                    interface_status: adapter.map(|a| a.status.clone()).unwrap_or(
                        if service_path.interface.is_some() {
                            InterfaceStatus::Up
                        } else {
                            InterfaceStatus::Down
                        },
                    ),
                    bonding_state,
                    enabled: true,
                    backup: service_path.backup,
                    priority: idx + 1,
                    weight_share_pct: None,
                    // Service exposes no per-path received bytes; download stays null.
                    download_bps: None,
                    upload_bps,
                    link_speed_bps: adapter.and_then(|a| a.link_speed_bps),
                    srtt_ms,
                    min_rtt_ms: None,
                    queue_delay_ms: None,
                    loss_pct,
                    rx_bytes: None,
                    tx_bytes: Some(service_path.sent_bytes),
                    inflight_bytes: None,
                    inflight_cap_bytes: None,
                    data_limit_bytes: None,
                    observed_endpoint: None,
                    warnings: adapter.map(|a| a.notes.clone()).unwrap_or_default(),
                    evidence: adapter
                        .map(|a| a.classification.evidence.clone())
                        .unwrap_or_default(),
                });
            }
        }

        // Append remaining discovered host adapters not actively bound by `tunnel.paths`.
        for adapter in &discovery.adapters {
            if used_luids.contains(&adapter.luid) {
                continue;
            }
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
                enabled: false,
                backup: false,
                priority: paths.len() + 1,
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

        let aggregate = match (&status.tunnel, stale) {
            (Some(tunnel), true) => AggregateMetrics {
                download_bps: None,
                upload_bps: None,
                combined_bps: None,
                sample_window_ms: 1000,
                active_paths,
                standby_paths,
                total_adapters: discovery.adapters.len(),
                total_rx_bytes: Some(tunnel.received_bytes),
                total_tx_bytes: Some(tunnel.sent_bytes),
                protocol_overhead_ppm: None,
                wire_overhead_ppm: None,
                overhead_note: None,
                reorder: None,
                transport: None,
            },
            (Some(tunnel), false) => {
                let rates = self.last_rates.clone().unwrap_or(ComputedRates {
                    sample_window_ms: 1000,
                    ..ComputedRates::default()
                });
                AggregateMetrics {
                    download_bps: rates.download_bps,
                    upload_bps: rates.upload_bps,
                    combined_bps: rates.combined_bps,
                    sample_window_ms: rates.sample_window_ms.max(1),
                    active_paths,
                    standby_paths,
                    total_adapters: discovery.adapters.len(),
                    total_rx_bytes: Some(tunnel.received_bytes),
                    total_tx_bytes: Some(tunnel.sent_bytes),
                    protocol_overhead_ppm: None,
                    wire_overhead_ppm: None,
                    overhead_note: None,
                    reorder: None,
                    transport: None,
                }
            }
            (None, _) => AggregateMetrics {
                download_bps: None,
                upload_bps: None,
                combined_bps: None,
                sample_window_ms: 1000,
                active_paths: 0,
                standby_paths,
                total_adapters: discovery.adapters.len(),
                total_rx_bytes: None,
                total_tx_bytes: None,
                protocol_overhead_ppm: None,
                wire_overhead_ppm: None,
                overhead_note: None,
                reorder: None,
                transport: None,
            },
        };

        let captured_at_utc = self
            .last_good_utc
            .clone()
            .unwrap_or_else(|| discovery.timestamp_utc.clone());

        let analytics =
            self.build_analytics_series(now, &discovery, &mut path_labels, window_seconds);
        DashboardSnapshot {
            evidence_source,
            freshness: FreshnessMeta {
                captured_at_utc,
                age_ms,
                stale,
                note,
                instance_id: Some(instance_id),
                sequence: Some(sequence),
            },
            connection: ConnectionState {
                lifecycle,
                bonding_mode: "manual",
                policy: "balanced",
                session_id: None,
                connected_since_utc,
                uptime_seconds,
                reconnect_attempts: self.reconnect_attempts,
                last_error,
            },
            server,
            aggregate,
            paths,
            discovery: Some(discovery),
            doctor,
            probes,
            analytics,
            events,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_unavailable_service_snapshot(
        &self,
        now: Instant,
        discovery: DiscoverySnapshot,
        doctor: Option<DoctorReport>,
        probes: Option<ProbeReport>,
        events: Vec<DiagnosticEvent>,
        instance_id: String,
        sequence: u64,
        window_seconds: u32,
    ) -> DashboardSnapshot {
        let mut snap = crate::readonly::assemble_readonly_snapshot(
            discovery,
            doctor,
            probes,
            events,
            instance_id,
            sequence,
            window_seconds,
        );
        if let Some(disc) = &snap.discovery {
            let mut labels = snap.analytics.path_labels.clone();
            snap.analytics = self.build_analytics_series(now, disc, &mut labels, window_seconds);
        }
        if self.mode.is_simulation() {
            snap.evidence_source = "simulated";
            snap.freshness.note = Some(
                "Simulation mode (--simulation): waiting for `multilinkd simulate` pipe.".into(),
            );
        }
        if let Some(err) = &self.last_error {
            snap.connection.last_error = Some(err.clone());
        }
        snap
    }
}

#[cfg(windows)]
fn build_server_status(status: &ControlStatus, stale: bool) -> ServerStatus {
    let server_state = if stale {
        "unknown"
    } else {
        match status.state {
            ControlState::Connected => "online",
            ControlState::Connecting => "handshaking",
            ControlState::Reconnecting => "restarting",
            ControlState::WaitingForNetwork
            | ControlState::Disconnected
            | ControlState::Disconnecting => "standby",
        }
    };
    match &status.tunnel {
        Some(tunnel) => ServerStatus {
            endpoint: Some(tunnel.server.to_string()),
            label: Some(if status.simulated {
                "Simulation server".into()
            } else {
                "Configured server".into()
            }),
            status: server_state,
            rtt_ms: None,
            handshake_protocol: HANDSHAKE_PROTOCOL,
            server_key_fingerprint: None,
            psk_configured: true,
            replay_window_bits: 4096,
            effective_inner_mtu: Some(tunnel.mtu),
            configured_inner_mtu: tunnel.mtu,
        },
        None => ServerStatus {
            endpoint: None,
            label: status
                .simulated
                .then(|| "Simulation mode (disconnected)".to_owned()),
            status: if status.last_error.is_some() {
                "error"
            } else {
                "standby"
            },
            rtt_ms: None,
            handshake_protocol: HANDSHAKE_PROTOCOL,
            server_key_fingerprint: None,
            psk_configured: false,
            replay_window_bits: 4096,
            effective_inner_mtu: None,
            configured_inner_mtu: 1400,
        },
    }
}

#[cfg(windows)]
fn classify_planned_action(description: &str) -> &'static str {
    let lower = description.to_ascii_lowercase();
    if lower.contains("virtual network adapter") || lower.contains("wintun") {
        "wintun"
    } else if lower.contains("dns") {
        "dns"
    } else if lower.contains("ipv6") {
        "ipv6"
    } else if lower.contains("route")
        || lower.contains("traffic")
        || lower.contains("reach the server")
        || lower.contains("limit packets")
    {
        "route"
    } else {
        "session"
    }
}

#[cfg(windows)]
pub(crate) fn plan_to_dto(
    plan: ControlPlan,
    discovery: Option<&DiscoverySnapshot>,
) -> ConnectDryRunPlan {
    let selected_paths = plan
        .networks
        .iter()
        .enumerate()
        .map(|(idx, network_name)| {
            let matched = discovery.and_then(|snap| {
                snap.adapters
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case(network_name))
            });
            SelectedPath {
                name: network_name.clone(),
                if_index: matched.map(|a| a.if_index).unwrap_or(0),
                adapter_class: matched
                    .map(|a| a.classification.class)
                    .unwrap_or(AdapterClass::Other),
                priority: idx + 1,
                backup: false,
            }
        })
        .collect();

    let planned_actions = plan
        .changes
        .into_iter()
        .map(|description| PlannedAction {
            category: classify_planned_action(&description),
            description,
            reversible: true,
        })
        .collect();

    let mut warnings = Vec::new();
    if plan.simulated {
        warnings.push(
            "SIMULATION: this plan runs with an in-memory adapter and changes nothing in Windows."
                .into(),
        );
    }
    warnings.extend(plan.warnings);

    let rollback_summary = if plan.simulated {
        "Simulation mode uses an in-memory virtual adapter; disconnecting stops the client without modifying Windows."
            .into()
    } else {
        "Disconnect or stopping the MultiLink service removes MultiLink-owned Wintun routes, DNS, and IPv6/DNS filters using the protected journal."
            .into()
    };

    ConnectDryRunPlan {
        plan_id: plan.plan_id,
        requires_elevation: !plan.simulated,
        simulated_only: plan.simulated,
        selected_paths,
        planned_actions,
        warnings,
        rollback_summary,
    }
}

#[cfg(windows)]
pub(crate) fn unexpected_response_error() -> ContractError {
    ContractError {
        code: "INTERNAL_ERROR",
        message: "The MultiLink service returned an unexpected response type.".into(),
        action_hint: None,
        retryable: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_mode_parses_explicit_simulation_flag_without_silent_fallback() {
        assert_eq!(
            PipeMode::from_args(["multilink-desktop"]),
            PipeMode::Service
        );
        assert_eq!(
            PipeMode::from_args(["multilink-desktop", "--simulation"]),
            PipeMode::Simulation
        );
        assert!(!PipeMode::Service.is_simulation());
        assert!(PipeMode::Simulation.is_simulation());
    }

    #[cfg(windows)]
    mod windows_tests {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        use multilink_core::{
            AdapterCounters, AdapterInfo, Classification, Evidence, IpAddressInfo,
        };

        use super::*;

        fn fake_discovery() -> DiscoverySnapshot {
            DiscoverySnapshot {
                timestamp_utc: "2026-12-31T12:00:00.000Z".into(),
                hostname: Some("HOST-REDACTED".into()),
                os: "windows".into(),
                adapters: vec![AdapterInfo {
                    name: "Phone 1".into(),
                    description: "USB Tether".into(),
                    if_index: 12,
                    ipv6_if_index: None,
                    luid: "0x000000000000000C".into(),
                    mac: None,
                    status: InterfaceStatus::Up,
                    adapter_type: "ethernet_csmacd".into(),
                    classification: Classification {
                        class: AdapterClass::UsbTether,
                        confidence: "high".into(),
                        evidence: vec![Evidence {
                            kind: "pnp_bus".into(),
                            detail: "USB".into(),
                        }],
                    },
                    ipv4_addresses: vec![IpAddressInfo {
                        address: "192.0.2.10".into(),
                        prefix_length: 24,
                    }],
                    ipv6_addresses: Vec::new(),
                    gateways: vec!["192.0.2.1".into()],
                    dns_servers: Vec::new(),
                    ipv4_metric: Some(25),
                    ipv6_metric: None,
                    mtu: Some(1500),
                    link_speed_bps: Some(425_000_000),
                    receive_link_speed_bps: None,
                    transmit_link_speed_bps: None,
                    counters: AdapterCounters {
                        rx_bytes: Some(10_000_000),
                        tx_bytes: Some(5_000_000),
                        rx_unicast_packets: None,
                        tx_unicast_packets: None,
                    },
                    notes: Vec::new(),
                }],
                routes: Vec::new(),
                default_routes: Vec::new(),
                warnings: Vec::new(),
            }
        }

        #[test]
        fn maps_pipe_errors_for_missing_denied_owner_timeout_and_eof() {
            let missing =
                map_pipe_io_error(PipeMode::Service, &io::Error::from(ErrorKind::NotFound));
            assert_eq!(missing.code, "SERVICE_UNAVAILABLE");
            assert!(missing.message.contains("not running"));

            let missing_sim =
                map_pipe_io_error(PipeMode::Simulation, &io::Error::from(ErrorKind::NotFound));
            assert_eq!(missing_sim.code, "SERVICE_UNAVAILABLE");
            assert!(missing_sim.message.contains("simulation service"));

            let os_denied = map_pipe_io_error(
                PipeMode::Service,
                &io::Error::from_raw_os_error(5), // ERROR_ACCESS_DENIED
            );
            assert_eq!(os_denied.code, "PRIVILEGE_REQUIRED");
            assert!(!os_denied.retryable);

            let owner_err = map_pipe_io_error(
                PipeMode::Service,
                &io::Error::new(
                    ErrorKind::PermissionDenied,
                    "another program poses as the MultiLink service",
                ),
            );
            assert_eq!(owner_err.code, "SERVICE_UNAVAILABLE");
            assert!(owner_err.message.contains("poses as"));
            assert!(!owner_err.retryable);

            let timeout =
                map_pipe_io_error(PipeMode::Service, &io::Error::from(ErrorKind::TimedOut));
            assert_eq!(timeout.code, "SERVICE_UNAVAILABLE");
            assert!(timeout.message.contains("Timed out"));

            let busy = map_pipe_io_error(
                PipeMode::Service,
                &io::Error::from_raw_os_error(ERROR_PIPE_BUSY_RAW),
            );
            assert_eq!(busy.code, "SERVICE_UNAVAILABLE");
            assert!(busy.message.contains("Timed out"));

            let eof = map_pipe_io_error(
                PipeMode::Service,
                &io::Error::from(ErrorKind::UnexpectedEof),
            );
            assert_eq!(eof.code, "SERVICE_UNAVAILABLE");
            assert!(eof.message.contains("closed the pipe connection"));

            let broken =
                map_pipe_io_error(PipeMode::Service, &io::Error::from(ErrorKind::BrokenPipe));
            assert_eq!(broken.code, "SERVICE_UNAVAILABLE");
        }

        #[test]
        fn maps_every_service_state_and_converts_units_only_when_accepted() {
            for (state, expected) in [
                (ControlState::Disconnected, "disconnected"),
                (ControlState::WaitingForNetwork, "discovering"),
                (ControlState::Connecting, "handshaking"),
                (ControlState::Connected, "connected"),
                (ControlState::Reconnecting, "reconnecting"),
                (ControlState::Disconnecting, "disconnecting"),
            ] {
                assert_eq!(map_control_state(state), expected);
            }

            let mut tracker = ServiceTracker::new(PipeMode::Simulation);
            let t0 = Instant::now();
            // Startup has zero fabricated analytics history before real samples arrive.
            let initial_snap = tracker.build_snapshot(
                t0,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-0".into(),
                0,
                60,
            );
            assert!(initial_snap.analytics.samples.is_empty());

            tracker.record_status(
                ControlStatus {
                    state: ControlState::Connected,
                    simulated: true,
                    tunnel: Some(ControlTunnel {
                        server: "127.0.0.1:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 1_000,
                        received_bytes: 2_000,
                        paths: vec![
                            ControlPath {
                                name: "Phone 1".into(),
                                backup: false,
                                interface: Some(12),
                                health: Some("ready".into()),
                                rtt_us: 42_500,
                                loss_ppm: 12_500,
                                sent_bytes: 600,
                            },
                            ControlPath {
                                name: "Backup Wi-Fi".into(),
                                backup: true,
                                interface: Some(15),
                                health: None,
                                rtt_us: 0,
                                loss_ppm: 0,
                                sent_bytes: 0,
                            },
                        ],
                        last_problem: None,
                    }),
                    last_error: None,
                },
                t0,
                "2026-12-31T12:00:00.000Z",
            );

            // First sample: bytes exist, speeds stay None until second sample, download stays None per path.
            let snap1 = tracker.build_snapshot(
                t0,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-1".into(),
                1,
                60,
            );
            assert_eq!(snap1.evidence_source, "simulated");
            assert_eq!(snap1.connection.lifecycle, "connected");
            assert_eq!(snap1.aggregate.upload_bps, None);
            assert_eq!(snap1.aggregate.download_bps, None);
            assert_eq!(snap1.aggregate.total_tx_bytes, Some(1_000));
            assert_eq!(snap1.aggregate.total_rx_bytes, Some(2_000));

            let phone = snap1.paths.iter().find(|p| p.name == "Phone 1").unwrap();
            assert_eq!(phone.srtt_ms, Some(42.5));
            assert_eq!(phone.loss_pct, Some(1.25));
            assert_eq!(phone.upload_bps, None);
            assert_eq!(phone.download_bps, None);
            assert_eq!(phone.rx_bytes, None);
            assert_eq!(phone.tx_bytes, Some(600));

            let unaccepted = snap1
                .paths
                .iter()
                .find(|p| p.name == "Backup Wi-Fi")
                .unwrap();
            assert_eq!(unaccepted.srtt_ms, None);
            assert_eq!(unaccepted.loss_pct, None);

            // Second sample +1s: compute real bps deltas; per-path download still None.
            let t1 = t0 + Duration::from_secs(1);
            tracker.record_status(
                ControlStatus {
                    state: ControlState::Connected,
                    simulated: true,
                    tunnel: Some(ControlTunnel {
                        server: "127.0.0.1:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 2_000,
                        received_bytes: 5_000,
                        paths: vec![ControlPath {
                            name: "Phone 1".into(),
                            backup: false,
                            interface: Some(12),
                            health: Some("ready".into()),
                            rtt_us: 30_000,
                            loss_ppm: 0,
                            sent_bytes: 1_200,
                        }],
                        last_problem: None,
                    }),
                    last_error: None,
                },
                t1,
                "2026-12-31T12:00:01.000Z",
            );
            let snap2 = tracker.build_snapshot(
                t1,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-1".into(),
                2,
                60,
            );
            assert_eq!(snap2.aggregate.upload_bps, Some(8_000));
            assert_eq!(snap2.aggregate.download_bps, Some(24_000));
            assert_eq!(snap2.aggregate.combined_bps, Some(32_000));
            assert_eq!(snap2.paths[0].upload_bps, Some(4_800));
            assert_eq!(snap2.paths[0].download_bps, None);
            assert!(tracker.capabilities().features.live_analytics);
            assert_eq!(snap2.analytics.samples.len(), 2);
            assert_eq!(snap2.analytics.samples[0].aggregate_upload_bps, None);
            assert_eq!(snap2.analytics.samples[1].aggregate_upload_bps, Some(8_000));
            assert_eq!(
                snap2.analytics.samples[1].aggregate_download_bps,
                Some(24_000)
            );
            let path_sample = snap2.analytics.samples[1]
                .per_path
                .get("0x000000000000000C")
                .expect("sample mapped to adapter_luid");
            assert_eq!(path_sample.throughput_bps, Some(4_800));
            assert_eq!(path_sample.latency_ms, Some(30.0));
            assert_eq!(path_sample.state, "ready");

            // Counter reset (< prev bytes) must emit None instead of overflow/spike.
            let t2 = t1 + Duration::from_secs(1);
            tracker.record_status(
                ControlStatus {
                    state: ControlState::Connected,
                    simulated: true,
                    tunnel: Some(ControlTunnel {
                        server: "127.0.0.1:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 50,
                        received_bytes: 100,
                        paths: vec![ControlPath {
                            name: "Phone 1".into(),
                            backup: false,
                            interface: Some(12),
                            health: Some("ready".into()),
                            rtt_us: 25_000,
                            loss_ppm: 0,
                            sent_bytes: 50,
                        }],
                        last_problem: None,
                    }),
                    last_error: None,
                },
                t2,
                "2026-12-31T12:00:02.000Z",
            );
            let snap3 = tracker.build_snapshot(
                t2,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-1".into(),
                3,
                60,
            );
            assert_eq!(snap3.aggregate.upload_bps, None);
            assert_eq!(snap3.aggregate.download_bps, None);
            assert_eq!(snap3.paths[0].upload_bps, None);
            assert_eq!(snap3.analytics.samples[2].aggregate_upload_bps, None);
            assert_eq!(snap3.analytics.samples[2].aggregate_download_bps, None);

            // Service outage while active marks last data stale and hides live rates.
            let t3 = t2 + Duration::from_millis(2500);
            tracker.record_error(
                map_pipe_io_error(
                    PipeMode::Simulation,
                    &io::Error::from(ErrorKind::BrokenPipe),
                ),
                t3,
                "2026-12-31T12:00:04.500Z",
            );
            let stale_snap = tracker.build_snapshot(
                t3,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-1".into(),
                4,
                60,
            );
            assert!(stale_snap.freshness.stale);
            assert_eq!(stale_snap.freshness.age_ms, Some(2500));
            assert_eq!(stale_snap.aggregate.upload_bps, None);
            assert_eq!(stale_snap.paths[0].srtt_ms, None);
            assert!(!tracker.capabilities().features.tunnel_control);
            assert!(!tracker.capabilities().features.live_analytics);
            // 3 status samples + 1 gap sample; narrow 2s window retains only t2 & t3.
            assert_eq!(stale_snap.analytics.samples.len(), 4);
            let gap = stale_snap.analytics.samples.last().unwrap();
            assert_eq!(gap.aggregate_upload_bps, None);
            assert!(gap.per_path.is_empty());
            let narrow = tracker.build_snapshot(
                t3,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-1".into(),
                5,
                2,
            );
            assert_eq!(narrow.analytics.samples.len(), 1);

            // Simulated disconnect inserts a null-rate gap boundary, and restart begins empty.
            let t4 = t3 + Duration::from_secs(1);
            tracker.record_status(
                ControlStatus {
                    state: ControlState::Disconnected,
                    simulated: true,
                    tunnel: Some(ControlTunnel {
                        server: "127.0.0.1:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 50,
                        received_bytes: 100,
                        paths: Vec::new(),
                        last_problem: None,
                    }),
                    last_error: None,
                },
                t4,
                "2026-12-31T12:00:05.500Z",
            );
            let t5 = t4 + Duration::from_secs(1);
            tracker.record_status(
                ControlStatus {
                    state: ControlState::Disconnected,
                    simulated: true,
                    tunnel: None,
                    last_error: None,
                },
                t5,
                "2026-12-31T12:00:06.500Z",
            );
            let after_disc = tracker.build_snapshot(
                t5,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-1".into(),
                6,
                60,
            );
            assert_eq!(after_disc.connection.lifecycle, "disconnected");
            assert_eq!(after_disc.evidence_source, "simulated");
            let restarted = ServiceTracker::new(PipeMode::Simulation);
            assert!(
                restarted
                    .build_snapshot(
                        t5,
                        fake_discovery(),
                        None,
                        None,
                        Vec::new(),
                        "inst-2".into(),
                        1,
                        60
                    )
                    .analytics
                    .samples
                    .is_empty()
            );

            // Reconnect attempts increment on entering Reconnecting and reset on Connected/Disconnected,
            // and temporary unplug (interface: None) retains adapter LUID continuity in analytics.
            let mut active = ServiceTracker::new(PipeMode::Service);
            let s0 = Instant::now();
            active.record_status(
                ControlStatus {
                    state: ControlState::Connected,
                    simulated: false,
                    tunnel: Some(ControlTunnel {
                        server: "203.0.113.20:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 5_000,
                        received_bytes: 10_000,
                        paths: vec![ControlPath {
                            name: "Phone 1".into(),
                            backup: false,
                            interface: Some(12),
                            health: Some("ready".into()),
                            rtt_us: 15_000,
                            loss_ppm: 0,
                            sent_bytes: 5_000,
                        }],
                        last_problem: None,
                    }),
                    last_error: None,
                },
                s0,
                "2027-01-01T10:00:00.000Z",
            );
            let s1 = s0 + Duration::from_secs(1);
            active.record_status(
                ControlStatus {
                    state: ControlState::Reconnecting,
                    simulated: false,
                    tunnel: Some(ControlTunnel {
                        server: "203.0.113.20:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 200, // Counter reset during reconnect!
                        received_bytes: 100,
                        paths: vec![ControlPath {
                            name: "Phone 1".into(),
                            backup: false,
                            interface: None, // Unplugged temporarily
                            health: None,
                            rtt_us: 0,
                            loss_ppm: 0,
                            sent_bytes: 200,
                        }],
                        last_problem: None,
                    }),
                    last_error: None,
                },
                s1,
                "2027-01-01T10:00:01.000Z",
            );
            let rec_snap = active.build_snapshot(
                s1,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-rec".into(),
                2,
                60,
            );
            assert_eq!(rec_snap.evidence_source, "field");
            assert_eq!(rec_snap.connection.lifecycle, "reconnecting");
            assert_eq!(rec_snap.connection.reconnect_attempts, 1);
            assert_eq!(rec_snap.aggregate.upload_bps, None);
            assert_eq!(rec_snap.aggregate.download_bps, None);
            assert_eq!(rec_snap.paths[0].adapter_luid, "0x000000000000000C");
            assert!(
                rec_snap
                    .analytics
                    .samples
                    .iter()
                    .all(|sample| sample.per_path.contains_key("0x000000000000000C")),
                "temporary interface drop should preserve adapter LUID key in analytics"
            );

            // Second sample after counter reset measures delta from 200/100 rather than spiking.
            let s2 = s1 + Duration::from_secs(1);
            active.record_status(
                ControlStatus {
                    state: ControlState::Connected,
                    simulated: false,
                    tunnel: Some(ControlTunnel {
                        server: "203.0.113.20:51820".parse().unwrap(),
                        address: "10.77.0.2".parse().unwrap(),
                        dns: "9.9.9.9".parse().unwrap(),
                        mtu: 1400,
                        sent_bytes: 1_200,
                        received_bytes: 2_100,
                        paths: vec![ControlPath {
                            name: "Phone 1".into(),
                            backup: false,
                            interface: Some(12),
                            health: Some("ready".into()),
                            rtt_us: 14_000,
                            loss_ppm: 0,
                            sent_bytes: 1_200,
                        }],
                        last_problem: None,
                    }),
                    last_error: None,
                },
                s2,
                "2027-01-01T10:00:02.000Z",
            );
            let recovered_snap = active.build_snapshot(
                s2,
                fake_discovery(),
                None,
                None,
                Vec::new(),
                "inst-rec".into(),
                3,
                60,
            );
            assert_eq!(recovered_snap.connection.lifecycle, "connected");
            assert_eq!(recovered_snap.connection.reconnect_attempts, 0);
            assert_eq!(recovered_snap.aggregate.upload_bps, Some(8_000));
            assert_eq!(recovered_snap.aggregate.download_bps, Some(16_000));
        }

        #[test]
        fn real_named_pipe_roundtrip_and_owner_check_enforced() {
            use multilink_control::Caller;
            use multilink_control::pipe::{self, Access, Handler, Owner, Server};

            struct StubHandler {
                calls: AtomicUsize,
            }

            impl Handler for StubHandler {
                fn handle(
                    &self,
                    _caller: Caller,
                    request: Result<ControlRequest, ControlRefusal>,
                ) -> ControlResponse {
                    self.calls.fetch_add(1, Ordering::Relaxed);
                    match request {
                        Ok(ControlRequest::Status {}) => ControlResponse::Status(ControlStatus {
                            state: ControlState::Disconnected,
                            simulated: true,
                            tunnel: None,
                            last_error: None,
                        }),
                        Ok(ControlRequest::Plan {}) => ControlResponse::Plan(ControlPlan {
                            plan_id: "pipe-plan-1".into(),
                            simulated: true,
                            networks: vec!["Phone 1".into()],
                            changes: vec!["add a virtual network adapter named MultiLink".into()],
                            warnings: vec!["no IPv6".into()],
                        }),
                        Ok(ControlRequest::Connect { plan_id, confirmed }) => {
                            if !confirmed || plan_id != "pipe-plan-1" {
                                ControlResponse::Refused(ControlRefusal::new(
                                    ControlErrorCode::ValidationError,
                                    "bad plan",
                                ))
                            } else {
                                ControlResponse::Status(ControlStatus {
                                    state: ControlState::Connecting,
                                    simulated: true,
                                    tunnel: None,
                                    last_error: None,
                                })
                            }
                        }
                        Ok(ControlRequest::Disconnect {}) => {
                            ControlResponse::Status(ControlStatus {
                                state: ControlState::Disconnecting,
                                simulated: true,
                                tunnel: None,
                                last_error: None,
                            })
                        }
                        Err(refusal) => ControlResponse::Refused(refusal),
                    }
                }
            }

            let me = pipe::current_user().unwrap();
            let pipe_name = format!(r"\\.\pipe\MultiLink.DesktopTest.{}", std::process::id());
            let _server = Server::start(
                &pipe_name,
                &Access::OnlyMe(me.clone()),
                Arc::new(StubHandler {
                    calls: AtomicUsize::new(0),
                }),
            )
            .unwrap();

            // Valid owner succeeds for Plan -> Connect -> Disconnect.
            let plan = pipe::request(&pipe_name, &Owner::Me(me.clone()), &ControlRequest::Plan {})
                .unwrap();
            let dto = match plan {
                ControlResponse::Plan(p) => plan_to_dto(p, Some(&fake_discovery())),
                other => panic!("unexpected response: {other:?}"),
            };
            assert!(dto.simulated_only);
            assert!(!dto.requires_elevation);
            assert_eq!(dto.selected_paths[0].if_index, 12);

            let connecting = pipe::request(
                &pipe_name,
                &Owner::Me(me.clone()),
                &ControlRequest::Connect {
                    plan_id: dto.plan_id,
                    confirmed: true,
                },
            )
            .unwrap();
            assert!(matches!(
                connecting,
                ControlResponse::Status(ControlStatus {
                    state: ControlState::Connecting,
                    ..
                })
            ));

            // Disconnect works even while connecting.
            let disconnecting =
                pipe::request(&pipe_name, &Owner::Me(me), &ControlRequest::Disconnect {}).unwrap();
            assert!(matches!(
                disconnecting,
                ControlResponse::Status(ControlStatus {
                    state: ControlState::Disconnecting,
                    ..
                })
            ));

            // Security check: expecting Service (SYSTEM) against user-owned pipe fails owner check!
            let wrong_owner =
                pipe::request(&pipe_name, &Owner::Service, &ControlRequest::Status {}).unwrap_err();
            let mapped = map_pipe_io_error(PipeMode::Service, &wrong_owner);
            assert_eq!(mapped.code, "SERVICE_UNAVAILABLE");
            assert!(mapped.message.contains("poses as"));
        }
    }
}
