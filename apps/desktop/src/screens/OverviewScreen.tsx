import { useState } from "react";
import { ArrowDown, ArrowUp, Lock, Network, Radio, RefreshCw, Server, ShieldCheck } from "lucide-react";
import type { ScreenId } from "@/App";
import { PathContributionBar } from "@/components/charts/TelemetryCharts";
import { KpiMetricCard } from "@/components/shared/KpiMetricCard";
import {
  AdapterClassIcon,
  LifecycleBadge,
  PathStateBadge,
  ScreenLoadingPanel,
  StateNotice,
} from "@/components/shared/StatusHelpers";
import { Button } from "@/components/ui/button";
import { Panel, PanelBody, PanelHeader, PanelTitle } from "@/components/ui/panel";
import { Status, StatusIndicator, StatusLabel } from "@/components/ui/status";
import { useAppState } from "@/context/AppStateContext";
import {
  adapterClassLabel,
  formatBytes,
  formatDuration,
  formatLatencyMs,
  formatMbps,
  formatPercent,
  formatSpeedParts,
  formatTimestampTime,
} from "@/lib/format";

export function OverviewScreen({ onNavigate }: { onNavigate?: (screen: ScreenId) => void }) {
  const { snapshot, loading, recheckBackend, actionPending } = useAppState();
  const [eventFilter, setEventFilter] = useState<"all" | "warn" | "error">("all");

  if (loading || !snapshot) {
    return <ScreenLoadingPanel label="Loading bonding overview and backend capabilities..." />;
  }

  const { connection, aggregate, server, paths, events, freshness } = snapshot;
  const dl = formatSpeedParts(aggregate.download_bps);
  const ul = formatSpeedParts(aggregate.upload_bps);
  const combined = formatSpeedParts(aggregate.combined_bps);

  const visiblePaths = paths.filter((p) => p.bonding_state !== "excluded");
  const filteredEvents = events.filter((e) => {
    if (eventFilter === "all") return true;
    if (eventFilter === "warn") return e.severity === "warn" || e.severity === "error";
    return e.severity === "error";
  });

  const isUnavailable = connection.lifecycle === "unavailable";
  const isStale = !isUnavailable && freshness.stale;
  const isError = connection.lifecycle === "error";
  const isZeroWan = !isUnavailable && !isError && visiblePaths.length === 0;
  const isDisconnected = connection.lifecycle === "disconnected";
  const isTransitioning =
    connection.lifecycle === "handshaking" ||
    connection.lifecycle === "discovering" ||
    connection.lifecycle === "reconnecting" ||
    connection.lifecycle === "disconnecting";
  const isSinglePathOnly =
    !isUnavailable && !isError && !isDisconnected && !isTransitioning && visiblePaths.length === 1;

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        {/* Primary Throughput & Bonding Hero */}
        <Panel className="lg:col-span-8">
          <PanelHeader>
            <div className="flex flex-wrap items-center gap-2">
              <Radio className="h-4 w-4 text-[var(--accent-primary)]" aria-hidden="true" />
              <PanelTitle>Bonding Overview</PanelTitle>
              <LifecycleBadge state={connection.lifecycle} />
            </div>
            <span className="rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2 py-0.5 text-xs text-[var(--text-secondary)] tabular-nums">
              Policy: <strong className="text-[var(--text-primary)]">{connection.policy}</strong> ({connection.bonding_mode})
            </span>
          </PanelHeader>
          <PanelBody className="space-y-4">
            {isStale ? (
              <StateNotice
                tone="warn"
                role="status"
                title="Telemetry stale — showing last known connection state"
                detail={
                  freshness.note ??
                  "Live updates from the MultiLink service stopped arriving. Speeds and RTT are withheld (—) until fresh metrics arrive."
                }
              />
            ) : null}

            {isUnavailable ? (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[color-mix(in_srgb,var(--status-error)_35%,transparent)] bg-[var(--status-error-soft)] p-3.5 text-sm">
                <div>
                  <p className="font-medium text-[var(--text-primary)]">
                    Backend service is not connected
                  </p>
                  <p className="mt-0.5 text-xs text-[var(--text-secondary)]">
                    {connection.last_error?.message ??
                      "No Rust tunnel service or Windows discovery daemon is attached."}
                  </p>
                </div>
                <div className="flex flex-wrap items-center gap-2">
                  {onNavigate ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => onNavigate("diagnostics")}
                    >
                      Troubleshoot
                    </Button>
                  ) : null}
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={Boolean(actionPending)}
                    onClick={() => void recheckBackend()}
                  >
                    <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                    <span>Recheck Backend</span>
                  </Button>
                </div>
              </div>
            ) : isError ? (
              <StateNotice
                tone="error"
                role="alert"
                title={
                  connection.last_error
                    ? `Session error [${connection.last_error.code}]`
                    : "Tunnel session error"
                }
                detail={
                  connection.last_error?.message ??
                  "The bonding session terminated unexpectedly. Inspect logs and recheck network adapters."
                }
                action={
                  onNavigate ? (
                    <Button variant="outline" size="sm" onClick={() => onNavigate("diagnostics")}>
                      Troubleshoot
                    </Button>
                  ) : undefined
                }
              />
            ) : isZeroWan ? (
              <StateNotice
                tone="warn"
                title="No eligible WAN interfaces available"
                detail="All discovered interfaces are loopback, virtual, tunnel, or excluded. Connect Wi-Fi, Ethernet, or Android USB tethering to populate the bonding pool."
                action={
                  onNavigate ? (
                    <Button variant="outline" size="sm" onClick={() => onNavigate("connections")}>
                      View Adapters
                    </Button>
                  ) : undefined
                }
              />
            ) : isTransitioning ? (
              <StateNotice
                tone="info"
                role="status"
                title={
                  connection.lifecycle === "handshaking"
                    ? "Establishing Noise IKpsk2 session..."
                    : connection.lifecycle === "discovering"
                      ? "Discovering physical network paths..."
                      : connection.lifecycle === "reconnecting"
                        ? `Reconnecting session (attempt ${connection.reconnect_attempts})...`
                        : "Disconnecting bonding session..."
                }
                detail="Throughput and session RTT remain unmeasured (—) until encrypted path registration completes."
              />
            ) : isDisconnected ? (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-3 text-xs text-[var(--text-secondary)]">
                <div>
                  <strong className="text-[var(--text-primary)]">Tunnel disconnected:</strong> No host traffic is routed through MultiLink. Throughput, RTT, and session counters remain unmeasured (—) until connected.
                </div>
                {onNavigate ? (
                  <Button variant="outline" size="sm" onClick={() => onNavigate("connections")}>
                    Review Adapters
                  </Button>
                ) : null}
              </div>
            ) : isSinglePathOnly ? (
              <StateNotice
                tone="info"
                title="Single active network path (no multi-WAN bonding gain)"
                detail="Only 1 eligible WAN connection is active. Add a second Wi-Fi adapter, Ethernet link, or USB tethered phone for bandwidth aggregation or failover."
                action={
                  onNavigate ? (
                    <Button variant="outline" size="sm" onClick={() => onNavigate("connections")}>
                      Manage Paths
                    </Button>
                  ) : undefined
                }
              />
            ) : null}

            <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
              <KpiMetricCard
                label="Combined Download"
                value={dl.value}
                unit={dl.unit}
                valueTestId="combined-download-speed"
                detail={`Session RX: ${formatBytes(aggregate.total_rx_bytes)}`}
                accent="primary"
                icon={<ArrowDown className="h-3.5 w-3.5" />}
              />
              <KpiMetricCard
                label="Combined Upload"
                value={ul.value}
                unit={ul.unit}
                valueTestId="combined-upload-speed"
                detail={`Session TX: ${formatBytes(aggregate.total_tx_bytes)}`}
                accent="ok"
                icon={<ArrowUp className="h-3.5 w-3.5" />}
              />
              <KpiMetricCard
                label="Active Networks"
                value={String(aggregate.active_paths)}
                unit={`of ${visiblePaths.length} WAN`}
                valueTestId="active-network-count"
                detail={`${combined.value} ${combined.unit} · ${aggregate.standby_paths} standby · ${formatDuration(connection.uptime_seconds)}`}
                accent="neutral"
                icon={<Network className="h-3.5 w-3.5" />}
              />
            </div>

            <div className="space-y-2 border-t border-[var(--border-subtle)] pt-3.5">
              <div className="flex items-center justify-between text-xs">
                <span className="font-medium text-[var(--text-primary)]">
                  Individual Network Contribution
                </span>
                <span className="text-[var(--text-muted)] tabular-nums">
                  {aggregate.sample_window_ms} ms window
                </span>
              </div>
              <PathContributionBar paths={paths} combinedBps={aggregate.combined_bps} />
            </div>
          </PanelBody>
        </Panel>

        {/* Server & Security Posture Panel */}
        <Panel className="lg:col-span-4 flex flex-col justify-between">
          <div>
            <PanelHeader>
              <div className="flex items-center gap-2">
                <Server className="h-4 w-4 text-[var(--text-secondary)]" aria-hidden="true" />
                <PanelTitle>Aggregation Server</PanelTitle>
              </div>
              <Status
                tone={
                  server.status === "online"
                    ? "ok"
                    : server.status === "standby"
                      ? "accent"
                      : server.status === "unreachable" || server.status === "error"
                        ? "error"
                        : "neutral"
                }
              >
                <StatusIndicator pulse={server.status === "handshaking" || server.status === "restarting"} />
                <StatusLabel>{server.status}</StatusLabel>
              </Status>
            </PanelHeader>
            <PanelBody className="space-y-3 text-xs">
              <dl className="divide-y divide-[var(--border-subtle)]">
                <div className="flex items-center justify-between gap-2 pb-2">
                  <dt className="text-[var(--text-secondary)]">Endpoint</dt>
                  <dd className="font-mono text-[var(--text-primary)] truncate">
                    {server.endpoint ?? "Not configured"}
                  </dd>
                </div>
                <div className="flex items-center justify-between gap-2 py-2">
                  <dt className="text-[var(--text-secondary)]">Server RTT</dt>
                  <dd className="tabular-nums font-medium text-[var(--text-primary)]">
                    {formatLatencyMs(server.rtt_ms)}
                  </dd>
                </div>
                <div className="flex items-center justify-between gap-2 py-2">
                  <dt className="text-[var(--text-secondary)]">Session ID</dt>
                  <dd className="font-mono text-[var(--text-primary)]">
                    {connection.session_id ?? "—"}
                  </dd>
                </div>
                <div className="flex items-center justify-between gap-2 py-2">
                  <dt className="text-[var(--text-secondary)]">Handshake</dt>
                  <dd className="inline-flex items-center gap-1 font-mono text-[var(--text-primary)]">
                    <Lock className="h-3 w-3 text-[var(--status-ok)]" aria-hidden="true" />
                    <span>Noise IKpsk2</span>
                  </dd>
                </div>
                <div className="flex items-center justify-between gap-2 py-2">
                  <dt className="text-[var(--text-secondary)]">PSK Status</dt>
                  <dd className="inline-flex items-center gap-1 text-[var(--text-primary)]">
                    <ShieldCheck className="h-3.5 w-3.5 text-[var(--text-secondary)]" aria-hidden="true" />
                    <span>{server.psk_configured ? "Configured" : "Not set"}</span>
                  </dd>
                </div>
                <div className="flex items-center justify-between gap-2 py-2">
                  <dt className="text-[var(--text-secondary)]">Inner MTU</dt>
                  <dd className="tabular-nums text-[var(--text-primary)]">
                    {server.effective_inner_mtu ?? "—"} / {server.configured_inner_mtu} B
                  </dd>
                </div>
                <div className="flex items-center justify-between gap-2 pt-2">
                  <dt className="text-[var(--text-secondary)]">Replay Window</dt>
                  <dd className="tabular-nums text-[var(--text-primary)]">
                    {server.replay_window_bits}-bit
                  </dd>
                </div>
              </dl>

              {aggregate.overhead_note ? (
                <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-2.5 text-[11px] leading-relaxed text-[var(--text-secondary)]">
                  {aggregate.overhead_note}
                </div>
              ) : null}

              <div className="border-t border-[var(--border-subtle)] pt-2 text-[11px] text-[var(--text-muted)] tabular-nums">
                Updated {formatTimestampTime(freshness.captured_at_utc)}
                {freshness.stale ? " (stale)" : ""}
              </div>
            </PanelBody>
          </div>
        </Panel>
      </div>

      {/* Bottom Split: Active Path Table + Recent Events */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <Panel className="lg:col-span-7">
          <PanelHeader>
            <PanelTitle>Path Summary ({visiblePaths.length})</PanelTitle>
            <span className="text-xs text-[var(--text-muted)]">
              Dynamic interface bonding pool
            </span>
          </PanelHeader>
          <PanelBody className="p-0">
            {visiblePaths.length === 0 ? (
              <div className="p-6 text-center text-sm text-[var(--text-muted)]">
                No WAN interfaces available in the active pool. Check Connections or Diagnostics.
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead className="border-b border-[var(--border-subtle)] bg-[var(--bg-recessed)] text-[var(--text-secondary)]">
                    <tr>
                      <th className="px-4 py-2 font-medium">Interface</th>
                      <th className="px-3 py-2 font-medium">State</th>
                      <th className="px-3 py-2 font-medium text-right">Download</th>
                      <th className="px-3 py-2 font-medium text-right">Upload</th>
                      <th className="px-3 py-2 font-medium text-right">RTT</th>
                      <th className="px-4 py-2 font-medium text-right">Loss</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-[var(--border-subtle)]">
                    {visiblePaths.map((path) => (
                      <tr key={path.adapter_luid} className="hover:bg-[var(--bg-elevated)]/45 transition-colors">
                        <td className="px-4 py-2.5">
                          <div className="flex items-center gap-2.5">
                            <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] text-[var(--text-secondary)]">
                              <AdapterClassIcon adapterClass={path.adapter_class} className="h-3.5 w-3.5" />
                            </span>
                            <div className="min-w-0">
                              <div className="font-medium text-[var(--text-primary)] truncate">
                                {path.name}
                              </div>
                              <div className="text-[11px] text-[var(--text-muted)] truncate">
                                {adapterClassLabel(path.adapter_class)} · P{path.priority}
                                {path.backup ? " · Backup" : ""}
                              </div>
                            </div>
                          </div>
                        </td>
                        <td className="px-3 py-2.5">
                          <PathStateBadge state={path.bonding_state} />
                        </td>
                        <td className="px-3 py-2.5 text-right tabular-nums text-[var(--text-primary)]">
                          {formatMbps(path.download_bps)}
                        </td>
                        <td className="px-3 py-2.5 text-right tabular-nums text-[var(--text-primary)]">
                          {formatMbps(path.upload_bps)}
                        </td>
                        <td className="px-3 py-2.5 text-right tabular-nums text-[var(--text-secondary)]">
                          {formatLatencyMs(path.srtt_ms)}
                        </td>
                        <td className="px-4 py-2.5 text-right tabular-nums text-[var(--text-secondary)]">
                          {formatPercent(path.loss_pct)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </PanelBody>
        </Panel>

        <Panel className="lg:col-span-5">
          <PanelHeader>
            <PanelTitle>Recent Events</PanelTitle>
            <div className="flex items-center gap-1" role="group" aria-label="Filter recent events">
              {(["all", "warn", "error"] as const).map((level) => (
                <button
                  key={level}
                  type="button"
                  aria-pressed={eventFilter === level}
                  onClick={() => setEventFilter(level)}
                  className={`rounded-md px-2 py-0.5 text-xs capitalize cursor-pointer transition-colors ${
                    eventFilter === level
                      ? "bg-[var(--bg-elevated)] font-medium text-[var(--text-primary)] border border-[var(--border-subtle)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {level}
                </button>
              ))}
            </div>
          </PanelHeader>
          <PanelBody className="max-h-72 overflow-y-auto divide-y divide-[var(--border-subtle)] p-0">
            {filteredEvents.length === 0 ? (
              <div className="p-6 text-center text-xs text-[var(--text-muted)]">
                No events matching filter.
              </div>
            ) : (
              filteredEvents.slice(0, 12).map((evt) => (
                <div key={evt.id} className="px-4 py-2.5 text-xs space-y-1">
                  <div className="flex items-center justify-between gap-2">
                    <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-secondary)]">
                      <span
                        className={`h-1.5 w-1.5 rounded-full ${
                          evt.severity === "error"
                            ? "bg-[var(--status-error)]"
                            : evt.severity === "warn"
                              ? "bg-[var(--status-warn)]"
                              : "bg-[var(--accent-primary)]"
                        }`}
                      />
                      <span className="font-mono text-[11px]">{evt.component}</span>
                    </span>
                    <span className="tabular-nums text-[11px] text-[var(--text-muted)]">
                      {formatTimestampTime(evt.timestamp_utc)}
                    </span>
                  </div>
                  <p className="text-[var(--text-primary)] leading-snug">{evt.message}</p>
                </div>
              ))
            )}
          </PanelBody>
        </Panel>
      </div>
    </div>
  );
}
