import type {
  AdapterClass,
  AppSettings,
  AppSettingsPatch,
  BackendCapabilities,
  ConnectDryRunPlan,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  DiagnosticEvent,
  DiscoverySnapshot,
  DoctorReport,
  LifecycleEvent,
  PathPreferencePatch,
  ProbeReport,
  ProbeRequest,
} from "@/contracts/backend";
import { buildDemoSnapshot, demoProbeReport, DEFAULT_DEMO_SETTINGS, DEMO_SCENARIOS } from "./demo-data";
import { applySettingsPatch } from "@/lib/settings";
import type { BackendAdapter, DemoScenarioId, DemoScenarioMeta } from "./types";

function cloneSettings(settings: AppSettings): AppSettings {
  return JSON.parse(JSON.stringify(settings)) as AppSettings;
}

export class DemoBackendAdapter implements BackendAdapter {
  readonly id = "demo-scenarios";
  private scenario: DemoScenarioId = "multi-wan-4path";
  private connected = true;
  private lifecycleOverride: DashboardSnapshot["connection"]["lifecycle"] | undefined;
  private connectedSinceMs = Date.now() - 1_842_000;
  private tick = 0;
  private readonly instanceId = `demo-${Date.now()}`;
  private sequence = 0;
  private openPlanId: string | null = null;
  private windowSeconds = 60;
  private settings: AppSettings = cloneSettings(DEFAULT_DEMO_SETTINGS);
  private lastProbes: ProbeReport | null = null;
  private refreshListeners = new Set<() => void>();
  private lifecycleListeners = new Set<(event: LifecycleEvent) => void>();
  private logListeners = new Set<(event: DiagnosticEvent) => void>();
  private events: DiagnosticEvent[] = [
    {
      id: "evt-1",
      timestamp_utc: new Date(Date.now() - 125_000).toISOString(),
      severity: "info",
      component: "handshake",
      message: "Demo Noise_IKpsk2 session 0x1000-DEMO established over initial path WiFi (ifIndex 10).",
      redacted: true,
    },
    {
      id: "evt-2",
      timestamp_utc: new Date(Date.now() - 123_000).toISOString(),
      severity: "info",
      component: "scheduler",
      message: "Registered USB Tether A and USB Tether B via PATH_HELLO / PATH_ACK; Ethernet staged as backup.",
      redacted: true,
    },
    {
      id: "evt-3",
      timestamp_utc: new Date(Date.now() - 18_000).toISOString(),
      severity: "warn",
      component: "discovery",
      message: "Demo notice: all throughput, latency, and loss metrics on screen are synthetic DEMO DATA.",
      redacted: true,
    },
  ];

  async getCapabilities(): Promise<BackendCapabilities> {
    return {
      adapter_id: this.id,
      backend_version: "demo-0.1.0",
      protocol_version: 1,
      evidence_source: "demo",
      max_paths_supported: 8,
      features: {
        discovery: true,
        doctor: true,
        probes: true,
        tunnel_control: true,
        wintun_routing: false,
        secret_storage: false,
        live_analytics: true,
        diagnostic_export: true,
      },
      unavailable_reason:
        "Running in Demo Data mode. Real Wintun routing and DPAPI secret writes require the Rust service.",
    };
  }

  getDemoScenarios(): DemoScenarioMeta[] {
    return DEMO_SCENARIOS;
  }

  getDemoScenario(): DemoScenarioId {
    return this.scenario;
  }

  async setDemoScenario(scenario: DemoScenarioId): Promise<DashboardSnapshot> {
    this.scenario = scenario;
    this.openPlanId = null;
    this.lifecycleOverride = scenario === "connecting-handshake" ? "handshaking" : undefined;
    this.lastProbes = null;
    this.connected = scenario !== "empty-adapters" && scenario !== "connecting-handshake";
    this.connectedSinceMs = Date.now();
    this.pushEvent("info", "system", `Switched demo scenario to '${scenario}'.`);
    const snap = await this.getSnapshot();
    this.emitLifecycle(snap.connection.lifecycle, `Demo scenario switched to '${scenario}'.`);
    return snap;
  }

