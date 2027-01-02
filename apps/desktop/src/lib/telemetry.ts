import type {
  BackendCapabilities,
  DashboardSnapshot,
  DiagnosticEvent,
  EvidenceSource,
  LifecycleEvent,
} from "@/contracts/backend";

export interface TruthBannerState {
  tone: "warn" | "ok" | "error" | "neutral";
  badge: string;
  summary: string;
  detail: string | null;
}

/**
 * Derive the global top truth/status banner exclusively from `evidence_source`
 * and freshness metadata so a live Tauri backend is never mislabeled by adapter mode.
 */
export function getTruthBannerState(params: {
  evidenceSource: EvidenceSource | null | undefined;
  loading: boolean;
  hasSnapshot: boolean;
  stale?: boolean;
  staleNote?: string | null;
  unavailableReason?: string | null;
  tunnelUnavailable?: boolean;
}): TruthBannerState {
  const {
    evidenceSource,
    loading,
    hasSnapshot,
    stale,
    staleNote,
    unavailableReason,
    tunnelUnavailable,
  } = params;

  if (loading && !hasSnapshot) {
    return {
      tone: "neutral",
      badge: "CHECKING BACKEND",
      summary: "Querying backend capabilities and discovery availability...",
      detail: null,
    };
  }

  switch (evidenceSource) {
    case "demo":
      return {
        tone: "warn",
        badge: "DEMO DATA",
        summary:
          "Simulated telemetry only — does not reflect or modify real Windows network interfaces.",
        detail: staleNote ?? null,
      };
    case "simulated":
      return {
        tone: "warn",
        badge: stale ? "SIMULATED (STALE)" : "SIMULATED",
        summary: stale
          ? "Simulation telemetry is stale — awaiting update from multilinkd simulate."
          : "Simulation mode — uses an in-memory virtual adapter and changes nothing in Windows.",
        detail: staleNote ?? unavailableReason ?? null,
      };
    case "local":
      if (tunnelUnavailable) {
        return {
          tone: "warn",
          badge: "LOCAL (READ-ONLY)",
          summary:
            "Read-only Windows adapter discovery active (tunnel service unavailable) — host routing is untouched.",
          detail: staleNote ?? unavailableReason ?? null,
        };
      }
      return {
        tone: "warn",
        badge: stale ? "LOCAL (STALE)" : "LOCAL (SHARED UPLINK)",
        summary: stale
          ? "Local session telemetry is stale — awaiting update from Rust service."
          : "Connected to local M1/M3 host or loopback/WSL2 integration telemetry — not multi-ISP field bonding.",
        detail: staleNote ?? null,
      };
    case "field":
      return {
        tone: stale ? "warn" : "ok",
        badge: stale ? "LIVE FIELD (STALE)" : "LIVE FIELD",
        summary: stale
          ? "Field session connected, but telemetry sample is stale — awaiting update from Rust service."
          : "Connected to the Rust bonding backend — live multi-WAN session telemetry.",
        detail: staleNote ?? null,
      };
    case "unavailable":
    default:
      return {
        tone: "error",
        badge: "BACKEND UNAVAILABLE",
        summary:
          "Rust networking service is not connected — real adapter and tunnel controls are disabled.",
        detail: unavailableReason ?? staleNote ?? null,
      };
  }
}

export interface ContiguousSeriesSegments {
  polylines: string[];
  areaPolygons: string[];
  isolatedPoints: Array<{ x: number; y: number }>;
  hasAnyValue: boolean;
}

/**
 * Split a nullable numeric series into contiguous SVG polyline segments and
 * area polygons without interpolating across missing (`null`) intervals.
 */
export function extractContiguousSegments<T>(
  items: readonly T[],
  getValue: (item: T) => number | null | undefined,
  getX: (index: number) => number,
  getY: (value: number) => number,
  baselineY: number,
): ContiguousSeriesSegments {
  const polylines: string[] = [];
  const areaPolygons: string[] = [];
  const isolatedPoints: Array<{ x: number; y: number }> = [];
  let hasAnyValue = false;

  let run: Array<{ x: number; y: number }> = [];

  const flushRun = () => {
    if (run.length === 0) return;
    if (run.length === 1) {
      isolatedPoints.push(run[0]);
    } else {
      const pts = run.map((pt) => `${pt.x.toFixed(1)},${pt.y.toFixed(1)}`).join(" ");
      polylines.push(pts);
      const firstX = run[0].x.toFixed(1);
      const lastX = run[run.length - 1].x.toFixed(1);
      const base = baselineY.toFixed(1);
      areaPolygons.push(`${firstX},${base} ${pts} ${lastX},${base}`);
    }
    run = [];
  };

  items.forEach((item, index) => {
    const val = getValue(item);
    if (val === null || val === undefined || !Number.isFinite(val)) {
      flushRun();
      return;
    }
    hasAnyValue = true;
    run.push({ x: getX(index), y: getY(val) });
  });
  flushRun();

  return { polylines, areaPolygons, isolatedPoints, hasAnyValue };
}

