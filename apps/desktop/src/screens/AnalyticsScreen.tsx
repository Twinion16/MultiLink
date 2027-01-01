import {
  AggregateBandwidthChart,
  AvailabilityTimeline,
  PerPathMetricChart,
} from "@/components/charts/TelemetryCharts";
import {
  EvidenceSourceBadge,
  ScreenLoadingPanel,
  UnavailableStatePanel,
} from "@/components/shared/StatusHelpers";
import { Panel, PanelBody, PanelHeader, PanelTitle } from "@/components/ui/panel";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useAppState } from "@/context/AppStateContext";
import { formatBytes, formatMbps } from "@/lib/format";

export function AnalyticsScreen() {
  const {
    snapshot,
    capabilities,
    loading,
    analyticsWindowSeconds,
    setAnalyticsWindowSeconds,
    recheckBackend,
  } = useAppState();
  const windowChoice = String(analyticsWindowSeconds) as "60" | "300" | "900";

  if (loading || !snapshot) {
    return <ScreenLoadingPanel label="Loading time-series telemetry and usage statistics..." />;
  }

  const { analytics, aggregate, paths, evidence_source, connection } = snapshot;
  const isUnavailable = connection.lifecycle === "unavailable";
  const isDisconnected = connection.lifecycle === "disconnected";
  const liveAnalyticsSupported = Boolean(capabilities?.features.live_analytics);

  if (isUnavailable) {
    return (
      <UnavailableStatePanel
        title="Analytics unavailable without an active telemetry stream"
        detail="Start the MultiLink service (or simulation pipe) to collect runtime tunnel analytics."
        busy={loading}
        onRecheck={() => void recheckBackend()}
      />
    );
  }

  const wanPaths = paths.filter((p) => p.bonding_state !== "excluded");

  return (
    <div className="space-y-3.5">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-2.5 shadow-[var(--shadow-panel)]">
        <div className="flex items-center gap-2.5">
          <EvidenceSourceBadge source={evidence_source} />
          <span className="text-xs text-[var(--text-secondary)]">
            {evidence_source === "demo"
              ? "Synthetic time-series history for layout verification"
              : evidence_source === "simulated"
                ? "Virtual-clock simulated telemetry history"
                : evidence_source === "local"
                  ? "Local M3 host/loopback telemetry (shared uplink)"
                  : "Measured tunnel telemetry"}
          </span>
        </div>

        <Tabs value={windowChoice} onValueChange={(v) => void setAnalyticsWindowSeconds(Number(v))}>
          <TabsList aria-label="Analytics time window">
            <TabsTrigger value="60">1m</TabsTrigger>
            <TabsTrigger value="300">5m</TabsTrigger>
            <TabsTrigger value="900">15m</TabsTrigger>
          </TabsList>
        </Tabs>
      </div>

      {isDisconnected || !liveAnalyticsSupported ? (
        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-4 py-2.5 text-xs text-[var(--text-secondary)]">
          <strong className="text-[var(--text-primary)]">
            {isDisconnected ? "Session disconnected:" : "Telemetry stream inactive:"}
          </strong>{" "}
          Missing samples remain <span className="font-mono">null</span> (—) and are never interpolated or plotted as zero.
        </div>
      ) : null}

      <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-2">
        <Panel>
          <PanelHeader className="min-h-[40px] py-2">
            <PanelTitle>Aggregate Bandwidth History</PanelTitle>
            <span className="rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-1.5 py-0.5 text-[11px] text-[var(--text-muted)] tabular-nums">
              Window: {Number(windowChoice) / 60}m
            </span>
          </PanelHeader>
          <PanelBody className="p-3.5">
            <AggregateBandwidthChart samples={analytics.samples} />
          </PanelBody>
        </Panel>

        <Panel>
          <PanelHeader className="min-h-[40px] py-2">
            <PanelTitle>Per-Network Throughput</PanelTitle>
            <span className="text-xs text-[var(--text-muted)]">
              {evidence_source === "demo"
                ? "Combined ingress + egress"
                : "Upload (egress) only — per-path RX unavailable"}
            </span>
          </PanelHeader>
          <PanelBody className="p-3.5">
            <PerPathMetricChart
              samples={analytics.samples}
              pathLabels={analytics.path_labels}
              metric="throughput_bps"
            />
          </PanelBody>
        </Panel>

        <Panel>
          <PanelHeader className="min-h-[40px] py-2">
            <PanelTitle>Latency History (SRTT)</PanelTitle>
            <span className="text-xs text-[var(--text-muted)]">Lower is better</span>
          </PanelHeader>
          <PanelBody className="p-3.5">
            <PerPathMetricChart
              samples={analytics.samples}
              pathLabels={analytics.path_labels}
              metric="latency_ms"
            />
          </PanelBody>
        </Panel>

        <Panel>
          <PanelHeader className="min-h-[40px] py-2">
            <PanelTitle>Packet-Loss History</PanelTitle>
            <span className="text-xs text-[var(--text-muted)]">Degraded threshold: 20%</span>
          </PanelHeader>
          <PanelBody className="p-3.5">
            <PerPathMetricChart
              samples={analytics.samples}
              pathLabels={analytics.path_labels}
              metric="loss_pct"
              thresholdPct={20}
            />
          </PanelBody>
        </Panel>
      </div>

      <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-12">
        <Panel className="lg:col-span-5">
          <PanelHeader className="min-h-[40px] py-2">
            <PanelTitle>Connection Availability</PanelTitle>
            <span className="text-xs text-[var(--text-muted)]">Health state spans</span>
          </PanelHeader>
          <PanelBody className="p-3.5">
            <AvailabilityTimeline
              samples={analytics.samples}
              pathLabels={analytics.path_labels}
            />
          </PanelBody>
        </Panel>

        <Panel className="lg:col-span-7">
          <PanelHeader className="min-h-[40px] py-2">
            <PanelTitle>Usage &amp; Reorder Statistics</PanelTitle>
            <span className="text-xs text-[var(--text-muted)] tabular-nums">
              Overhead: {aggregate.protocol_overhead_ppm !== null ? `${(aggregate.protocol_overhead_ppm / 10_000).toFixed(2)}% proto` : "—"}
              {aggregate.wire_overhead_ppm !== null ? ` / ${(aggregate.wire_overhead_ppm / 10_000).toFixed(2)}% wire` : ""}
            </span>
          </PanelHeader>
          <PanelBody className="space-y-3 p-3.5">
            {wanPaths.length === 0 ? (
              <div className="rounded-lg border border-dashed border-[var(--border-subtle)] p-5 text-center text-xs text-[var(--text-muted)]">
                No eligible WAN adapters discovered in this snapshot — per-adapter byte counters and link rates will appear once interfaces are active.
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead className="border-b border-[var(--border-subtle)] text-[var(--text-secondary)]">
                    <tr>
                      <th className="py-1.5 pr-3 font-medium">Adapter</th>
                      <th className="px-3 py-1.5 font-medium text-right">RX</th>
                      <th className="px-3 py-1.5 font-medium text-right">TX</th>
                      <th className="px-3 py-1.5 font-medium text-right">Total</th>
                      <th className="pl-3 py-1.5 font-medium text-right">Current Rate</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-[var(--border-subtle)]">
                    {wanPaths.map((p) => (
                      <tr key={p.adapter_luid}>
                        <td className="py-2 pr-3 font-medium text-[var(--text-primary)]">{p.name}</td>
                        <td className="px-3 py-2 text-right tabular-nums text-[var(--text-secondary)]">
                          {formatBytes(p.rx_bytes)}
                        </td>
                        <td className="px-3 py-2 text-right tabular-nums text-[var(--text-secondary)]">
                          {formatBytes(p.tx_bytes)}
                        </td>
                        <td className="px-3 py-2 text-right tabular-nums font-medium text-[var(--text-primary)]">
                          {formatBytes(
                            p.rx_bytes !== null && p.tx_bytes !== null ? p.rx_bytes + p.tx_bytes : null,
                          )}
                        </td>
                        <td className="pl-3 py-2 text-right tabular-nums text-[var(--text-secondary)]">
                          {p.download_bps !== null && p.upload_bps !== null
                            ? formatMbps(p.download_bps + p.upload_bps)
                            : p.download_bps === null && p.upload_bps !== null
                              ? `${formatMbps(p.upload_bps)} (UL)`
                              : "—"}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}

            {aggregate.reorder ? (
              <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4 text-xs">
                <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-2.5">
                  <div className="text-[11px] text-[var(--text-muted)]">Delivered Packets</div>
                  <div className="mt-0.5 font-semibold tabular-nums text-[var(--text-primary)]">
                    {aggregate.reorder.data_delivered.toLocaleString()}
                  </div>
                </div>
                <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-2.5">
                  <div className="text-[11px] text-[var(--text-muted)]">Timeout / Gap Skips</div>
                  <div className="mt-0.5 font-semibold tabular-nums text-[var(--text-primary)]">
                    {aggregate.reorder.timeout_skips} / {aggregate.reorder.gaps_skipped}
                  </div>
                </div>
                <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-2.5">
                  <div className="text-[11px] text-[var(--text-muted)]">Late Drops</div>
                  <div className="mt-0.5 font-semibold tabular-nums text-[var(--text-primary)]">
                    {aggregate.reorder.late_packets}
                  </div>
                </div>
                <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-2.5">
                  <div className="text-[11px] text-[var(--text-muted)]">Reorder Buffer Peak</div>
                  <div className="mt-0.5 font-semibold tabular-nums text-[var(--text-primary)]">
                    {aggregate.reorder.peak_buffered_packets} pkt
                  </div>
                </div>
              </div>
            ) : (
              <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3 py-2 text-xs text-[var(--text-muted)]">
                Reorder buffer counters remain unmeasured (—) until an active tunnel session receives packets.
              </div>
            )}
          </PanelBody>
        </Panel>
      </div>
    </div>
  );
}