  async getSnapshot(windowSeconds?: number): Promise<DashboardSnapshot> {
    if (windowSeconds !== undefined) {
      this.windowSeconds = windowSeconds;
    }
    this.sequence += 1;
    const snapshot = buildDemoSnapshot({
      scenario: this.scenario,
      connected: this.connected,
      lifecycleOverride: this.lifecycleOverride,
      connectedSinceMs: this.connectedSinceMs,
      tick: this.tick,
      windowSeconds: this.windowSeconds,
      settings: this.settings,
      events: [...this.events],
      probes: this.lastProbes,
    });
    snapshot.freshness.instance_id = this.instanceId;
    snapshot.freshness.sequence = this.sequence;
    return snapshot;
  }

  async discoverAdapters(overrides?: Record<string, AdapterClass>): Promise<DiscoverySnapshot> {
    if (overrides) {
      this.openPlanId = null;
      this.settings.adapter_overrides = { ...overrides };
    }
    const snap = await this.getSnapshot();
    this.pushEvent("info", "discovery", `Refreshed demo adapter discovery (${snap.discovery?.adapters.length ?? 0} interfaces).`);
    return snap.discovery!;
  }

  async runDoctor(overrides?: Record<string, AdapterClass>): Promise<DoctorReport> {
    if (overrides) {
      this.openPlanId = null;
      this.settings.adapter_overrides = { ...overrides };
    }
    const snap = await this.getSnapshot();
    this.pushEvent("info", "system", `Demo doctor checks completed (${snap.doctor?.checks.length ?? 0} checks).`);
    return snap.doctor!;
  }

  async runProbes(request?: ProbeRequest): Promise<ProbeReport> {
    // A probe request always starts from the full scenario, even after filtering.
    const base = demoProbeReport(this.scenario, new Date().toISOString());
    const filteredResults = request?.interface
      ? base.results.filter(
          (r) =>
            r.interface_alias.toLowerCase() === request.interface!.toLowerCase() ||
            String(r.interface_index) === request.interface,
        )
      : base.results;
    const succeeded = filteredResults.filter((r) => r.success).length;
    const report: ProbeReport = {
      timestamp_utc: new Date().toISOString(),
      timeout_ms: request?.timeout_ms ?? base.timeout_ms,
      targets: base.targets,
      results: filteredResults,
      summary: {
        total: filteredResults.length,
        succeeded,
        failed: filteredResults.length - succeeded,
      },
    };
    this.lastProbes = report;
    this.pushEvent(
      succeeded === filteredResults.length ? "info" : "warn",
      "probe",
      `Demo interface-bound probe run: ${succeeded}/${filteredResults.length} succeeded.`,
    );
    return report;
  }

  async planConnect(): Promise<ConnectDryRunPlan> {
    const snap = await this.getSnapshot();
    const eligible = snap.paths.filter((p) => p.enabled && p.bonding_state !== "excluded");
    this.openPlanId = crypto.randomUUID();
    return {
      plan_id: this.openPlanId,
      requires_elevation: true,
      simulated_only: true,
      selected_paths: eligible.map((p) => ({
        name: p.name,
        if_index: p.adapter_if_index,
        adapter_class: p.adapter_class,
        priority: p.priority,
        backup: p.backup,
      })),
      planned_actions: [
        {
          category: "session",
          description: `Establish Noise IKpsk2 session with ${this.settings.server.host}:${this.settings.server.port} (Demo simulation only)`,
          reversible: true,
        },
        {
          category: "wintun",
          description: "In production M4: Create Wintun L3 adapter (MultiLink 10.77.0.2/24)",
          reversible: true,
        },
        {
          category: "route",
          description: "In production M4: Add 0.0.0.0/1 + 128.0.0.0/1 routes via Wintun and /32 server host routes",
          reversible: true,
        },
        {
          category: "ipv6",
          description:
            this.settings.ipv6_policy === "block_v1"
              ? "In production M4: Apply IPv6 leak-prevention block rule while tunnel is active"
              : "IPv6 left unblocked per allow_with_warning preference",
          reversible: true,
        },
      ],
      warnings: [
        "DEMO MODE: Connecting here toggles simulated UI telemetry only. No Windows routes, Wintun adapter, or sockets are modified.",
      ],
      rollback_summary:
        "Disconnecting restores the initial simulated standby state; no host network configuration is altered.",
    };
  }

