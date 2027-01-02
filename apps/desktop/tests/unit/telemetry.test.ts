import { webcrypto } from "node:crypto";
import { afterEach, describe, expect, it, vi } from "vitest";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { DemoBackendAdapter } from "@/adapters/demo-adapter";
import {
  createBackendAdapter,
  registerBackendAdapterFactory,
} from "@/adapters/registry";
import { TauriIpcAdapter } from "@/adapters/tauri-ipc";
import { subscribeToAdapterEvents } from "@/adapters/types";
import { IPC_EVENT_NAMES, type LifecycleEvent } from "@/contracts/backend";
import {
  appendDiagnosticLog,
  applyLifecycleEvent,
  computeMetricCeiling,
  extractContiguousSegments,
  getSecurityPostureItems,
  getTruthBannerState,
  mergeDiagnosticLogs,
} from "@/lib/telemetry";

function installBrowserWindowMock(): () => void {
  const previousWindow = (globalThis as { window?: unknown }).window;
  (globalThis as { window?: unknown }).window = {
    crypto: webcrypto,
  };
  return () => {
    clearMocks();
    if (previousWindow === undefined) {
      delete (globalThis as { window?: unknown }).window;
    } else {
      (globalThis as { window?: unknown }).window = previousWindow;
    }
  };
}

let cleanupWindow: (() => void) | null = null;

afterEach(() => {
  cleanupWindow?.();
  cleanupWindow = null;
  registerBackendAdapterFactory("tauri-ipc", null);
  registerBackendAdapterFactory("demo", null);
  vi.restoreAllMocks();
});

describe("Truth banner state (CM-004)", () => {
  it("drives labels and tones strictly from evidence_source and freshness", () => {
    expect(
      getTruthBannerState({
        evidenceSource: "local",
        loading: false,
        hasSnapshot: true,
      }),
    ).toMatchObject({
      badge: "LOCAL (SHARED UPLINK)",
      tone: "warn",
    });

    expect(
      getTruthBannerState({
        evidenceSource: "local",
        loading: false,
        hasSnapshot: true,
        tunnelUnavailable: true,
      }),
    ).toMatchObject({
      badge: "LOCAL (READ-ONLY)",
      tone: "warn",
    });

    expect(
      getTruthBannerState({
        evidenceSource: "field",
        loading: false,
        hasSnapshot: true,
        stale: false,
      }),
    ).toMatchObject({
      badge: "LIVE FIELD",
      tone: "ok",
    });

    expect(
      getTruthBannerState({
        evidenceSource: "field",
        loading: false,
        hasSnapshot: true,
        stale: true,
      }),
    ).toMatchObject({
      badge: "LIVE FIELD (STALE)",
      tone: "warn",
    });

    expect(
      getTruthBannerState({
        evidenceSource: "simulated",
        loading: false,
        hasSnapshot: true,
      }),
    ).toMatchObject({
      badge: "SIMULATED",
      tone: "warn",
    });

    expect(
      getTruthBannerState({
        evidenceSource: "unavailable",
        loading: true,
        hasSnapshot: false,
      }),
    ).toMatchObject({
      badge: "CHECKING BACKEND",
      tone: "neutral",
    });
  });
});

describe("Null telemetry segmentation without zero interpolation (CM-007)", () => {
  it("splits contiguous runs across null gaps and preserves isolated points", () => {
    const samples = [10, 20, null, 35, null, 40, 50];
    const result = extractContiguousSegments(
      samples,
      (v) => v,
      (i) => i * 10,
      (v) => 100 - v,
      100,
    );

    expect(result.hasAnyValue).toBe(true);
    expect(result.polylines).toEqual(["0.0,90.0 10.0,80.0", "50.0,60.0 60.0,50.0"]);
    expect(result.areaPolygons).toEqual([
      "0.0,100.0 0.0,90.0 10.0,80.0 10.0,100.0",
      "50.0,100.0 50.0,60.0 60.0,50.0 60.0,100.0",
    ]);
    expect(result.isolatedPoints).toEqual([{ x: 30, y: 65 }]);
  });

  it("reports hasAnyValue=false when every measurement is null", () => {
    const result = extractContiguousSegments(
      [null, null, undefined, Number.NaN],
      (v) => v,
      (i) => i * 10,
      (v) => v,
      100,
    );

    expect(result.hasAnyValue).toBe(false);
    expect(result.polylines).toEqual([]);
    expect(result.areaPolygons).toEqual([]);
    expect(result.isolatedPoints).toEqual([]);
  });

  it("keeps disconnected Demo analytics samples null instead of inventing zeros", async () => {
    const adapter = new DemoBackendAdapter();
    const disconnected = await adapter.disconnect();
    expect(disconnected.analytics.samples.length).toBeGreaterThan(0);
    for (const sample of disconnected.analytics.samples) {
      expect(sample.aggregate_download_bps).toBeNull();
      expect(sample.aggregate_upload_bps).toBeNull();
      for (const pathMetrics of Object.values(sample.per_path)) {
        expect(pathMetrics.throughput_bps).toBeNull();
        expect(pathMetrics.latency_ms).toBeNull();
        expect(pathMetrics.loss_pct).toBeNull();
      }
    }
  });
});

