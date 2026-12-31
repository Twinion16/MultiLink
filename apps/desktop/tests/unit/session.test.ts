import { describe, expect, it } from "vitest";
import { buildUnavailableSnapshot } from "@/adapters/tauri-ipc";
import type { DashboardSnapshot } from "@/contracts/backend";
import {
  isOlderSnapshot,
  isSnapshotOlderThanEvent,
  sessionMayExist,
  staleAfterMs,
  withoutLiveRates,
} from "@/lib/session";

function snap(time: string, sequence?: number, instance_id = "a"): DashboardSnapshot {
  const base = buildUnavailableSnapshot("fixture");
  return {
    ...base,
    evidence_source: "field",
    freshness: { captured_at_utc: time, age_ms: 0, stale: false, note: null, sequence, instance_id },
  };
}

const T1 = "2026-12-29T14:00:00.000Z";
const T2 = "2026-12-29T15:00:00.000Z";

describe("snapshot ordering", () => {
  it("orders by sequence even when the wall clock was set back", () => {
    expect(isOlderSnapshot(snap(T2, 1), snap(T1, 2))).toBe(true);
    expect(isOlderSnapshot(snap(T1, 2), snap(T2, 1))).toBe(false);
  });

  it("accepts a restarted backend whose sequence starts over", () => {
    expect(isOlderSnapshot(snap(T2, 1, "b"), snap(T1, 900, "a"))).toBe(false);
  });

  it("falls back to the capture time without a sequence", () => {
    expect(isOlderSnapshot(snap(T1), snap(T2))).toBe(true);
    expect(isOlderSnapshot(snap(T2), snap(T2))).toBe(false);
  });

  it("never ranks a UI-built unavailable snapshot against backend data", () => {
    expect(isOlderSnapshot(snap(T1), buildUnavailableSnapshot("lost"))).toBe(false);
  });

  it("compares snapshots with lifecycle events", () => {
    const event = { lifecycle: "disconnected", reason: null, timestamp_utc: T1, instance_id: "a", sequence: 5 } as const;
    expect(isSnapshotOlderThanEvent(snap(T2, 4), event)).toBe(true);
    expect(isSnapshotOlderThanEvent(snap(T1, 6), event)).toBe(false);
  });
});

describe("sessionMayExist", () => {
  it("treats waiting/connecting states as an active session that can cancel", () => {
    expect(sessionMayExist(false, "discovering")).toBe(true);
    expect(sessionMayExist(false, "handshaking")).toBe(true);
    expect(sessionMayExist(true, "unavailable")).toBe(true);
    expect(sessionMayExist(true, "discovering")).toBe(true);
    expect(sessionMayExist(true, "disconnected")).toBe(false);
    expect(sessionMayExist(false, "unavailable")).toBe(false);
    expect(sessionMayExist(false, "error")).toBe(true);
  });
});

describe("staleness", () => {
  it("allows five missed updates but never less than ten seconds", () => {
    expect(staleAfterMs(1000)).toBe(10_000);
    expect(staleAfterMs(5000)).toBe(25_000);
    expect(staleAfterMs(undefined)).toBe(10_000);
  });

  it("keeps the lifecycle but removes current rates", () => {
    const live = snap(T1, 1);
    live.connection.lifecycle = "connected";
    live.aggregate.download_bps = 72_000_000;
    const stale = withoutLiveRates(live, "silent");
    expect(stale.connection.lifecycle).toBe("connected");
    expect(stale.aggregate.download_bps).toBeNull();
    expect(stale.freshness).toMatchObject({ stale: true, note: "silent" });
  });
});
