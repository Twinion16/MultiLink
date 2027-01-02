import { webcrypto } from "node:crypto";
import { afterEach, describe, expect, it, vi } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { DemoBackendAdapter } from "@/adapters/demo-adapter";
import { defaultAdapterMode } from "@/adapters/registry";
import { TauriIpcAdapter } from "@/adapters/tauri-ipc";
import { formatBytes, formatLatencyMs, formatMbps, formatSpeedParts } from "@/lib/format";

let restoreWindow: (() => void) | null = null;

function withMockTauriWindow(
  ipcHandler: (cmd: string, args?: unknown) => unknown,
): void {
  const prev = (globalThis as { window?: unknown }).window;
  (globalThis as { window?: unknown }).window = { crypto: webcrypto };
  mockIPC(ipcHandler);
  restoreWindow = () => {
    clearMocks();
    if (prev === undefined) {
      delete (globalThis as { window?: unknown }).window;
    } else {
      (globalThis as { window?: unknown }).window = prev;
    }
  };
}

afterEach(() => {
  restoreWindow?.();
  restoreWindow = null;
});

describe("Formatting truthfulness", () => {
  it("renders null/undefined metrics as em-dash rather than invented zeros", () => {
    expect(formatMbps(null)).toBe("—");
    expect(formatMbps(undefined)).toBe("—");
    expect(formatBytes(null)).toBe("—");
    expect(formatLatencyMs(null)).toBe("—");
    expect(formatSpeedParts(null)).toEqual({ value: "—", unit: "Mbps" });
  });

  it("formats throughput and bytes cleanly", () => {
    expect(formatMbps(19_986_400)).toBe("20.0 Mbps");
    expect(formatBytes(1024 * 1024 * 512)).toBe("512 MB");
  });
});