describe("Lifecycle and log event subscriptions with clean unmount (CM-002)", () => {
  it("subscribes to Tauri lifecycle/log events and cleans up when unmounted after registration", async () => {
    cleanupWindow = installBrowserWindowMock();

    const listenCounts = new Map<string, number>();
    const unlistenCounts = new Map<string, number>();
    const handlers = new Map<string, Array<{ id: number; callbackId: number }>>();

    mockIPC((cmd, args) => {
      if (cmd === "plugin:event|listen") {
        const payload = args as { event: string; handler: number };
        listenCounts.set(payload.event, (listenCounts.get(payload.event) ?? 0) + 1);
        const list = handlers.get(payload.event) ?? [];
        list.push({ id: payload.handler, callbackId: payload.handler });
        handlers.set(payload.event, list);
        return payload.handler;
      }
      if (cmd === "plugin:event|unlisten") {
        const payload = args as { event: string; eventId: number };
        unlistenCounts.set(payload.event, (unlistenCounts.get(payload.event) ?? 0) + 1);
        const list = (handlers.get(payload.event) ?? []).filter((h) => h.id !== payload.eventId);
        handlers.set(payload.event, list);
        return null;
      }
      return null;
    });

    const adapter = new TauriIpcAdapter();
    const receivedLifecycle: LifecycleEvent[] = [];
    const receivedLogs: string[] = [];

    const cleanup = subscribeToAdapterEvents(adapter, {
      onSnapshot: () => {},
      onLifecycle: (evt) => receivedLifecycle.push(evt),
      onLog: (evt) => receivedLogs.push(evt.id),
    });

    // Flush async microtasks so listen() promises settle and assign unlisten handles.
    await new Promise((r) => setTimeout(r, 0));

    expect(listenCounts.get(IPC_EVENT_NAMES.SNAPSHOT)).toBe(1);
    expect(listenCounts.get(IPC_EVENT_NAMES.LIFECYCLE)).toBe(1);
    expect(listenCounts.get(IPC_EVENT_NAMES.LOG)).toBe(1);

    const emitMock = (eventName: string, payload: unknown) => {
      for (const h of handlers.get(eventName) ?? []) {
        (
          window as unknown as {
            __TAURI_INTERNALS__: { runCallback: (id: number, data: unknown) => void };
          }
        ).__TAURI_INTERNALS__.runCallback(h.callbackId, {
          event: eventName,
          id: h.id,
          payload,
        });
      }
    };

    emitMock(IPC_EVENT_NAMES.LIFECYCLE, {
      lifecycle: "degraded",
      reason: "Packet loss > 20%",
      timestamp_utc: "2026-12-29T14:00:00.000Z",
    });
    emitMock(IPC_EVENT_NAMES.LOG, {
      id: "evt-wire-1",
      timestamp_utc: "2026-12-29T14:00:01.000Z",
      severity: "warn",
      component: "scheduler",
      message: "Path USB Tether A marked degraded",
      redacted: true,
    });

    expect(receivedLifecycle).toHaveLength(1);
    expect(receivedLifecycle[0].lifecycle).toBe("degraded");
    expect(receivedLogs).toEqual(["evt-wire-1"]);

    cleanup();
    cleanup(); // Idempotent second call must not double-unlisten.
    await new Promise((r) => setTimeout(r, 0));

    expect(unlistenCounts.get(IPC_EVENT_NAMES.SNAPSHOT)).toBe(1);
    expect(unlistenCounts.get(IPC_EVENT_NAMES.LIFECYCLE)).toBe(1);
    expect(unlistenCounts.get(IPC_EVENT_NAMES.LOG)).toBe(1);

    // Further events emitted after unmount must not trigger callbacks.
    emitMock(IPC_EVENT_NAMES.LIFECYCLE, {
      lifecycle: "connected",
      reason: null,
      timestamp_utc: "2026-12-29T14:00:05.000Z",
    });
    expect(receivedLifecycle).toHaveLength(1);
  });

  it("cleans up pending Tauri listeners if unmounted before listen() settles", async () => {
    cleanupWindow = installBrowserWindowMock();

    const pendingListens: Array<{ event: string; handler: number; resolve: (id: number) => void }> = [];
    const unlistened: Array<{ event: string; eventId: number }> = [];

    mockIPC((cmd, args) => {
      if (cmd === "plugin:event|listen") {
        const payload = args as { event: string; handler: number };
        return new Promise<number>((resolve) => {
          pendingListens.push({ event: payload.event, handler: payload.handler, resolve });
        });
      }
      if (cmd === "plugin:event|unlisten") {
        unlistened.push(args as { event: string; eventId: number });
        return null;
      }
      return null;
    });

    const adapter = new TauriIpcAdapter();
    const received: LifecycleEvent[] = [];
    const unsub = adapter.subscribeLifecycle((evt) => received.push(evt));

    // Unmount before listen() resolves.
    unsub();
    expect(pendingListens).toHaveLength(1);
    pendingListens[0].resolve(pendingListens[0].handler);

    // Flush microtasks so `.then` executes unlisten immediately.
    await new Promise((r) => setTimeout(r, 0));

    expect(unlistened).toEqual([
      { event: IPC_EVENT_NAMES.LIFECYCLE, eventId: pendingListens[0].handler },
    ]);
    expect(received).toHaveLength(0);
  });

  it("applies lifecycle disconnect and deduplicates log updates cleanly", async () => {
    const adapter = new DemoBackendAdapter();
    const snap = await adapter.getSnapshot();
    expect(snap.aggregate.download_bps).not.toBeNull();

    const nextSnap = applyLifecycleEvent(snap, {
      lifecycle: "disconnected",
      reason: "User disconnected",
      timestamp_utc: "2026-12-29T14:15:00.000Z",
    });

    expect(nextSnap.connection.lifecycle).toBe("disconnected");
    expect(nextSnap.connection.session_id).toBeNull();
    expect(nextSnap.aggregate.download_bps).toBeNull();
    expect(nextSnap.aggregate.upload_bps).toBeNull();
    expect(nextSnap.aggregate.active_paths).toBe(0);
    expect(nextSnap.server.status).toBe("standby");
    expect(nextSnap.server.rtt_ms).toBeNull();
    expect(nextSnap.server.effective_inner_mtu).toBeNull();
    expect(nextSnap.aggregate.standby_paths).toBe(
      nextSnap.paths.filter((p) => p.bonding_state === "standby" || p.bonding_state === "backup").length,
    );

    const logEvt = {
      id: "log-unique-1",
      timestamp_utc: "2026-12-29T14:15:01.000Z",
      severity: "info" as const,
      component: "system" as const,
      message: "Redacted status line",
      redacted: true as const,
    };
    const withLog = appendDiagnosticLog(nextSnap, logEvt);
    const withDupLog = appendDiagnosticLog(withLog, logEvt);
    expect(withDupLog.events.filter((e) => e.id === "log-unique-1")).toHaveLength(1);

    // Merged snapshot preserves pushed logs while deduplicating by id.
    const merged = mergeDiagnosticLogs(nextSnap, [logEvt]);
    expect(merged.events[0].id).toBe("log-unique-1");
  });
});

describe("Adapter factory registry and security posture metadata", () => {
  it("supports swapping backend adapters cleanly via registerBackendAdapterFactory", async () => {
    const customAdapter = new DemoBackendAdapter();
    registerBackendAdapterFactory("tauri-ipc", () => customAdapter);

    const resolved = createBackendAdapter("tauri-ipc");
    expect(resolved).toBe(customAdapter);

    const snap = await resolved.getSnapshot();
    const items = getSecurityPostureItems(snap, await resolved.getCapabilities());
    const zeroize = items.find((item) => item.id === "zeroize-boundary");
    expect(zeroize?.detail).toContain("snow 0.10.3");
  });

  it("scales packet-loss Y-axis cleanly without squashing sub-1% loss", () => {
    expect(computeMetricCeiling("loss_pct", 0.46)).toBe(1.3);
    expect(computeMetricCeiling("loss_pct", 24)).toBe(30);
    expect(computeMetricCeiling("loss_pct", 95)).toBe(100);
    expect(computeMetricCeiling("latency_ms", 20)).toBe(46);
    expect(computeMetricCeiling("throughput_bps", 5_000_000)).toBe(11_500_000);
  });
});
