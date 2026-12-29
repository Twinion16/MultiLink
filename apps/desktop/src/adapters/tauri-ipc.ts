import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  type AdapterClass,
  type AppSettings,
  type BackendCapabilities,
  type ConnectDryRunPlan,
  type ContractError,
  type DashboardSnapshot,
  type DiagnosticBundlePreview,
  type DiagnosticEvent,
  type DiscoverySnapshot,
  type DoctorReport,
  IPC_EVENT_NAMES,
  type LifecycleEvent,
  type PathPreferencePatch,
  type ProbeReport,
  type ProbeRequest,
} from "@/contracts/backend";
import type { BackendAdapter } from "./types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function normalizeContractError(err: unknown, fallbackMessage: string): ContractError {
  if (typeof err === "object" && err !== null && "code" in err && "message" in err) {
    return err as ContractError;
  }
  return {
    code: "BACKEND_NOT_CONNECTED",
    message: err instanceof Error ? err.message : fallbackMessage,
    action_hint:
      "Start the MultiLink desktop via Tauri with OpenCode's backend wired, or switch to Demo Data mode.",
    retryable: false,
  };
}

export function buildUnavailableSnapshot(reason: string, error?: ContractError): DashboardSnapshot {
  const nowIso = new Date().toISOString();
  return {
    evidence_source: "unavailable",
    freshness: {
      captured_at_utc: nowIso,
      age_ms: null,
      stale: true,
      note: reason,
    },
    connection: {
      lifecycle: "unavailable",
      bonding_mode: "automatic",
      policy: "balanced",
      session_id: null,
      connected_since_utc: null,
      uptime_seconds: null,
      reconnect_attempts: 0,
      last_error:
        error ?? {
          code: "BACKEND_NOT_CONNECTED",
          message: reason,
          action_hint:
            "Wire multilink-core and multilinkd IPC in apps/desktop/src-tauri, or use Demo Data for UI inspection.",
          retryable: false,
        },
    },
    server: {
      endpoint: null,
      label: null,
      status: "unknown",
      rtt_ms: null,
      handshake_protocol: "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s",
      server_key_fingerprint: null,
      psk_configured: false,
      replay_window_bits: 1024,
      effective_inner_mtu: null,
      configured_inner_mtu: 1400,
    },
    aggregate: {
      download_bps: null,
      upload_bps: null,
      combined_bps: null,
      sample_window_ms: 1000,
      active_paths: 0,
      standby_paths: 0,
      total_adapters: 0,
      total_rx_bytes: null,
      total_tx_bytes: null,
      protocol_overhead_ppm: null,
      wire_overhead_ppm: null,
      overhead_note: null,
      reorder: null,
      transport: null,
    },
    paths: [],
    discovery: null,
    doctor: null,
    probes: null,
    analytics: {
      window_seconds: 60,
      path_labels: {},
      samples: [],
    },
    events: [
      {
        id: "evt-unavailable",
        timestamp_utc: nowIso,
        severity: "warn",
        component: "ipc",
        message: reason,
        redacted: true,
      },
    ],
  };
}

export class TauriIpcAdapter implements BackendAdapter {
  readonly id = "tauri-ipc";

  async getCapabilities(): Promise<BackendCapabilities> {
    if (!isTauriRuntime()) {
      return {
        adapter_id: "tauri-ipc-browser-preview",
        backend_version: null,
        protocol_version: 1,
        evidence_source: "unavailable",
        max_paths_supported: null,
        features: {
          discovery: false,
          doctor: false,
          probes: false,
          tunnel_control: false,
          wintun_routing: false,
          secret_storage: false,
          live_analytics: false,
          diagnostic_export: false,
        },
        unavailable_reason:
          "Browser preview detected without a Tauri host runtime. No Rust service or Windows adapters are attached.",
      };
    }
    try {
      return await invoke<BackendCapabilities>("ml_get_capabilities");
    } catch (err) {
      const normalized = normalizeContractError(err, "Failed to query Tauri backend capabilities.");
      return {
        adapter_id: this.id,
        backend_version: null,
        protocol_version: 1,
        evidence_source: "unavailable",
        max_paths_supported: null,
        features: {
          discovery: false,
          doctor: false,
          probes: false,
          tunnel_control: false,
          wintun_routing: false,
          secret_storage: false,
          live_analytics: false,
          diagnostic_export: false,
        },
        unavailable_reason: normalized.message,
      };
    }
  }