describe("DemoBackendAdapter contract semantics", () => {
  it("prominently labels output as demo data and supports dynamic >3 path lists", async () => {
    const adapter = new DemoBackendAdapter();
    const caps = await adapter.getCapabilities();
    const snap = await adapter.getSnapshot();

    expect(caps.evidence_source).toBe("demo");
    expect(snap.evidence_source).toBe("demo");
    expect(snap.freshness.note).toContain("DEMO DATA");
    expect(snap.paths.length).toBeGreaterThanOrEqual(4);
    expect(snap.aggregate.active_paths).toBeGreaterThanOrEqual(3);

    const fiveMinSnap = await adapter.getSnapshot(300);
    expect(fiveMinSnap.analytics.window_seconds).toBe(300);
    expect(fiveMinSnap.analytics.samples[0].offset_s).toBeLessThanOrEqual(-290);
  });

  it("enforces connect dry-run confirmation and honest disconnected nulls", async () => {
    const adapter = new DemoBackendAdapter();
    const plan = await adapter.planConnect();
    expect(plan.planned_actions.length).toBeGreaterThan(0);

    await expect(adapter.connect("unknown-plan")).rejects.toMatchObject({
      code: "VALIDATION_ERROR",
    });

    const disconnected = await adapter.disconnect();
    expect(disconnected.connection.lifecycle).toBe("disconnected");
    expect(disconnected.connection.session_id).toBeNull();
    expect(disconnected.aggregate.download_bps).toBeNull();
    expect(disconnected.aggregate.upload_bps).toBeNull();

    const { plan_id } = await adapter.planConnect();
    const reconnected = await adapter.connect(plan_id);
    expect(reconnected.connection.lifecycle).toBe("connected");
    expect(reconnected.aggregate.combined_bps).toBeGreaterThan(0);
    await expect(adapter.connect(plan_id)).rejects.toMatchObject({ code: "VALIDATION_ERROR" });
  });

  it("validates settings boundaries against PROTOCOL.md limits", async () => {
    const adapter = new DemoBackendAdapter();
    const settings = await adapter.getSettings();

    await expect(
      adapter.updateSettings({ ...settings, configured_inner_mtu: 400 }),
    ).rejects.toMatchObject({ code: "VALIDATION_ERROR" });

    await expect(
      adapter.updateSettings({ ...settings, reorder_timeout_ms: 120 }),
    ).rejects.toMatchObject({ code: "VALIDATION_ERROR" });

    const valid = await adapter.updateSettings({
      ...settings,
      configured_inner_mtu: 1280,
      reorder_timeout_ms: 12,
    });
    expect(valid.configured_inner_mtu).toBe(1280);
    expect(valid.reorder_timeout_ms).toBe(12);
  });

  it("models single-wan, connecting-handshake, and empty-adapters states honestly", async () => {
    const adapter = new DemoBackendAdapter();

    const single = await adapter.setDemoScenario("single-wan");
    expect(single.connection.lifecycle).toBe("connected");
    expect(single.aggregate.active_paths).toBe(1);

    const connecting = await adapter.setDemoScenario("connecting-handshake");
    expect(connecting.connection.lifecycle).toBe("handshaking");
    expect(connecting.connection.session_id).toBeNull();
    expect(connecting.aggregate.download_bps).toBeNull();
    expect(connecting.aggregate.upload_bps).toBeNull();

    const empty = await adapter.setDemoScenario("empty-adapters");
    expect(empty.connection.lifecycle).toBe("disconnected");
    expect(empty.discovery?.routes).toEqual([]);
    expect(empty.paths.filter((p) => p.bonding_state !== "excluded")).toHaveLength(0);
  });

  it("tracks elapsed session time across changes in refresh interval", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("window", globalThis);
    try {
      const adapter = new DemoBackendAdapter();
      const before = await adapter.getSnapshot();
      const receive = vi.fn();
      const unsubscribe = adapter.subscribeSnapshots(receive);
      await adapter.updateSettings({ preferences: { refresh_interval_ms: 2500 } });
      await vi.advanceTimersByTimeAsync(5000);
      expect(receive).toHaveBeenCalledTimes(2);
      const after = await adapter.getSnapshot();
      expect(after.connection.connected_since_utc).toBe(before.connection.connected_since_utc);
      expect(after.connection.uptime_seconds).toBe(before.connection.uptime_seconds! + 5);
      unsubscribe();
      await vi.advanceTimersByTimeAsync(2500);
      expect(receive).toHaveBeenCalledTimes(2);
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });

  it("can cancel a handshake and later reconnect", async () => {
    const adapter = new DemoBackendAdapter();
    await adapter.setDemoScenario("connecting-handshake");
    await adapter.disconnect();
    const idle = await adapter.getSnapshot();
    expect(idle.connection.lifecycle).toBe("disconnected");
    expect(idle.server.status).toBe("standby");
    expect(idle.paths.every((path) => path.srtt_ms === null)).toBe(true);
    const plan = await adapter.planConnect();
    expect((await adapter.connect(plan.plan_id)).connection.lifecycle).toBe("connected");
  });

  it("runs each probe against the current adapters independently", async () => {
    const adapter = new DemoBackendAdapter();
    await adapter.runProbes({ interface: "WiFi", timeout_ms: 800 });
    expect((await adapter.runProbes({ interface: "22" })).summary.total).toBe(1);
    expect((await adapter.runProbes()).summary.total).toBe(4);
    const single = await adapter.setDemoScenario("single-wan");
    expect(single.probes?.summary.total).toBe(2);
    expect(single.probes?.results.every((r) => r.interface_alias === "WiFi")).toBe(true);
  });

  it("invalidates a reviewed demo plan when paths change", async () => {
    const adapter = new DemoBackendAdapter();
    await adapter.disconnect();
    const plan = await adapter.planConnect();
    await adapter.setPathPreference({ selector: "WiFi", enabled: false });
    await expect(adapter.connect(plan.plan_id)).rejects.toMatchObject({ code: "VALIDATION_ERROR" });
  });

  it("redacts secrets in diagnostic bundle previews", async () => {
    const adapter = new DemoBackendAdapter();
    const bundle = await adapter.exportDiagnosticsPreview();
    expect(bundle.redacted_fields).toContain("psk_material");
    expect(bundle.redacted_fields).toContain("client_static_private_key");
    expect(bundle.json_preview).toContain("redaction_notice");
  });
});

