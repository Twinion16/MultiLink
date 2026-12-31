import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  type AdapterClass,
  type AppSettings,
  type AppSettingsPatch,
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
import {
  parseCapabilities,
  parseConnectPlan,
  parseDiagnosticBundlePreview,
  parseDiagnosticEvent,
  parseLifecycleEvent,
  parseSettings,
  parseSnapshot,
} from "@/contracts/validate";
import type { BackendAdapter } from "./types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function normalizeContractError(err: unknown, fallbackMessage: string): ContractError {
  if (typeof err === "object" && err !== null && "code" in err && "message" in err) {
    return err as ContractError;
  }
  // Tauri itself rejects with plain text, for example for a wrong argument or a denied command.
  if (typeof err === "string") {
    return { code: "INTERNAL_ERROR", message: err, action_hint: null, retryable: false };
  }
  return {
    code: "BACKEND_NOT_CONNECTED",
    message: err instanceof Error ? err.message : fallbackMessage,
    action_hint:
      "Start the MultiLink desktop via Tauri with OpenCode's backend wired.",
    retryable: false,
  };
}

function contractViolation(what: string, err: unknown): ContractError {
  return {
    code: "INTERNAL_ERROR",
    message: `The backend sent an invalid ${what}: ${err instanceof Error ? err.message : String(err)}`,
    action_hint: "The desktop app and the backend may be different versions.",
    retryable: false,
  };
}

/** A malformed snapshot becomes an explained "unavailable" state; it never reaches the screens. */
function toSnapshot(value: unknown): DashboardSnapshot {
  try {
    const snapshot = parseSnapshot(value);
    if (snapshot.evidence_source !== "demo") return snapshot;
  } catch (err) {
    const violation = contractViolation("snapshot", err);
    return buildUnavailableSnapshot(violation.message, violation);
  }
  const demoError: ContractError = {
    code: "INTERNAL_ERROR",
    message:
      "Real Tauri IPC returned unexpected 'demo' evidence source; refusing to display synthetic data as live.",
    action_hint: "Check Rust backend telemetry serialization and evidence_source labeling.",
    retryable: false,
  };
  return buildUnavailableSnapshot(demoError.message, demoError);
}

function parseOrThrow<T>(what: string, parse: (value: unknown) => T, value: unknown): T {
  try {
    return parse(value);
  } catch (err) {
    throw contractViolation(what, err);
  }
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
            "Wire multilink-core and multilinkd IPC in apps/desktop/src-tauri.",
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
      replay_window_bits: 4096,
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
      return parseOrThrow(
        "capability report",
        parseCapabilities,
        await invoke("ml_get_capabilities"),
      );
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
      return toSnapshot(
        await invoke("ml_get_snapshot", { request: { window_seconds: windowSeconds } }),
      );
    } catch (err) {
      const ce = normalizeContractError(err, "Snapshot unavailable from Rust backend.");
      return buildUnavailableSnapshot(ce.message, ce);
    }
  }

  async discoverAdapters(overrides?: Record<string, AdapterClass>): Promise<DiscoverySnapshot> {
    return this.callTauri<DiscoverySnapshot>("ml_discover_adapters", { request: { overrides } });
  }

  async runDoctor(overrides?: Record<string, AdapterClass>): Promise<DoctorReport> {
    return this.callTauri<DoctorReport>("ml_run_doctor", { request: { overrides } });
  }

  async runProbes(request?: ProbeRequest): Promise<ProbeReport> {
    return this.callTauri<ProbeReport>("ml_run_probes", { request: request ?? {} });
  }

  async planConnect(): Promise<ConnectDryRunPlan> {
    return parseOrThrow(
      "connection plan",
      parseConnectPlan,
      await this.callTauri("ml_plan_connect"),
    );
  }

  async connect(planId: string): Promise<DashboardSnapshot> {
    return toSnapshot(
      await this.callTauri("ml_connect", { request: { plan_id: planId, confirmed: true } }),
    );
  }

  async disconnect(): Promise<DashboardSnapshot> {
    return toSnapshot(await this.callTauri("ml_disconnect"));
  }

  async getSettings(): Promise<AppSettings> {
    return parseOrThrow("settings reply", parseSettings, await this.callTauri("ml_get_settings"));
  }

  async updateSettings(patch: AppSettingsPatch): Promise<AppSettings> {
    return parseOrThrow(
      "settings reply",
      parseSettings,
      await this.callTauri("ml_update_settings", { patch }),
    );
  }

  async setPathPreference(patch: PathPreferencePatch): Promise<DashboardSnapshot> {
    return toSnapshot(await this.callTauri("ml_set_path_preference", { patch }));
  }

  async exportDiagnosticsPreview(): Promise<DiagnosticBundlePreview> {
    return parseOrThrow(
      "diagnostic bundle preview",
      parseDiagnosticBundlePreview,
      await this.callTauri("ml_export_diagnostics_preview"),
    );
  }

  subscribeSnapshots(onSnapshot: (snapshot: DashboardSnapshot) => void): () => void {
    return this.subscribeTauriEvent(IPC_EVENT_NAMES.SNAPSHOT, toSnapshot, onSnapshot);
  }

  subscribeLifecycle(onLifecycle: (event: LifecycleEvent) => void): () => void {
    return this.subscribeTauriEvent(IPC_EVENT_NAMES.LIFECYCLE, parseLifecycleEvent, onLifecycle);
  }

  subscribeLogs(onLog: (event: DiagnosticEvent) => void): () => void {
    return this.subscribeTauriEvent(IPC_EVENT_NAMES.LOG, parseDiagnosticEvent, onLog);
  }

  private subscribeTauriEvent<T>(
    eventName: string,
    parse: (payload: unknown) => T,
    handler: (payload: T) => void,
  ): () => void {
    if (!isTauriRuntime()) {
      return () => {};
    }
    let active = true;
    let unlistenFn: (() => void) | undefined;
    void listen<unknown>(eventName, (event) => {
      if (!active) return;
      let payload: T;
      try {
        payload = parse(event.payload);
      } catch (err) {
        console.warn(contractViolation(`${eventName} event`, err).message);
        return;
      }
      handler(payload);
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
