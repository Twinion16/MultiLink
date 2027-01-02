import { describe, expect, it } from "vitest";
import { buildDemoSnapshot, DEFAULT_DEMO_SETTINGS } from "@/adapters/demo-data";
import { buildUnavailableSnapshot } from "@/adapters/tauri-ipc";
import { parseSnapshot } from "@/contracts/validate";

const demo = () =>
  JSON.parse(
    JSON.stringify(
      buildDemoSnapshot({
        scenario: "multi-wan-4path",
        connected: true,
        lifecycleOverride: undefined,
        connectedSinceMs: Date.now() - 10_000,
        tick: 1,
        windowSeconds: 60,
        settings: DEFAULT_DEMO_SETTINGS,
        events: [
          {
            id: "e1",
            timestamp_utc: "2026-12-29T14:00:00.000Z",
            severity: "info",
            component: "system",
            message: "m",
            redacted: true,
          },
        ],
        probes: null,
      }),
    ),
  );

type Json = Record<string, unknown>;

function parent(root: Json, path: string): [Json, string] {
  const keys = path.split(".");
  const last = keys.pop() as string;
  return [keys.reduce<Json>((node, key) => node[key] as Json, root), last];
}

const REQUIRED = [
  "evidence_source",
  "freshness",
  "freshness.captured_at_utc",
  "freshness.stale",
  "connection",
  "connection.lifecycle",
  "connection.policy",
  "server",
  "server.status",
  "aggregate",
  "aggregate.active_paths",
  "paths",
  "paths.0.name",
  "paths.0.bonding_state",
  "paths.0.warnings",
  "analytics",
  "analytics.samples",
  "analytics.path_labels",
  "events",
  "events.0.severity",
];

describe("UT-5 snapshot validation", () => {
  it("accepts valid snapshots", () => {
    expect(() => parseSnapshot(demo())).not.toThrow();
    expect(() => parseSnapshot(buildUnavailableSnapshot("x"))).not.toThrow();
  });

  it.each(REQUIRED)("rejects a snapshot with %s missing or null", (path) => {
    for (const change of ["missing", "null"]) {
      const snapshot = demo();
      const [node, key] = parent(snapshot, path);
      if (change === "missing") delete node[key];
      else node[key] = null;
      expect(() => parseSnapshot(snapshot), change).toThrow(path.replace(/\.(\d+)/g, "[$1]"));
    }
  });

  it.each([
    ["connection.lifecycle", "authenticating"],
    ["paths.0.bonding_state", "probing"],
    ["aggregate.download_bps", "72"],
    ["freshness.captured_at_utc", "yesterday"],
  ])("rejects %s = %j", (path, value) => {
    const snapshot = demo();
    const [node, key] = parent(snapshot, path);
    node[key] = value;
    expect(() => parseSnapshot(snapshot)).toThrow();
  });

  it("rejects values that are not objects", () => {
    for (const value of [null, undefined, "x", []]) {
      expect(() => parseSnapshot(value)).toThrow();
    }
  });
});
