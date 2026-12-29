import { memo, useMemo, useState } from "react";
import type { BondedPathView, TimeSeriesSample } from "@/contracts/backend";
import { formatLatencyMs, formatMbps, formatPercent } from "@/lib/format";

const SERIES_COLORS = [
  "#2f81f7",
  "#2ea043",
  "#d29922",
  "#a371f7",
  "#3fb950",
  "#f0883e",
  "#79c0ff",
  "#ff7b72",
];

export const PathContributionBar = memo(function PathContributionBar({
  paths,
  combinedBps,
}: {
  paths: BondedPathView[];
  combinedBps: number | null;
}) {
  const active = useMemo(
    () =>
      paths.filter(
        (p) =>
          (p.bonding_state === "ready" || p.bonding_state === "degraded") &&
          ((p.download_bps ?? 0) + (p.upload_bps ?? 0)) > 0,
      ),
    [paths],
  );

  if (active.length === 0 || !combinedBps || combinedBps <= 0) {
    return (
      <div className="space-y-2">
        <div
          className="h-3 w-full rounded bg-[var(--bg-recessed)] border border-[var(--border-subtle)]"
          aria-label="No active path throughput contribution"
        />
        <p className="text-xs text-[var(--text-muted)]">
          No paths are carrying active traffic right now.
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-3">
      <div
        className="flex h-3 w-full overflow-hidden rounded bg-[var(--bg-recessed)] border border-[var(--border-subtle)]"
        role="img"
        aria-label="Proportional throughput contribution per active network path"
      >
        {active.map((path, index) => {
          const total = (path.download_bps ?? 0) + (path.upload_bps ?? 0);
          const pct = Math.max(2, Math.round((total / combinedBps) * 100));
          const color = SERIES_COLORS[index % SERIES_COLORS.length];
          return (
            <div
              key={path.adapter_luid}
              style={{ width: `${pct}%`, backgroundColor: color }}
              className="h-full border-r border-[var(--bg-surface)] last:border-r-0 transition-all duration-300"
              title={`${path.name}: ${formatMbps(total)} (${pct}%)`}
            />
          );
        })}
      </div>

      <div className="grid grid-cols-1 gap-1.5 sm:grid-cols-2">
        {active.map((path, index) => {
          const total = (path.download_bps ?? 0) + (path.upload_bps ?? 0);
          const pct = path.weight_share_pct ?? Math.round((total / combinedBps) * 100);
          const color = SERIES_COLORS[index % SERIES_COLORS.length];
          return (
            <div
              key={path.adapter_luid}
              className="flex items-center justify-between gap-2 rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2.5 py-1.5 text-xs"
            >
              <span className="flex items-center gap-2 truncate font-medium text-[var(--text-primary)]">
                <span
                  className="h-2.5 w-2.5 shrink-0 rounded-xs"
                  style={{ backgroundColor: color }}
                />
                <span className="truncate">{path.name}</span>
              </span>
              <span className="tabular-nums text-[var(--text-secondary)] shrink-0">
                {formatMbps(total)} ({pct}%)
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
});

export const AggregateBandwidthChart = memo(function AggregateBandwidthChart({
  samples,
}: {
  samples: TimeSeriesSample[];
}) {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);
  const width = 640;
  const height = 190;
  const padL = 52;
  const padR = 14;
  const padT = 14;
  const padB = 26;
  const innerW = width - padL - padR;
  const innerH = height - padT - padB;

  const maxBps = useMemo(() => {
    let peak = 10_000_000;
    for (const s of samples) {
      peak = Math.max(peak, s.aggregate_download_bps, s.aggregate_upload_bps);
    }
    return Math.ceil(peak * 1.15);
  }, [samples]);

  if (samples.length < 2) {
    return (
      <div className="flex h-[190px] items-center justify-center rounded border border-dashed border-[var(--border-subtle)] text-xs text-[var(--text-muted)]">
        No bandwidth time-series samples available.
      </div>
    );
  }

  const xFor = (i: number) => padL + (i / (samples.length - 1)) * innerW;
  const yFor = (bps: number) => padT + innerH - (bps / maxBps) * innerH;

  const dlPoints = samples.map((s, i) => `${xFor(i).toFixed(1)},${yFor(s.aggregate_download_bps).toFixed(1)}`);
  const ulPoints = samples.map((s, i) => `${xFor(i).toFixed(1)},${yFor(s.aggregate_upload_bps).toFixed(1)}`);
  const dlArea = `${padL},${padT + innerH} ${dlPoints.join(" ")} ${xFor(samples.length - 1).toFixed(1)},${padT + innerH}`;

  const activeSample = hoverIdx !== null ? samples[hoverIdx] : samples[samples.length - 1];

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-4">
          <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
            <span className="h-2 w-3 rounded-xs bg-[#2f81f7]" />
            Download:{" "}
            <strong className="tabular-nums text-[var(--text-primary)]">
              {formatMbps(activeSample.aggregate_download_bps)}
            </strong>
          </span>
          <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
            <span className="h-2 w-3 rounded-xs bg-[#2ea043]" />
            Upload:{" "}
            <strong className="tabular-nums text-[var(--text-primary)]">
              {formatMbps(activeSample.aggregate_upload_bps)}
            </strong>
          </span>
        </div>
        <span className="tabular-nums text-[var(--text-muted)]">
          t = {activeSample.offset_s}s
        </span>
      </div>

      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="w-full h-auto select-none"
        role="img"
        aria-label="Aggregate download and upload bandwidth history"
        onMouseLeave={() => setHoverIdx(null)}
      >
        {[0, 0.25, 0.5, 0.75, 1].map((frac) => {
          const y = padT + innerH * (1 - frac);
          const label = `${((maxBps * frac) / 1_000_000).toFixed(0)}M`;
          return (
            <g key={frac}>
              <line
                x1={padL}
                y1={y}
                x2={width - padR}
                y2={y}
                stroke="var(--border-subtle)"
                strokeDasharray={frac === 0 ? undefined : "3 3"}
              />
              <text
                x={padL - 8}
                y={y + 3}
                textAnchor="end"
                fill="var(--text-muted)"
                fontSize="10"
                className="tabular-nums"
              >
                {label}
              </text>
            </g>
          );
        })}

        <polygon points={dlArea} fill="rgba(47, 129, 247, 0.14)" />
        <polyline
          fill="none"
          stroke="#2f81f7"
          strokeWidth="2"
          points={dlPoints.join(" ")}
        />
        <polyline
          fill="none"
          stroke="#2ea043"
          strokeWidth="1.75"
          points={ulPoints.join(" ")}
        />

        {hoverIdx !== null ? (
          <line
            x1={xFor(hoverIdx)}
            y1={padT}
            x2={xFor(hoverIdx)}
            y2={padT + innerH}
            stroke="var(--border-strong)"
            strokeWidth="1"
          />
        ) : null}

        {samples.map((s, i) => (
          <g key={s.offset_s}>
            <rect
              x={xFor(i) - innerW / samples.length / 2}
              y={padT}
              width={innerW / samples.length}
              height={innerH}
              fill="transparent"
              onMouseEnter={() => setHoverIdx(i)}
            />
            {(i % 7 === 0 && i < samples.length - 3) || i === samples.length - 1 ? (
              <text
                x={xFor(i)}
                y={height - 6}
                textAnchor="middle"
                fill="var(--text-muted)"
                fontSize="10"
                className="tabular-nums"
              >
                {s.offset_s === 0 ? "now" : `${s.offset_s}s`}
              </text>
            ) : null}
          </g>
        ))}
      </svg>
    </div>
  );
});

export const PerPathMetricChart = memo(function PerPathMetricChart({
  samples,
  pathLabels,
  metric,
  thresholdPct,
}: {
  samples: TimeSeriesSample[];
  pathLabels: Record<string, { name: string }>;
  metric: "throughput_bps" | "latency_ms" | "loss_pct";
  thresholdPct?: number;
}) {
  const pathKeys = useMemo(() => Object.keys(pathLabels), [pathLabels]);
  const width = 640;
  const height = 180;
  const padL = 52;
  const padR = 14;
  const padT = 14;
  const padB = 26;
  const innerW = width - padL - padR;
  const innerH = height - padT - padB;

  const maxVal = useMemo(() => {
    let peak = metric === "throughput_bps" ? 10_000_000 : metric === "latency_ms" ? 40 : 5;
    for (const sample of samples) {
      for (const key of pathKeys) {
        const val = sample.per_path[key]?.[metric];
        if (val !== null && val !== undefined) {
          peak = Math.max(peak, val);
        }
      }
    }
    return metric === "loss_pct" ? Math.min(100, Math.ceil(peak * 1.15)) : Math.ceil(peak * 1.15);
  }, [samples, pathKeys, metric]);

  if (samples.length < 2 || pathKeys.length === 0) {
    return (
      <div className="flex h-[180px] items-center justify-center rounded border border-dashed border-[var(--border-subtle)] text-xs text-[var(--text-muted)]">
        No per-path samples available.
      </div>
    );
  }

  const xFor = (i: number) => padL + (i / (samples.length - 1)) * innerW;
  const yFor = (val: number) => padT + innerH - Math.min(1, val / maxVal) * innerH;

  const formatTick = (val: number) => {
    if (metric === "throughput_bps") return `${(val / 1_000_000).toFixed(0)}M`;
    if (metric === "latency_ms") return `${val.toFixed(0)}ms`;
    return `${val.toFixed(1)}%`;
  };

  const latest = samples[samples.length - 1];

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3 text-xs">
        {pathKeys.map((key, idx) => {
          const val = latest.per_path[key]?.[metric];
          const formatted =
            metric === "throughput_bps"
              ? formatMbps(val)
              : metric === "latency_ms"
                ? formatLatencyMs(val)
                : formatPercent(val);
          return (
            <span key={key} className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
              <span
                className="h-2.5 w-2.5 rounded-xs"
                style={{ backgroundColor: SERIES_COLORS[idx % SERIES_COLORS.length] }}
              />
              <span>{pathLabels[key].name}:</span>
              <strong className="tabular-nums text-[var(--text-primary)]">{formatted}</strong>
            </span>
          );
        })}
      </div>

      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="w-full h-auto select-none"
        role="img"
        aria-label={`Per-path ${metric} chart`}
      >
        {[0, 0.5, 1].map((frac) => {
          const y = padT + innerH * (1 - frac);
          return (
            <g key={frac}>
              <line
                x1={padL}
                y1={y}
                x2={width - padR}
                y2={y}
                stroke="var(--border-subtle)"
                strokeDasharray={frac === 0 ? undefined : "3 3"}
              />
              <text
                x={padL - 8}
                y={y + 3}
                textAnchor="end"
                fill="var(--text-muted)"
                fontSize="10"
                className="tabular-nums"
              >
                {formatTick(maxVal * frac)}
              </text>
            </g>
          );
        })}

        {thresholdPct !== undefined && thresholdPct <= maxVal ? (
          <g>
            <line
              x1={padL}
              y1={yFor(thresholdPct)}
              x2={width - padR}
              y2={yFor(thresholdPct)}
              stroke="var(--status-warn)"
              strokeDasharray="4 4"
            />
            <text
              x={width - padR}
              y={yFor(thresholdPct) - 4}
              textAnchor="end"
              fill="var(--status-warn)"
              fontSize="10"
            >
              Degraded threshold ({thresholdPct}%)
            </text>
          </g>
        ) : null}

        {pathKeys.map((key, idx) => {
          const color = SERIES_COLORS[idx % SERIES_COLORS.length];
          const segments: string[] = [];
          let current = "";
          samples.forEach((sample, i) => {
            const v = sample.per_path[key]?.[metric];
            if (v === null || v === undefined) {
              if (current) {
                segments.push(current);
                current = "";
              }
            } else {
              const pt = `${xFor(i).toFixed(1)},${yFor(v).toFixed(1)}`;
              current = current ? `${current} ${pt}` : pt;
            }
          });
          if (current) segments.push(current);
          return segments.map((pts, segIdx) => (
            <polyline
              key={`${key}-${segIdx}`}
              fill="none"
              stroke={color}
              strokeWidth="1.75"
              points={pts}
            />
          ));
        })}

        {samples.map((s, i) =>
          (i % 7 === 0 && i < samples.length - 3) || i === samples.length - 1 ? (
            <text
              key={s.offset_s}
              x={xFor(i)}
              y={height - 6}
              textAnchor="middle"
              fill="var(--text-muted)"
              fontSize="10"
              className="tabular-nums"
            >
              {s.offset_s === 0 ? "now" : `${s.offset_s}s`}
            </text>
          ) : null,
        )}
      </svg>
    </div>
  );
});

export const AvailabilityTimeline = memo(function AvailabilityTimeline({
  samples,
  pathLabels,
}: {
  samples: TimeSeriesSample[];
  pathLabels: Record<string, { name: string }>;
}) {
  const keys = Object.keys(pathLabels);
  if (keys.length === 0 || samples.length === 0) {
    return (
      <div className="rounded border border-dashed border-[var(--border-subtle)] p-4 text-xs text-[var(--text-muted)]">
        No availability history recorded.
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      {keys.map((key) => {
        const readyCount = samples.filter((s) => s.per_path[key]?.state === "ready").length;
        const pct = Math.round((readyCount / samples.length) * 100);
        return (
          <div key={key} className="space-y-1">
            <div className="flex items-center justify-between text-xs">
              <span className="font-medium text-[var(--text-primary)]">
                {pathLabels[key].name}
              </span>
              <span className="tabular-nums text-[var(--text-secondary)]">
                {pct}% Ready
              </span>
            </div>
            <div
              className="grid gap-0.5"
              style={{ gridTemplateColumns: `repeat(${samples.length}, minmax(0, 1fr))` }}
              aria-label={`${pathLabels[key].name} availability timeline`}
            >
              {samples.map((sample) => {
                const state = sample.per_path[key]?.state ?? "standby";
                const bg =
                  state === "ready"
                    ? "bg-[var(--status-ok)]"
                    : state === "degraded" || state === "suspect"
                      ? "bg-[var(--status-warn)]"
                      : state === "dead"
                        ? "bg-[var(--status-error)]"
                        : state === "backup"
                          ? "bg-[var(--accent-primary)]"
                          : "bg-[var(--border-subtle)]";
                return (
                  <div
                    key={sample.offset_s}
                    className={`h-3 rounded-[2px] ${bg}`}
                    title={`${pathLabels[key].name} at ${sample.offset_s}s: ${state}`}
                  />
                );
              })}
            </div>
          </div>
        );
      })}
    </div>
  );
});