  async getSnapshot(windowSeconds = 60): Promise<DashboardSnapshot> {
    const caps = await this.getCapabilities();
    if (!isTauriRuntime() || caps.evidence_source === "unavailable") {
      return buildUnavailableSnapshot(
        caps.unavailable_reason ??
          "Tauri IPC host is present, but OpenCode's Rust networking backend is not connected yet.",
      );
    }
    try {
      const snap = await invoke<DashboardSnapshot>("ml_get_snapshot", {
        windowSeconds,
      });
      if (snap.evidence_source === "demo") {
        const invalidSourceError: ContractError = {
          code: "INTERNAL_ERROR",
          message:
            "Real Tauri IPC returned unexpected 'demo' evidence source; refusing to display synthetic data as live.",
          action_hint: "Check Rust backend telemetry serialization and evidence_source labeling.",
          retryable: false,
        };
        return buildUnavailableSnapshot(invalidSourceError.message, invalidSourceError);
      }
      return snap;
    } catch (err) {
      const ce = normalizeContractError(err, "Snapshot unavailable from Rust backend.");
      return buildUnavailableSnapshot(ce.message, ce);
    }
  }

  async discoverAdapters(overrides?: Record<string, AdapterClass>): Promise<DiscoverySnapshot> {
    return this.callTauri<DiscoverySnapshot>("ml_discover_adapters", { overrides });
  }

  async runDoctor(overrides?: Record<string, AdapterClass>): Promise<DoctorReport> {
    return this.callTauri<DoctorReport>("ml_run_doctor", { overrides });
  }

  async runProbes(request?: ProbeRequest): Promise<ProbeReport> {
    return this.callTauri<ProbeReport>("ml_run_probes", request ? { ...request } : {});
  }

  async planConnect(): Promise<ConnectDryRunPlan> {
    return this.callTauri<ConnectDryRunPlan>("ml_plan_connect");
  }

  async connect(confirmed: boolean): Promise<DashboardSnapshot> {
    return this.callTauri<DashboardSnapshot>("ml_connect", { confirmed });
  }

  async disconnect(): Promise<DashboardSnapshot> {
    return this.callTauri<DashboardSnapshot>("ml_disconnect");
  }

  async getSettings(): Promise<AppSettings> {
    return this.callTauri<AppSettings>("ml_get_settings");
  }

  async updateSettings(settings: AppSettings): Promise<AppSettings> {
    return this.callTauri<AppSettings>("ml_update_settings", { settings });
  }

  async setPathPreference(patch: PathPreferencePatch): Promise<DashboardSnapshot> {
    return this.callTauri<DashboardSnapshot>("ml_set_path_preference", { ...patch });
  }

  async exportDiagnosticsPreview(): Promise<DiagnosticBundlePreview> {
    return this.callTauri<DiagnosticBundlePreview>("ml_export_diagnostics_preview");
  }

  subscribeSnapshots(onSnapshot: (snapshot: DashboardSnapshot) => void): () => void {
    return this.subscribeTauriEvent<DashboardSnapshot>(IPC_EVENT_NAMES.SNAPSHOT, onSnapshot);
  }

  subscribeLifecycle(onLifecycle: (event: LifecycleEvent) => void): () => void {
    return this.subscribeTauriEvent<LifecycleEvent>(IPC_EVENT_NAMES.LIFECYCLE, onLifecycle);
  }

  subscribeLogs(onLog: (event: DiagnosticEvent) => void): () => void {
    return this.subscribeTauriEvent<DiagnosticEvent>(IPC_EVENT_NAMES.LOG, onLog);
  }

  private subscribeTauriEvent<T>(eventName: string, handler: (payload: T) => void): () => void {
    if (!isTauriRuntime()) {
      return () => {};
    }
    let active = true;
    let unlistenFn: (() => void) | undefined;
    void listen<T>(eventName, (event) => {
      if (active) {
        handler(event.payload);
      }
    })
      .then((unlisten) => {
        if (active) {
          unlistenFn = unlisten;
        } else {
          // Ensure listeners registered while unmounting are cleaned up once settled.
          void Promise.resolve(unlisten()).catch(() => {});
        }
      })
      .catch(() => {
        // Ignore listener setup failure when running without an attached event plugin.
      });

    return () => {
      if (!active) return;
      active = false;
      if (unlistenFn) {
        const fn = unlistenFn;
        unlistenFn = undefined;
        void Promise.resolve(fn()).catch(() => {});
      }
    };
  }

  private async callTauri<T>(command: string, args?: Record<string, unknown>): Promise<T> {
    if (!isTauriRuntime()) {
      throw normalizeContractError(
        null,
        `Cannot execute '${command}': Tauri host runtime is not attached.`,
      );
    }
    try {
      return await invoke<T>(command, args);
    } catch (err) {
      throw normalizeContractError(err, `Tauri command '${command}' failed.`);
    }
  }
}