  async connect(planId: string): Promise<DashboardSnapshot> {
    if (planId !== this.openPlanId) {
      throw {
        code: "VALIDATION_ERROR",
        message: "This connection plan is no longer valid.",
        action_hint: "Review a new plan before connecting.",
        retryable: true,
      };
    }
    this.openPlanId = null;
    if (this.scenario === "empty-adapters") {
      throw {
        code: "DISCOVERY_FAILED",
        message: "Cannot start demo bond: no eligible WAN adapters are active.",
        action_hint: "Switch demo scenario or enable an adapter.",
        retryable: false,
      };
    }
    this.lifecycleOverride = "handshaking";
    this.emitLifecycle("handshaking", "Starting demo Noise IKpsk2 handshake.");
    this.connected = true;
    this.connectedSinceMs = Date.now();
    this.pushEvent("info", "handshake", "Demo Noise_IKpsk2 handshake completed; bonding paths active.");
    this.lifecycleOverride = undefined;
    const snap = await this.getSnapshot();
    this.emitLifecycle(snap.connection.lifecycle, "Demo session active.");
    return snap;
  }

  async disconnect(): Promise<DashboardSnapshot> {
    this.connected = false;
    this.openPlanId = null;
    this.lifecycleOverride = undefined;
    this.pushEvent("info", "system", "Demo bonding session disconnected cleanly.");
    const snap = await this.getSnapshot();
    this.emitLifecycle("disconnected", "Disconnected by user.");
    return snap;
  }

  async getSettings(): Promise<AppSettings> {
    return cloneSettings(this.settings);
  }

  async updateSettings(patch: AppSettingsPatch): Promise<AppSettings> {
    const next = applySettingsPatch(this.settings, patch);
    if (
      next.configured_inner_mtu === null ||
      next.configured_inner_mtu < 576 ||
      next.configured_inner_mtu > 1400
    ) {
      throw {
        code: "VALIDATION_ERROR",
        message: `Inner MTU ${next.configured_inner_mtu} must be between 576 and 1400 bytes.`,
        action_hint: "Adjust inner MTU within [576, 1400].",
        retryable: true,
      };
    }
    if (
      next.reorder_timeout_ms === null ||
      next.reorder_timeout_ms < 0 ||
      next.reorder_timeout_ms > 64
    ) {
      throw {
        code: "VALIDATION_ERROR",
        message: `Reorder timeout ${next.reorder_timeout_ms} ms must be between 0 and 64 ms.`,
        action_hint: "Set reorder timeout between 0 and 64 ms.",
        retryable: true,
      };
    }
    if (
      next.redundant_copies === null ||
      next.redundant_copies < 2 ||
      next.redundant_copies > 8
    ) {
      throw {
        code: "VALIDATION_ERROR",
        message: `Redundant copies (${next.redundant_copies}) must be between 2 and 8.`,
        action_hint: "Set redundant copies between 2 and 8.",
        retryable: true,
      };
    }
    this.openPlanId = null;
    const intervalChanged = next.preferences.refresh_interval_ms !== this.settings.preferences.refresh_interval_ms;
    this.settings = cloneSettings(next);
    if (intervalChanged) {
      for (const reschedule of this.refreshListeners) reschedule();
    }
    this.pushEvent(
      "info",
      "scheduler",
      `Updated demo settings (policy=${next.policy}, mode=${next.bonding_mode}, mtu=${next.configured_inner_mtu}).`,
    );
    return cloneSettings(this.settings);
  }