/**
 * Compute chart Y-axis upper bound without crushing small packet-loss readings
 * (e.g. 0.1%–0.5%) against a 0–6% floor while keeping throughput/latency headroom.
 */
export function computeMetricCeiling(
  metric: "throughput_bps" | "latency_ms" | "loss_pct",
  peakObserved: number,
): number {
  const safePeak = Number.isFinite(peakObserved) ? Math.max(0, peakObserved) : 0;
  if (metric === "throughput_bps") {
    return Math.ceil(Math.max(10_000_000, safePeak) * 1.15);
  }
  if (metric === "latency_ms") {
    return Math.ceil(Math.max(40, safePeak) * 1.15);
  }
  return Math.min(100, Number((Math.max(1, safePeak) * 1.25).toFixed(1)));
}

/**
 * Apply an asynchronous `multilink://lifecycle` event to the active snapshot.
 * Disconnected/unavailable transitions clear session throughput to `null` rather
 * than leaving stale active speeds visible.
 */
export function applyLifecycleEvent(
  snapshot: DashboardSnapshot,
  event: LifecycleEvent,
): DashboardSnapshot {
  const inactive = event.lifecycle === "disconnected" || event.lifecycle === "unavailable";
  const paths: DashboardSnapshot["paths"] = inactive
    ? snapshot.paths.map((path) => ({
        ...path,
        bonding_state: path.bonding_state === "excluded" ? "excluded" : path.backup ? "backup" : "standby",
        weight_share_pct: null,
        download_bps: null,
        upload_bps: null,
        srtt_ms: null,
        min_rtt_ms: null,
        queue_delay_ms: null,
        loss_pct: null,
        inflight_bytes: null,
        inflight_cap_bytes: null,
        observed_endpoint: null,
      }))
    : snapshot.paths;
  return {
    ...snapshot,
    evidence_source:
      event.lifecycle === "unavailable" ? "unavailable" : snapshot.evidence_source,
    freshness: {
      ...snapshot.freshness,
      captured_at_utc: event.timestamp_utc,
      instance_id: event.instance_id ?? snapshot.freshness.instance_id,
      sequence: event.sequence ?? snapshot.freshness.sequence,
    },
    connection: {
      ...snapshot.connection,
      lifecycle: event.lifecycle,
      session_id: inactive ? null : snapshot.connection.session_id,
      connected_since_utc: inactive ? null : snapshot.connection.connected_since_utc,
      uptime_seconds: inactive ? null : snapshot.connection.uptime_seconds,
      last_error:
        event.lifecycle === "error" && event.reason
          ? {
              code: snapshot.connection.last_error?.code ?? "INTERNAL_ERROR",
              message: event.reason,
              action_hint:
                snapshot.connection.last_error?.action_hint ??
                "Inspect Diagnostics logs for details.",
              retryable: true,
            }
          : event.lifecycle === "connected"
            ? null
            : snapshot.connection.last_error,
    },
    server: inactive
      ? {
          ...snapshot.server,
          status: event.lifecycle === "unavailable" ? "unknown" : "standby",
          rtt_ms: null,
          effective_inner_mtu: null,
        }
      : snapshot.server,
    aggregate: inactive
      ? {
          ...snapshot.aggregate,
          download_bps: null,
          upload_bps: null,
          combined_bps: null,
          active_paths: 0,
          standby_paths: paths.filter((p) => p.bonding_state === "standby" || p.bonding_state === "backup").length,
          total_rx_bytes: null,
          total_tx_bytes: null,
          protocol_overhead_ppm: null,
          wire_overhead_ppm: null,
          overhead_note: null,
          reorder: null,
          transport: null,
        }
      : snapshot.aggregate,
    paths,
  };
}

