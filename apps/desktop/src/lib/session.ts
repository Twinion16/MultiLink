import type {
  ConnectionLifecycleState,
  DashboardSnapshot,
  LifecycleEvent,
} from "@/contracts/backend";

/** States in which a tunnel exists or is being built or torn down. */
const SESSION_STATES: ReadonlySet<ConnectionLifecycleState> = new Set([
  "discovering",
  "handshaking",
  "connected",
  "degraded",
  "reconnecting",
  "disconnecting",
]);

/**
 * Whether a tunnel may exist after observing `lifecycle`.
 *
 * Losing contact with the backend, or an error, does not prove the tunnel is
 * gone, so those states keep the previous answer. Only "disconnected" clears it.
 */
export function sessionMayExist(
  previous: boolean,
  lifecycle: ConnectionLifecycleState,
): boolean {
  if (SESSION_STATES.has(lifecycle)) return true;
  if (lifecycle === "disconnected") return false;
  return previous || lifecycle === "error";
}

type Ordered = {
  instance_id?: string | null;
  sequence?: number | null;
  timestamp: string;
};

const snapshotOrder = (s: DashboardSnapshot): Ordered => ({
  instance_id: s.freshness.instance_id,
  sequence: s.freshness.sequence,
  timestamp: s.freshness.captured_at_utc,
});

const eventOrder = (e: LifecycleEvent): Ordered => ({
  instance_id: e.instance_id,
  sequence: e.sequence,
  timestamp: e.timestamp_utc,
});

function isOlder(next: Ordered, current: Ordered): boolean {
  if (next.sequence != null && current.sequence != null) {
    // A restarted backend counts from the start again, so never compare across instances.
    return next.instance_id === current.instance_id && next.sequence < current.sequence;
  }
  return Date.parse(next.timestamp) < Date.parse(current.timestamp);
}

export function isOlderSnapshot(next: DashboardSnapshot, current: DashboardSnapshot): boolean {
  // "unavailable" snapshots are built by the UI and carry no backend ordering.
  if (next.evidence_source === "unavailable" || current.evidence_source === "unavailable") {
    return false;
  }
  return isOlder(snapshotOrder(next), snapshotOrder(current));
}

export function isEventOlderThanSnapshot(
  event: LifecycleEvent,
  snapshot: DashboardSnapshot,
): boolean {
  return (
    snapshot.evidence_source !== "unavailable" &&
    isOlder(eventOrder(event), snapshotOrder(snapshot))
  );
}

export function isSnapshotOlderThanEvent(
  snapshot: DashboardSnapshot,
  event: LifecycleEvent,
): boolean {
  return isOlder(snapshotOrder(snapshot), eventOrder(event));
}

/** Missed updates before live data counts as stale, with a floor for fast refresh rates. */
const MISSED_UPDATES = 5;
const MIN_STALE_MS = 10_000;

export function staleAfterMs(refreshIntervalMs: number | undefined): number {
  return Math.max(MIN_STALE_MS, (refreshIntervalMs ?? 0) * MISSED_UPDATES);
}

/** The backend only pushes updates while something is happening, so idle data cannot go stale. */
export function expectsUpdates(lifecycle: ConnectionLifecycleState): boolean {
  return SESSION_STATES.has(lifecycle) || lifecycle === "discovering";
}

/** Marks a snapshot stale and removes measurements that no longer describe the present. */
export function withoutLiveRates(snapshot: DashboardSnapshot, note: string): DashboardSnapshot {
  return {
    ...snapshot,
    freshness: { ...snapshot.freshness, stale: true, note },
    server: { ...snapshot.server, rtt_ms: null },
    aggregate: {
      ...snapshot.aggregate,
      download_bps: null,
      upload_bps: null,
      combined_bps: null,
    },
    paths: snapshot.paths.map((path) => ({
      ...path,
      weight_share_pct: null,
      download_bps: null,
      upload_bps: null,
      srtt_ms: null,
      queue_delay_ms: null,
      loss_pct: null,
      inflight_bytes: null,
    })),
  };
}