describe("TauriIpcAdapter honest unavailable state without Tauri host", () => {
  it("reports unavailable capabilities and null metrics without fabricating speeds", async () => {
    const adapter = new TauriIpcAdapter();
    const caps = await adapter.getCapabilities();
    expect(caps.evidence_source).toBe("unavailable");
    expect(caps.features.tunnel_control).toBe(false);

    const snap = await adapter.getSnapshot();
    expect(snap.evidence_source).toBe("unavailable");
    expect(snap.connection.lifecycle).toBe("unavailable");
    expect(snap.aggregate.download_bps).toBeNull();
    expect(snap.aggregate.upload_bps).toBeNull();
    expect(snap.paths).toHaveLength(0);

    await expect(adapter.connect("plan-1")).rejects.toMatchObject({
      code: "BACKEND_NOT_CONNECTED",
    });

    await expect(adapter.getSettings()).rejects.toMatchObject({
      code: "BACKEND_NOT_CONNECTED",
    });
    expect(defaultAdapterMode()).toBe("demo");
  });

  it("propagates real ml_get_settings failure cleanly without falling back to demo defaults", async () => {
    withMockTauriWindow((cmd) => {
      if (cmd === "ml_get_settings") {
        throw {
          code: "CONFIG_ERROR",
          message: "Failed to parse TOML configuration.",
          action_hint: "Inspect config syntax.",
          retryable: false,
        };
      }
      return null;
    });

    expect(defaultAdapterMode()).toBe("tauri-ipc");

    const adapter = new TauriIpcAdapter();
    await expect(adapter.getSettings()).rejects.toMatchObject({
      code: "CONFIG_ERROR",
      message: "Failed to parse TOML configuration.",
      retryable: false,
    });
  });

  it("rejects failed or forged demo snapshots on Tauri IPC and keeps unavailable metrics null", async () => {
    let returnForgedDemo = false;
    withMockTauriWindow((cmd) => {
      if (cmd === "ml_get_capabilities") {
        return {
          adapter_id: "mock-rust",
          backend_version: "0.3.0",
          protocol_version: 1,
          evidence_source: "local",
          max_paths_supported: 8,
          features: {
            discovery: true,
            doctor: true,
            probes: true,
            tunnel_control: false,
            wintun_routing: false,
            secret_storage: false,
            live_analytics: false,
            diagnostic_export: false,
          },
          unavailable_reason: null,
        };
      }
      if (cmd === "ml_get_snapshot") {
        if (returnForgedDemo) {
          return { evidence_source: "demo" };
        }
        throw {
          code: "SERVICE_UNAVAILABLE",
          message: "Named pipe disconnected",
          action_hint: "Restart service",
          retryable: true,
        };
      }
      return null;
    });

    const adapter = new TauriIpcAdapter();
    const failedSnap = await adapter.getSnapshot();
    expect(failedSnap.evidence_source).toBe("unavailable");
    expect(failedSnap.connection.lifecycle).toBe("unavailable");
    expect(failedSnap.aggregate.download_bps).toBeNull();
    expect(failedSnap.connection.last_error?.code).toBe("SERVICE_UNAVAILABLE");

    returnForgedDemo = true;
    const forgedSnap = await adapter.getSnapshot();
    expect(forgedSnap.evidence_source).toBe("unavailable");
    expect(forgedSnap.connection.lifecycle).toBe("unavailable");
    expect(forgedSnap.aggregate.download_bps).toBeNull();
  });

  it("validates diagnostic bundle preview and rejects malformed export replies", async () => {
    let valid = true;
    withMockTauriWindow((cmd) => {
      if (cmd === "ml_export_diagnostics_preview") {
        return valid
          ? {
              filename: "multilink-diagnostics-20261231.json",
              redacted_fields: ["mac_addresses", "ip_addresses"],
              json_preview: '{"ok":true}',
            }
          : { filename: "bad.json" };
      }
      return null;
    });

    const adapter = new TauriIpcAdapter();
    const preview = await adapter.exportDiagnosticsPreview();
    expect(preview.filename).toBe("multilink-diagnostics-20261231.json");
    expect(preview.redacted_fields).toEqual(["mac_addresses", "ip_addresses"]);

    valid = false;
    await expect(adapter.exportDiagnosticsPreview()).rejects.toMatchObject({
      code: "INTERNAL_ERROR",
    });
  });
});