  async setPathPreference(patch: PathPreferencePatch): Promise<DashboardSnapshot> {
    const snap = await this.getSnapshot();
    const target = snap.paths.find(
      (p) =>
        p.adapter_luid === patch.selector ||
        p.name.toLowerCase() === patch.selector.toLowerCase() ||
        String(p.adapter_if_index) === patch.selector,
    );
    if (!target) {
      throw {
        code: "VALIDATION_ERROR",
        message: `Unknown adapter selector '${patch.selector}'.`,
        action_hint: "Refresh discovery and retry.",
        retryable: false,
      };
    }
    const current = this.settings.path_preferences[target.adapter_luid] ?? {
      enabled: target.enabled,
      priority: target.priority,
      backup: target.backup,
      data_limit_gb: target.data_limit_bytes ? Math.round(target.data_limit_bytes / 1024 ** 3) : null,
    };
    this.openPlanId = null;
    this.settings.path_preferences[target.adapter_luid] = {
      enabled: patch.enabled ?? current.enabled,
      priority: patch.priority ?? current.priority,
      backup: patch.backup ?? current.backup,
      data_limit_gb: patch.data_limit_gb !== undefined ? patch.data_limit_gb : current.data_limit_gb,
    };
    this.pushEvent(
      "info",
      "scheduler",
      `Updated path preference for ${target.name} (priority=${this.settings.path_preferences[target.adapter_luid].priority}, backup=${this.settings.path_preferences[target.adapter_luid].backup}).`,
    );
    return this.getSnapshot();
  }

  async exportDiagnosticsPreview(): Promise<DiagnosticBundlePreview> {
    const snap = await this.getSnapshot();
    const redactedBundle = {
      bundle_version: 1,
      evidence_source: snap.evidence_source,
      generated_at_utc: new Date().toISOString(),
      redaction_notice: "Private keys, PSKs, session secrets, MAC addresses, and raw PnP instance IDs omitted.",
      connection: snap.connection,
      server: {
        ...snap.server,
        psk_configured: snap.server.psk_configured,
      },
      doctor: snap.doctor,
      probes: snap.probes,
      events: snap.events,
    };
    return {
      filename: `multilink-diagnostics-demo-${new Date().toISOString().slice(0, 19).replace(/:/g, "-")}.json`,
      redacted_fields: [
        "client_static_private_key",
        "psk_material",
        "noise_transport_keys",
        "mac_addresses",
        "raw_pnp_instance_ids",
      ],
      json_preview: JSON.stringify(redactedBundle, null, 2),
    };
  }

  subscribeSnapshots(onSnapshot: (snapshot: DashboardSnapshot) => void): () => void {
    let timer: number;
    const schedule = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        this.tick += 1;
        void this.getSnapshot().then(onSnapshot);
        schedule();
      }, Math.max(500, this.settings.preferences.refresh_interval_ms));
    };
    this.refreshListeners.add(schedule);
    schedule();
    return () => {
      this.refreshListeners.delete(schedule);
      window.clearTimeout(timer);
    };
  }

  subscribeLifecycle(onLifecycle: (event: LifecycleEvent) => void): () => void {
    this.lifecycleListeners.add(onLifecycle);
    return () => {
      this.lifecycleListeners.delete(onLifecycle);
    };
  }

  subscribeLogs(onLog: (event: DiagnosticEvent) => void): () => void {
    this.logListeners.add(onLog);
    return () => {
      this.logListeners.delete(onLog);
    };
  }

  private emitLifecycle(
    lifecycle: DashboardSnapshot["connection"]["lifecycle"],
    reason: string | null,
  ): void {
    const event: LifecycleEvent = {
      lifecycle,
      reason,
      timestamp_utc: new Date().toISOString(),
      instance_id: this.instanceId,
      sequence: this.sequence,
    };
    for (const listener of this.lifecycleListeners) {
      listener(event);
    }
  }

  private pushEvent(
    severity: DiagnosticEvent["severity"],
    component: DiagnosticEvent["component"],
    message: string,
  ): void {
    const nextEvent: DiagnosticEvent = {
      id: `evt-${Date.now()}-${Math.random().toString(16).slice(2, 6)}`,
      timestamp_utc: new Date().toISOString(),
      severity,
      component,
      message,
      redacted: true as const,
    };
    this.events = [nextEvent, ...this.events].slice(0, 60);
    for (const listener of this.logListeners) {
      listener(nextEvent);
    }
  }
}
