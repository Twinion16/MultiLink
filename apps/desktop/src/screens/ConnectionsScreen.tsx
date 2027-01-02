import { useMemo, useState } from "react";
import { AlertTriangle, RefreshCw, Search, SlidersHorizontal } from "lucide-react";
import type { ScreenId } from "@/App";
import {
  AdapterClassIcon,
  PathStateBadge,
  ScreenLoadingPanel,
  StateNotice,
  UnavailableStatePanel,
} from "@/components/shared/StatusHelpers";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input, SelectField } from "@/components/ui/input";
import { Panel, PanelBody } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAppState } from "@/context/AppStateContext";
import type { AdapterClass } from "@/contracts/backend";
import {
  adapterClassLabel,
  formatBytes,
  formatLatencyMs,
  formatMbps,
  formatPercent,
} from "@/lib/format";

type FilterKind = "all" | "active" | "usb_tether" | "wifi" | "ethernet" | "excluded";

const OVERRIDE_CLASSES: AdapterClass[] = [
  "usb_tether",
  "wifi",
  "ethernet",
  "bluetooth",
  "virtual",
  "tunnel",
  "loopback",
  "other",
];

export function ConnectionsScreen({ onNavigate }: { onNavigate?: (screen: ScreenId) => void }) {
  const {
    snapshot,
    settings,
    capabilities,
    loading,
    actionPending,
    refreshDiscovery,
    recheckBackend,
    updatePathPreference,
  } = useAppState();
  const [filter, setFilter] = useState<FilterKind>("all");
  const [search, setSearch] = useState("");
  const [overrideTarget, setOverrideTarget] = useState<string | null>(null);
  const [overrideClass, setOverrideClass] = useState<AdapterClass>("usb_tether");

  const paths = snapshot?.paths ?? [];
  const wanPaths = paths.filter((p) => p.bonding_state !== "excluded");
  const localPrefsOnly = Boolean(settings?.local_preferences_only);
  const discoveryUnavailable =
    snapshot?.evidence_source === "unavailable" || !capabilities?.features.discovery;
  const tunnelUnavailable = snapshot?.connection.lifecycle === "unavailable";
  const isDisconnected = snapshot?.connection.lifecycle === "disconnected";
  const canDiscovery = Boolean(capabilities?.features.discovery) && !discoveryUnavailable;
  const tunnelControl = Boolean(capabilities?.features.tunnel_control) && !tunnelUnavailable;
  const canModifyPaths = !localPrefsOnly && tunnelControl && !discoveryUnavailable;

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    return paths.filter((p) => {
      if (filter === "active" && p.bonding_state !== "ready" && p.bonding_state !== "degraded") {
        return false;
      }
      if (filter === "usb_tether" && p.adapter_class !== "usb_tether") return false;
      if (filter === "wifi" && p.adapter_class !== "wifi") return false;
      if (filter === "ethernet" && p.adapter_class !== "ethernet") return false;
      if (filter === "excluded" && p.bonding_state !== "excluded") return false;
      if (!q) return true;
      return (
        p.name.toLowerCase().includes(q) ||
        p.description.toLowerCase().includes(q) ||
        (p.network_identity?.toLowerCase().includes(q) ?? false)
      );
    });
  }, [paths, filter, search]);

  const applyManualOverride = async (name: string, nextClass: AdapterClass) => {
    if (!canDiscovery) return;
    const existingManual = Object.fromEntries(
      (snapshot?.discovery?.adapters ?? [])
        .filter((a) => a.classification.confidence === "manual")
        .map((a) => [a.name, a.classification.class] as const),
    );
    await refreshDiscovery({
      ...existingManual,
      ...(settings?.adapter_overrides ?? {}),
      [name]: nextClass,
    });
    setOverrideTarget(null);
  };

  if (loading && !snapshot) {
    return <ScreenLoadingPanel label="Loading discovered network interfaces..." />;
  }

  return (
    <div className="space-y-4">
      {/* Toolbar */}
      <Panel>
        <PanelBody className="flex flex-wrap items-center justify-between gap-3 py-2.5">
          <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Filter adapters">
            {(
              [
                ["all", "All"],
                ["active", "Active"],
                ["usb_tether", "USB Tether"],
                ["wifi", "Wi-Fi"],
                ["ethernet", "Ethernet"],
                ["excluded", "System / Excluded"],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                aria-pressed={filter === key}
                onClick={() => setFilter(key)}
                className={`rounded-md px-2.5 py-1 text-xs font-medium cursor-pointer transition-colors ${
                  filter === key
                    ? "bg-[var(--accent-soft)] text-[var(--accent-primary)] border border-[color-mix(in_srgb,var(--accent-primary)_35%,transparent)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]"
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto">
            <div className="relative w-56 max-w-full">
              <Search
                className="pointer-events-none absolute left-2.5 top-2 h-4 w-4 text-[var(--text-muted)]"
                aria-hidden="true"
              />
              <Input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Search interface or IP..."
                aria-label="Search interfaces"
                className="pl-8 h-8 text-xs"
              />
            </div>

            <Button
              variant="secondary"
              size="sm"
              disabled={!canDiscovery || actionPending === "discover"}
              onClick={() => void refreshDiscovery()}
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${actionPending === "discover" ? "animate-spin" : ""}`}
                aria-hidden="true"
              />
              <span>Refresh Discovery</span>
            </Button>
          </div>
        </PanelBody>
      </Panel>

      {/* Discovery warnings (e.g., duplicate subnets) */}
      {snapshot?.discovery?.warnings.length ? (
        <div
          role="alert"
          className="flex items-start gap-2.5 rounded-lg border border-[color-mix(in_srgb,var(--status-warn)_45%,transparent)] bg-[var(--status-warn-soft)] px-4 py-2.5 text-xs text-[var(--text-primary)]"
        >
          <AlertTriangle className="h-4 w-4 shrink-0 text-[var(--status-warn)] mt-0.5" aria-hidden="true" />
          <div className="space-y-1">
            {snapshot.discovery.warnings.map((w, idx) => (
              <p key={idx}>{w}</p>
            ))}
          </div>
        </div>
      ) : null}

      {/* Empty / Disconnected / Unavailable states */}
      {discoveryUnavailable ? (
        <UnavailableStatePanel
          title="Interface discovery unavailable"
          detail="Connect the Rust backend (`multilink-core`) via Tauri IPC to inspect interface cards."
          busy={loading}
          onRecheck={() => void recheckBackend()}
        />
      ) : paths.length === 0 ? (
        <Panel>
          <PanelBody className="py-10 text-center space-y-3">
            <p className="text-sm font-medium text-[var(--text-primary)]">
              No network interfaces discovered
            </p>
            <p className="text-xs text-[var(--text-secondary)]">
              Connect Wi-Fi, Ethernet, or USB tethering and click Refresh Discovery.
            </p>
          </PanelBody>
        </Panel>
      ) : filtered.length === 0 ? (
        <Panel>
          <PanelBody className="py-10 text-center space-y-3">
            <p className="text-sm font-medium text-[var(--text-primary)]">
              No interfaces match the current filter
            </p>
            <p className="text-xs text-[var(--text-secondary)]">
              Clear search text or switch adapter filters to view discovered devices.
            </p>
            {filter !== "all" || search.trim() !== "" ? (
              <div>
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    setFilter("all");
                    setSearch("");
                  }}
                >
                  Clear filters
                </Button>
              </div>
            ) : null}
          </PanelBody>
        </Panel>
      ) : (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2 px-1 text-xs text-[var(--text-secondary)] tabular-nums">
            <span role="status">
              Showing <strong className="text-[var(--text-primary)]">{filtered.length}</strong> of{" "}
              {paths.length} discovered interfaces ({wanPaths.length} WAN pool ·{" "}
              {paths.length - wanPaths.length} system/excluded)
            </span>
            {snapshot?.aggregate.active_paths === 1 && !snapshot.freshness.stale &&
            (snapshot.connection.lifecycle === "connected" || snapshot.connection.lifecycle === "degraded") ? (
              <span className="text-[var(--status-info)] font-medium">
                Single WAN path active — add another uplink to bond bandwidth
              </span>
            ) : null}
          </div>

          {!canModifyPaths ? (
            <div
              role="status"
              className="rounded-lg border border-[color-mix(in_srgb,var(--status-warn)_40%,transparent)] bg-[var(--status-warn-soft)] px-4 py-2.5 text-xs text-[var(--text-primary)]"
            >
              {tunnelControl && localPrefsOnly ? (
                <>
                  <strong>Path edits unavailable via service pipe:</strong>{" "}
                  The MultiLink service pipe exposes <span className="font-mono">Status</span>,{" "}
                  <span className="font-mono">Plan</span>, <span className="font-mono">Connect</span>, and{" "}
                  <span className="font-mono">Disconnect</span> only — path selection, backup flags, and priority ranks must be configured in{" "}
                  <span className="font-mono">client.toml</span> (<span className="font-mono">CM-013</span>).
                </>
              ) : (
                <>
                  <strong>Read-only paths:</strong> Active backend lacks tunnel control capability — path toggles, backup mode, and priority edits are disabled.
                </>
              )}
            </div>
          ) : null}
          {wanPaths.length === 0 ? (
            <StateNotice
              tone="warn"
              title="No eligible WAN adapters discovered"
              detail="Only system, virtual, or loopback adapters are currently listed. Check physical cables, Wi-Fi connectivity, or USB tethering drivers."
              action={
                onNavigate ? (
                  <Button variant="outline" size="sm" onClick={() => onNavigate("diagnostics")}>
                    Open Diagnostics
                  </Button>
                ) : undefined
              }
            />
          ) : null}
          {isDisconnected ? (
            <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-4 py-2.5 text-xs text-[var(--text-secondary)]">
              <strong className="text-[var(--text-primary)]">Tunnel disconnected:</strong> Discovered interfaces reflect current Windows state, while tunnel speed, RTT, and loss remain unmeasured (—).
            </div>
          ) : null}

          <div
            className="grid gap-3.5"
            style={{ gridTemplateColumns: "repeat(auto-fill, minmax(min(100%, 340px), 1fr))" }}
          >
            {filtered.map((path) => {
              const totalData =
                path.rx_bytes !== null && path.tx_bytes !== null
                  ? path.rx_bytes + path.tx_bytes
                  : path.tx_bytes !== null
                    ? path.tx_bytes
                    : null;
              const limitPct =
                totalData !== null && path.data_limit_bytes
                  ? Math.min(100, Math.round((totalData / path.data_limit_bytes) * 100))
                  : null;
              const isSystemClass =
                path.adapter_class === "loopback" ||
                path.adapter_class === "virtual" ||
                path.adapter_class === "tunnel";

              return (
                <Panel
                  key={path.adapter_luid}
                  data-testid={`connection-card-${path.adapter_if_index}`}
                  className="flex flex-col"
                >
                  <PanelBody className="flex flex-1 flex-col justify-between gap-3 p-3.5">
                    <div className="space-y-3">
                      {/* Card Header */}
                      <div className="flex items-start justify-between gap-2">
                        <div className="flex items-start gap-2.5 min-w-0">
                          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] text-[var(--text-primary)]">
                            <AdapterClassIcon adapterClass={path.adapter_class} className="h-4 w-4" />
                          </div>
                          <div className="min-w-0">
                            <div className="flex flex-wrap items-center gap-1.5">
                              <h2 className="truncate text-sm font-semibold text-[var(--text-primary)]">
                                {path.name}
                              </h2>
                              <Badge tone="neutral">{adapterClassLabel(path.adapter_class)}</Badge>
                            </div>
                            <p className="truncate text-xs text-[var(--text-secondary)]" title={path.description}>
                              {path.description}
                            </p>
                          </div>
                        </div>

                        <div className="flex flex-col items-end gap-1 shrink-0">
                          <PathStateBadge state={path.bonding_state} />
                          <span className="font-mono text-[10px] uppercase tracking-wide text-[var(--text-muted)]">
                            #{path.adapter_if_index} · link {path.interface_status}
                          </span>
                        </div>
                      </div>

                      {/* Identity & Observed Endpoint */}
                      <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3 py-2 text-xs space-y-1">
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-[var(--text-muted)]">Identity</span>
                          <span className="font-mono text-[var(--text-primary)] truncate">
                            {path.network_identity ?? "No IP / identity"}
                          </span>
                        </div>
                        <div className="flex items-center justify-between gap-2">
                          <span className="text-[var(--text-muted)]">Observed Peer</span>
                          <span className="font-mono text-[var(--text-secondary)] truncate">
                            {path.observed_endpoint ?? "—"}
                          </span>
                        </div>
                      </div>

                      {/* Key Metrics Grid */}
                      <div className="grid grid-cols-2 gap-2.5 text-xs">
                        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)]/50 px-2.5 py-2">
                          <div className="text-[11px] text-[var(--text-muted)]">Speed (Down / Up)</div>
                          <div className="mt-0.5 font-semibold tabular-nums text-[var(--text-primary)]">
                            {formatMbps(path.download_bps)} / {formatMbps(path.upload_bps)}
                          </div>
                          <div className="text-[11px] text-[var(--text-muted)] tabular-nums">
                            Link cap: {formatMbps(path.link_speed_bps, 0)}
                          </div>
                        </div>

                        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)]/50 px-2.5 py-2">
                          <div className="text-[11px] text-[var(--text-muted)]">Latency &amp; Loss</div>
                          <div className="mt-0.5 font-semibold tabular-nums text-[var(--text-primary)]">
                            {formatLatencyMs(path.srtt_ms)} · {formatPercent(path.loss_pct)}
                          </div>
                          <div className="text-[11px] text-[var(--text-muted)] tabular-nums">
                            Min RTT: {formatLatencyMs(path.min_rtt_ms)}
                          </div>
                        </div>
                      </div>

                      {/* Data Consumption */}
                      <div className="space-y-1 text-xs">
                        <div className="flex items-center justify-between">
                          <span className="text-[var(--text-secondary)]">Data Consumption</span>
                          <span className="tabular-nums font-medium text-[var(--text-primary)]">
                            {path.rx_bytes === null && path.tx_bytes !== null
                              ? `TX ${formatBytes(path.tx_bytes)} (RX —)`
                              : formatBytes(totalData)}
                            {path.data_limit_bytes ? ` / ${formatBytes(path.data_limit_bytes)}` : ""}
                          </span>
                        </div>
                        {limitPct !== null ? (
                          <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--bg-recessed)]">
                            <div
                              className={`h-full rounded-full ${
                                limitPct >= 85 ? "bg-[var(--status-warn)]" : "bg-[var(--accent-primary)]"
                              }`}
                              style={{ width: `${limitPct}%` }}
                            />
                          </div>
                        ) : null}
                      </div>

                      {/* Warnings if any */}
                      {path.warnings.length > 0 ? (
                        <div className="rounded-md border border-[color-mix(in_srgb,var(--status-warn)_40%,transparent)] bg-[var(--status-warn-soft)] px-2.5 py-1.5 text-[11px] text-[var(--text-primary)]">
                          {path.warnings[0]}
                        </div>
                      ) : null}
                    </div>

                    {/* Controls: Enable toggle, Backup toggle, Priority +/- , Manual class override */}
                    <div className="space-y-2">
                      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-subtle)] pt-2.5 text-xs">
                        <div className="flex items-center gap-3">
                          <label
                            className={`inline-flex items-center gap-2 ${
                              !canModifyPaths || isSystemClass ? "cursor-not-allowed opacity-60" : "cursor-pointer"
                            }`}
                          >
                            <Switch
                              checked={path.enabled}
                              disabled={!canModifyPaths || isSystemClass || actionPending === "preference"}
                              aria-label={`Include ${path.name} in bonding`}
                              onCheckedChange={(checked) => {
                                if (!canModifyPaths) return;
                                void updatePathPreference({
                                  selector: path.adapter_luid,
                                  enabled: checked,
                                });
                              }}
                            />
                            <span className="text-[var(--text-secondary)]">Use path</span>
                          </label>

                          <Tooltip>
                            <TooltipTrigger asChild>
                              <label
                                className={`inline-flex items-center gap-1.5 ${
                                  !canModifyPaths || isSystemClass || !path.enabled
                                    ? "cursor-not-allowed opacity-60"
                                    : "cursor-pointer"
                                }`}
                              >
                                <input
                                  type="checkbox"
                                  checked={path.backup}
                                  disabled={!canModifyPaths || isSystemClass || !path.enabled || actionPending === "preference"}
                                  onChange={(e) => {
                                    if (!canModifyPaths) return;
                                    void updatePathPreference({
                                      selector: path.adapter_luid,
                                      backup: e.target.checked,
                                    });
                                  }}
                                  className="rounded border-[var(--border-strong)] accent-[var(--accent-primary)]"
                                />
                                <span className="text-[var(--text-secondary)]">Backup</span>
                              </label>
                            </TooltipTrigger>
                            <TooltipContent>
                              {canModifyPaths
                                ? "Backup paths stay idle until all primary paths are unavailable."
                                : localPrefsOnly
                                  ? "Per-path backup configuration is managed in client.toml (unavailable via pipe)."
                                  : "Backup selection disabled until backend supports tunnel control."}
                            </TooltipContent>
                          </Tooltip>
                        </div>

                        <div className="flex items-center gap-1.5">
                          <SelectField
                            aria-label={`Priority for ${path.name}`}
                            value={String(path.priority)}
                            disabled={!canModifyPaths || isSystemClass || actionPending === "preference"}
                            className="h-7 px-1.5 text-xs tabular-nums"
                            onChange={(e) => {
                              if (!canModifyPaths) return;
                              void updatePathPreference({
                                selector: path.adapter_luid,
                                priority: Number(e.target.value),
                              });
                            }}
                          >
                            {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => (
                              <option key={n} value={n}>
                                P{n}
                              </option>
                            ))}
                          </SelectField>

                          <Button
                            variant="outline"
                            size="sm"
                            className="h-7 px-2 text-xs"
                            disabled={!canDiscovery || actionPending === "discover"}
                            onClick={() => {
                              if (!canDiscovery) return;
                              setOverrideTarget(
                                overrideTarget === path.adapter_luid ? null : path.adapter_luid,
                              );
                              setOverrideClass(path.adapter_class);
                            }}
                          >
                            <SlidersHorizontal className="h-3 w-3" aria-hidden="true" />
                            <span>Class</span>
                          </Button>
                        </div>
                      </div>

                      {canDiscovery && overrideTarget === path.adapter_luid ? (
                        <div className="flex items-center gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-2">
                          <SelectField
                            aria-label={`Override class for ${path.name}`}
                            value={overrideClass}
                            disabled={!canDiscovery || actionPending === "discover"}
                            onChange={(e) => setOverrideClass(e.target.value as AdapterClass)}
                            className="h-7 flex-1 text-xs"
                          >
                            {OVERRIDE_CLASSES.map((cls) => (
                              <option key={cls} value={cls}>
                                {adapterClassLabel(cls)} ({cls})
                              </option>
                            ))}
                          </SelectField>
                          <Button
                            size="sm"
                            className="h-7 text-xs"
                            disabled={!canDiscovery || actionPending === "discover"}
                            onClick={() => void applyManualOverride(path.name, overrideClass)}
                          >
                            Apply
                          </Button>
                          <Button
                            variant="ghost"
                            size="sm"
                            className="h-7 px-2 text-xs"
                            onClick={() => setOverrideTarget(null)}
                          >
                            Cancel
                          </Button>
                        </div>
                      ) : null}
                    </div>
                  </PanelBody>
                </Panel>
              );
            })}
          </div>
        </div>
      )}
    </div>
  );
}
