import { describe, expect, it } from "vitest";
import { DemoBackendAdapter } from "@/adapters/demo-adapter";
import { TauriIpcAdapter } from "@/adapters/tauri-ipc";
import { formatBytes, formatLatencyMs, formatMbps, formatSpeedParts } from "@/lib/format";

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

    await expect(adapter.connect(false)).rejects.toMatchObject({
      code: "VALIDATION_ERROR",
    });

    const disconnected = await adapter.disconnect();
    expect(disconnected.connection.lifecycle).toBe("disconnected");
    expect(disconnected.connection.session_id).toBeNull();
    expect(disconnected.aggregate.download_bps).toBeNull();
    expect(disconnected.aggregate.upload_bps).toBeNull();

    const reconnected = await adapter.connect(true);
    expect(reconnected.connection.lifecycle).toBe("connected");
    expect(reconnected.aggregate.combined_bps).toBeGreaterThan(0);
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

    await expect(adapter.connect(true)).rejects.toMatchObject({
      code: "BACKEND_NOT_CONNECTED",
    });
  });
});
