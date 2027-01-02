import { memo, type KeyboardEvent, useId, useMemo, useState } from "react";
import type { BondedPathView, TimeSeriesSample } from "@/contracts/backend";
import { formatLatencyMs, formatMbps, formatPercent } from "@/lib/format";
import { computeMetricCeiling, extractContiguousSegments } from "@/lib/telemetry";

const SERIES_COLORS = [
  "#3b82f6",
  "#22c55e",
  "#eab308",
  "#a855f7",
  "#06b6d4",
  "#f97316",
  "#60a5fa",
  "#f43f5e",
];

const timeLabel = (offsetS: number) =>
  offsetS === 0 ? "Now" : `${Math.abs(offsetS)} seconds ago`;

/**
 * Selects one sample by mouse or arrow keys. Without a selection the newest sample is read.
 * Spread `sliderProps` on the chart so a screen reader can step through the values.
 */
function useSampleCursor(
  samples: TimeSeriesSample[],
  label: string,
  describe: (sample: TimeSeriesSample) => string,
) {
  const [picked, setPicked] = useState<number | null>(null);
  const last = samples.length - 1;
  // A shorter window can leave the picked index past the end.
  const cursor = picked !== null && picked <= last ? picked : null;
  const index = cursor ?? last;
  const sample = samples[index];

  const onKeyDown = (event: KeyboardEvent) => {
    const next = {
      ArrowLeft: index - 1,
      ArrowDown: index - 1,
      ArrowRight: index + 1,
      ArrowUp: index + 1,
      Home: 0,
      End: last,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    setPicked(next >= last ? null : Math.max(0, next));
  };

  return {
    cursor,
    sample,
    setCursor: setPicked,
    sliderProps: {
      role: "slider",
      tabIndex: 0,
      "aria-label": label,
      "aria-valuemin": 0,
      "aria-valuemax": last,
      "aria-valuenow": index,
      "aria-valuetext": sample ? `${timeLabel(sample.offset_s)}: ${describe(sample)}` : undefined,
      onKeyDown,
      onBlur: () => setPicked(null),
      onMouseLeave: () => setPicked(null),
    },
  };
}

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
          (p.download_bps ?? 0) + (p.upload_bps ?? 0) > 0,
      ),
    [paths],
  );

  const hasAnyMeasuredRate = useMemo(
    () => paths.some((p) => p.download_bps !== null || p.upload_bps !== null),
    [paths],
  );

  const uploadOnlyMode = useMemo(
    () =>
      active.length > 0 &&
      active.every((p) => p.download_bps === null && p.upload_bps !== null),
    [active],
  );

  const totalPerPathUploadBps = useMemo(
    () => active.reduce((sum, p) => sum + (p.upload_bps ?? 0), 0),
    [active],
  );

  const denominatorBps = uploadOnlyMode ? totalPerPathUploadBps : combinedBps;

  if (active.length === 0 || denominatorBps === null || denominatorBps <= 0) {
    const missingPerPathRx =
      hasAnyMeasuredRate &&
      combinedBps !== null &&
      combinedBps > 0 &&
      paths.some((p) => p.download_bps === null);
    return (
      <div className="space-y-2">
        <div
          className="h-2.5 w-full rounded-full bg-[var(--bg-recessed)] border border-[var(--border-subtle)]"
          aria-hidden="true"
        />
        <p className="text-xs text-[var(--text-muted)]">
          {combinedBps === null || !hasAnyMeasuredRate
            ? "Throughput telemetry unmeasured — connect an active session to measure path share."
            : missingPerPathRx
              ? "Per-path upload idle (0 bps); per-path download is unavailable over service IPC."
              : "Active paths are currently idle (0 bps measured)."}
        </p>
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      <div
        className="flex h-2.5 w-full overflow-hidden rounded-full bg-[var(--bg-recessed)] border border-[var(--border-subtle)]"
        role="img"
        aria-label={
          uploadOnlyMode
            ? "Proportional upload contribution per active network path (per-path RX unavailable)"
            : "Proportional throughput contribution per active network path"
        }
      >
        {active.map((path, index) => {
          const total = (path.download_bps ?? 0) + (path.upload_bps ?? 0);
          const pct = Math.max(2, Math.round((total / denominatorBps) * 100));
          const color = SERIES_COLORS[index % SERIES_COLORS.length];
          return (
            <div
              key={path.adapter_luid}
              style={{ width: `${pct}%`, backgroundColor: color }}
              className="h-full border-r border-[var(--bg-surface)] last:border-r-0 transition-all duration-300"
              title={`${path.name}: ${formatMbps(total)}${uploadOnlyMode ? " UL" : ""} (${pct}%)`}
            />
          );
        })}
      </div>

      <div className="flex flex-wrap gap-2">
        {active.map((path, index) => {
          const total = (path.download_bps ?? 0) + (path.upload_bps ?? 0);
          const pathUploadOnly = path.download_bps === null && path.upload_bps !== null;
          const pct = path.weight_share_pct ?? Math.round((total / denominatorBps) * 100);
          const color = SERIES_COLORS[index % SERIES_COLORS.length];
          return (
            <div
              key={path.adapter_luid}
              className="inline-flex min-w-0 flex-1 basis-[220px] items-center justify-between gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2.5 py-1.5 text-xs"
            >
              <span className="flex items-center gap-1.5 font-medium text-[var(--text-primary)] truncate">
                <span
                  className="h-2 w-2 shrink-0 rounded-full"
                  style={{ backgroundColor: color }}
                />
                <span className="truncate">{path.name}</span>
              </span>
              <span className="tabular-nums text-[var(--text-secondary)] shrink-0">
                {formatMbps(total)}
                {pathUploadOnly ? " UL" : ""} ({pct}%)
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
  const gradId = useId().replace(/:/g, "");
  const {
    cursor: hoverIdx,
    setCursor: setHoverIdx,
    sample: activeSample,
    sliderProps,
  } = useSampleCursor(
    samples,
    "Aggregate download and upload bandwidth history",
    (s) =>
      `download ${formatMbps(s.aggregate_download_bps)}, upload ${formatMbps(s.aggregate_upload_bps)}`,
  );
  const width = 640;
  const height = 166;
  const padL = 50;
  const padR = 14;
  const padT = 12;
  const padB = 24;
  const innerW = width - padL - padR;
  const innerH = height - padT - padB;

  const { maxBps, dlSegments, ulSegments } = useMemo(() => {
    let peak = 10_000_000;
    for (const s of samples) {
      if (s.aggregate_download_bps !== null && Number.isFinite(s.aggregate_download_bps)) {
        peak = Math.max(peak, s.aggregate_download_bps);
      }
      if (s.aggregate_upload_bps !== null && Number.isFinite(s.aggregate_upload_bps)) {
        peak = Math.max(peak, s.aggregate_upload_bps);
      }
    }
    const ceiling = Math.ceil(peak * 1.15);
    const xFor = (i: number) =>
      samples.length <= 1 ? padL : padL + (i / (samples.length - 1)) * innerW;
    const yFor = (bps: number) => padT + innerH - Math.min(1, Math.max(0, bps / ceiling)) * innerH;
    const base = padT + innerH;

    return {
      maxBps: ceiling,
      dlSegments: extractContiguousSegments(
        samples,
        (s) => s.aggregate_download_bps,
        xFor,
        yFor,
        base,
      ),
      ulSegments: extractContiguousSegments(
        samples,
        (s) => s.aggregate_upload_bps,
        xFor,
        yFor,
        base,
      ),
    };
  }, [samples, innerW, innerH]);

  if (samples.length < 2 || (!dlSegments.hasAnyValue && !ulSegments.hasAnyValue)) {
    return (
      <div
        className="flex h-[166px] items-center justify-center rounded-lg border border-dashed border-[var(--border-subtle)] px-4 text-center text-xs text-[var(--text-muted)]"
        data-testid="aggregate-chart-empty"
      >
        {samples.length === 1
          ? "1 sample recorded — waiting for at least 2 time-series samples to render bandwidth history."
          : "No measured aggregate bandwidth samples in this window — missing telemetry is omitted rather than plotted as zero."}
      </div>
    );
  }

  const xFor = (i: number) => padL + (i / (samples.length - 1)) * innerW;
  const yFor = (bps: number) =>
    padT + innerH - Math.min(1, Math.max(0, bps / maxBps)) * innerH;

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
          <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
            <span className="h-2 w-2 rounded-full bg-[#3b82f6]" />
            Download:{" "}
            <strong className="tabular-nums text-[var(--text-primary)]">
              {formatMbps(activeSample.aggregate_download_bps)}
            </strong>
          </span>
          <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
            <span className="h-2 w-2 rounded-full bg-[#22c55e]" />
            Upload:{" "}
            <strong className="tabular-nums text-[var(--text-primary)]">
              {formatMbps(activeSample.aggregate_upload_bps)}
            </strong>
          </span>
        </div>
        <span className="rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-1.5 py-0.5 font-mono text-[11px] tabular-nums text-[var(--text-muted)]">
          t = {activeSample.offset_s}s
        </span>
      </div>

      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="w-full h-auto select-none"
        {...sliderProps}
      >
        <defs>
          <linearGradient id={`dl-grad-${gradId}`} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#3b82f6" stopOpacity="0.22" />
            <stop offset="100%" stopColor="#3b82f6" stopOpacity="0.01" />
          </linearGradient>
        </defs>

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

        {dlSegments.areaPolygons.map((pts, idx) => (
          <polygon key={`dl-area-${idx}`} points={pts} fill={`url(#dl-grad-${gradId})`} />
        ))}
        {dlSegments.polylines.map((pts, idx) => (
          <polyline
            key={`dl-line-${idx}`}
            fill="none"
            stroke="#3b82f6"
            strokeWidth="2"
            strokeLinejoin="round"
            strokeLinecap="round"
            points={pts}
          />
        ))}
        {dlSegments.isolatedPoints.map((pt, idx) => (
          <circle key={`dl-pt-${idx}`} cx={pt.x} cy={pt.y} r="3" fill="#3b82f6" />
        ))}

        {ulSegments.polylines.map((pts, idx) => (
          <polyline
            key={`ul-line-${idx}`}
            fill="none"
            stroke="#22c55e"
            strokeWidth="1.75"
            strokeLinejoin="round"
            strokeLinecap="round"
            points={pts}
          />
        ))}
        {ulSegments.isolatedPoints.map((pt, idx) => (
          <circle key={`ul-pt-${idx}`} cx={pt.x} cy={pt.y} r="2.75" fill="#22c55e" />
        ))}

        {hoverIdx !== null ? (
          <g>
            <line
              x1={xFor(hoverIdx)}
              y1={padT}
              x2={xFor(hoverIdx)}
              y2={padT + innerH}
              stroke="var(--border-strong)"
              strokeDasharray="2 2"
              strokeWidth="1"
            />
            {activeSample.aggregate_download_bps !== null ? (
              <circle
                cx={xFor(hoverIdx)}
                cy={yFor(activeSample.aggregate_download_bps)}
                r="3.5"
                fill="#3b82f6"
                stroke="var(--bg-surface)"
                strokeWidth="1.5"
              />
            ) : null}
            {activeSample.aggregate_upload_bps !== null ? (
              <circle
                cx={xFor(hoverIdx)}
                cy={yFor(activeSample.aggregate_upload_bps)}
                r="3"
                fill="#22c55e"
                stroke="var(--bg-surface)"
                strokeWidth="1.5"
              />
            ) : null}
          </g>
        ) : null}

        {samples.map((s, i) => (
          <g key={`${s.timestamp_utc}-${i}`}>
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

const METRIC_NAMES = {
  throughput_bps: "throughput",
  latency_ms: "latency",
  loss_pct: "packet loss",
} as const;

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
  const formatValue = (val: number | null | undefined) =>
    metric === "throughput_bps"
      ? formatMbps(val)
      : metric === "latency_ms"
        ? formatLatencyMs(val)
        : formatPercent(val);
  const { cursor, setCursor, sample: activeSample, sliderProps } = useSampleCursor(
    samples,
    `Per-path ${METRIC_NAMES[metric]} history`,
    (s) =>
      pathKeys
        .map((key) => `${pathLabels[key].name} ${formatValue(s.per_path[key]?.[metric])}`)
        .join(", "),
  );
  const width = 640;
  const height = 160;
  const padL = 50;
  const padR = 14;
  const padT = 12;
  const padB = 24;
  const innerW = width - padL - padR;
  const innerH = height - padT - padB;

  const { maxVal, perPathSegments, hasAnyValue } = useMemo(() => {
    let peak = 0;
    for (const sample of samples) {
      for (const key of pathKeys) {
        const val = sample.per_path[key]?.[metric];
        if (val !== null && val !== undefined && Number.isFinite(val)) {
          peak = Math.max(peak, val);
        }
      }
    }
    const ceiling = computeMetricCeiling(metric, peak);
    const xFor = (i: number) =>
      samples.length <= 1 ? padL : padL + (i / (samples.length - 1)) * innerW;
    const yFor = (val: number) =>
      padT + innerH - Math.min(1, Math.max(0, val / ceiling)) * innerH;
    const base = padT + innerH;

    let any = false;
    const segmentsByKey = pathKeys.map((key) => {
      const segs = extractContiguousSegments(
        samples,
        (s) => s.per_path[key]?.[metric],
        xFor,
        yFor,
        base,
      );
      if (segs.hasAnyValue) any = true;
      return { key, segs };
    });

    return {
      maxVal: ceiling,
      perPathSegments: segmentsByKey,
      hasAnyValue: any,
    };
  }, [samples, pathKeys, metric, innerW, innerH]);

  if (samples.length < 2 || pathKeys.length === 0 || !hasAnyValue) {
    return (
      <div
        className="flex h-[160px] items-center justify-center rounded-lg border border-dashed border-[var(--border-subtle)] px-4 text-center text-xs text-[var(--text-muted)]"
        data-testid={`per-path-chart-empty-${metric}`}
      >
        No measured {metric.replace("_", " ")} samples recorded in this window — gaps are never interpolated as zero.
      </div>
    );
  }

  const xFor = (i: number) => padL + (i / (samples.length - 1)) * innerW;
  const yFor = (val: number) =>
    padT + innerH - Math.min(1, Math.max(0, val / maxVal)) * innerH;

  const formatTick = (val: number) => {
    if (metric === "throughput_bps") return `${(val / 1_000_000).toFixed(0)}M`;
    if (metric === "latency_ms") return `${val.toFixed(0)}ms`;
    return `${val.toFixed(1)}%`;
  };

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
          {pathKeys.map((key, idx) => {
            const formatted = formatValue(activeSample.per_path[key]?.[metric]);
            return (
              <span key={key} className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
                <span
                  className="h-2 w-2 rounded-full"
                  style={{ backgroundColor: SERIES_COLORS[idx % SERIES_COLORS.length] }}
                />
                <span>{pathLabels[key].name}:</span>
                <strong className="tabular-nums text-[var(--text-primary)]">{formatted}</strong>
              </span>
            );
          })}
        </div>
        {cursor !== null ? (
          <span className="rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-1.5 py-0.5 font-mono text-[11px] tabular-nums text-[var(--text-muted)]">
            t = {activeSample.offset_s}s
          </span>
        ) : null}
      </div>

      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="w-full h-auto select-none"
        {...sliderProps}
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

        {perPathSegments.map(({ key, segs }, idx) => {
          const color = SERIES_COLORS[idx % SERIES_COLORS.length];
          return (
            <g key={key}>
              {segs.polylines.map((pts, segIdx) => (
                <polyline
                  key={`${key}-${segIdx}`}
                  fill="none"
                  stroke={color}
                  strokeWidth="1.75"
                  strokeLinejoin="round"
                  strokeLinecap="round"
                  points={pts}
                />
              ))}
              {segs.isolatedPoints.map((pt, ptIdx) => (
                <circle
                  key={`${key}-pt-${ptIdx}`}
                  cx={pt.x}
                  cy={pt.y}
                  r="2.75"
                  fill={color}
                />
              ))}
            </g>
          );
        })}

        {cursor !== null ? (
          <g>
            <line
              x1={xFor(cursor)}
              y1={padT}
              x2={xFor(cursor)}
              y2={padT + innerH}
              stroke="var(--border-strong)"
              strokeDasharray="2 2"
            />
            {pathKeys.map((key, idx) => {
              const val = activeSample.per_path[key]?.[metric];
              if (val === null || val === undefined || !Number.isFinite(val)) return null;
              return (
                <circle
                  key={`cur-${key}`}
                  cx={xFor(cursor)}
                  cy={yFor(val)}
                  r="3"
                  fill={SERIES_COLORS[idx % SERIES_COLORS.length]}
                  stroke="var(--bg-surface)"
                  strokeWidth="1.5"
                />
              );
            })}
          </g>
        ) : null}

        {samples.map((s, i) => (
          <rect
            key={`hit-${s.timestamp_utc}-${i}`}
            x={xFor(i) - innerW / samples.length / 2}
            y={padT}
            width={innerW / samples.length}
            height={innerH}
            fill="transparent"
            onMouseEnter={() => setCursor(i)}
          />
        ))}

        {samples.map((s, i) =>
          (i % 7 === 0 && i < samples.length - 3) || i === samples.length - 1 ? (
            <text
              key={`tick-${s.timestamp_utc}-${i}`}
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
      <div className="rounded-lg border border-dashed border-[var(--border-subtle)] p-4 text-xs text-[var(--text-muted)]">
        No availability history recorded.
      </div>
    );
  }

  return (
    <div className="space-y-2.5">
      <div className="flex flex-wrap items-center gap-3 text-[11px] text-[var(--text-muted)]">
        {[
          ["Ready", "bg-[var(--status-ok)]"],
          ["Degraded / Suspect", "bg-[var(--status-warn)]"],
          ["Dead", "bg-[var(--status-error)]"],
          ["Backup", "bg-[var(--accent-primary)]"],
          ["Standby", "bg-[var(--border-subtle)]"],
        ].map(([label, dotClass]) => (
          <span key={label} className="inline-flex items-center gap-1.5">
            <span className={`h-2 w-2 rounded-[2px] ${dotClass}`} aria-hidden="true" />
            <span>{label}</span>
          </span>
        ))}
      </div>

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
              role="img"
              aria-label={`${pathLabels[key].name} availability: ${pct}% ready, now ${
                samples[samples.length - 1].per_path[key]?.state ?? "standby"
              }`}
            >
              {samples.map((sample, idx) => {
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
                    key={`${sample.timestamp_utc}-${idx}`}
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