/**
 * Append a redacted `multilink://log` event to the bounded snapshot event list.
 */
export function appendDiagnosticLog(
  snapshot: DashboardSnapshot,
  event: DiagnosticEvent,
  maxEvents = 120,
): DashboardSnapshot {
  const deduped = snapshot.events.filter((existing) => existing.id !== event.id);
  return {
    ...snapshot,
    events: [event, ...deduped].slice(0, maxEvents),
  };
}

/**
 * Merge asynchronously pushed `multilink://log` entries with an incoming snapshot
 * so periodic snapshot refreshes do not erase streamed diagnostic logs.
 */
export function mergeDiagnosticLogs(
  snapshot: DashboardSnapshot,
  pushedEvents: readonly DiagnosticEvent[],
  maxEvents = 120,
): DashboardSnapshot {
  if (pushedEvents.length === 0) {
    return snapshot;
  }
  const seen = new Set<string>();
  const merged: DiagnosticEvent[] = [];
  for (const evt of pushedEvents) {
    if (!seen.has(evt.id)) {
      seen.add(evt.id);
      merged.push(evt);
    }
  }
  for (const evt of snapshot.events) {
    if (!seen.has(evt.id)) {
      seen.add(evt.id);
      merged.push(evt);
    }
  }
  return {
    ...snapshot,
    events: merged.slice(0, maxEvents),
  };
}

export interface SecurityPostureItem {
  id: string;
  label: string;
  status: string;
  detail: string;
  tone: "ok" | "warn" | "neutral" | "error";
}

/**
 * Honest capability and security posture items grounded in backend capabilities
 * and verified M2/M3 architecture decisions.
 */
export function getSecurityPostureItems(
  snapshot: DashboardSnapshot | null,
  capabilities: BackendCapabilities | null,
): SecurityPostureItem[] {
  const src = snapshot?.evidence_source ?? capabilities?.evidence_source ?? "unavailable";
  const features = capabilities?.features;
  const isLiveControl = Boolean(features?.tunnel_control) && src !== "demo" && src !== "unavailable";

  return [
    {
      id: "noise-suite",
      label: "Handshake & Noise Cipher Suite",
      status: "Verified Vector (ADR-0043)",
      detail:
        "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s verified against published vector; independent MultiLink peer interop still pending.",
      tone: "ok",
    },
    {
      id: "zeroize-boundary",
      label: "Secret Zeroization Boundary",
      status: "Partial (ADR-0040)",
      detail:
        "PrivateKey and Psk wrapper types zeroize on drop via zeroize; snow 0.10.3 internal cipher/handshake state is NOT wiped on drop.",
      tone: "warn",
    },
    {
      id: "overhead-policy",
      label: "Tunnel Overhead Accounting",
      status: "ADR-0042 Dual-Ratio",
      detail:
        "50 B protocol framing (3.45% at 1400 B MTU) meets NFR-003 <=5%; outer IPv4+UDP wire overhead (5.28%) is reported separately.",
      tone: "ok",
    },
    {
      id: "m3-engine",
      label: "UDP Session & Service Pipe (M3/M4)",
      status: isLiveControl ? `Active (${src})` : "Service Stopped",
      detail: isLiveControl
        ? "Connected to multilink-control named pipe (Status, Plan, Connect, Disconnect); server/key/path configuration stays managed in client.toml."
        : "Tauri IPC and multilink-control named pipe client are wired; start the Windows service or run with --simulation to connect.",
      tone: isLiveControl ? "ok" : "warn",
    },
    {
      id: "m4-wintun-leak",
      label: "Wintun Routes, DNS & IPv6 Block (M4 / G3)",
      status: features?.wintun_routing ? "Enabled via Service" : "Pending G3 Approval",
      detail:
        "v1 carries IPv4 inner traffic with explicit IPv6/DNS leak controls requiring privileged M4 service & packet-capture verification.",
      tone: features?.wintun_routing ? "ok" : "warn",
    },
    {
      id: "dpapi-secrets",
      label: "At-Rest Secret Protection (DPAPI)",
      status: features?.secret_storage ? "Enabled in Service" : "Unavailable in UI",
      detail:
        "Private keys and 32-byte PSKs never cross unprivileged Tauri IPC; production writes stay isolated in the privileged service.",
      tone: features?.secret_storage ? "ok" : "neutral",
    },
  ];
}
