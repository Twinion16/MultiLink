import { useState } from "react";
import { Activity, Download, Play, RefreshCw, ShieldCheck, Stethoscope } from "lucide-react";
import {
  DoctorStatusBadge,
  EvidenceSourceBadge,
  PathStateBadge,
  ScreenLoadingPanel,
} from "@/components/shared/StatusHelpers";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Panel, PanelBody, PanelHeader, PanelTitle } from "@/components/ui/panel";
import { useAppState } from "@/context/AppStateContext";
import { formatLatencyMs, formatTimestampTime } from "@/lib/format";
import { getSecurityPostureItems } from "@/lib/telemetry";

const DEV_TOOLCHAIN_CHECK_IDS = new Set([
  "rustc",
  "cargo",
  "rustfmt",
  "clippy",
  "git",
  "vswhere",
]);

export function DiagnosticsScreen() {
  const {
    snapshot,
    capabilities,
    loading,
    actionPending,
    refreshDiscovery,
    runDoctor,
    runProbes,
    recheckBackend,
    requestDiagnosticsExport,
  } = useAppState();
  const [logSeverity, setLogSeverity] = useState<"all" | "warn" | "error">("all");

  if (loading || !snapshot) {
    return <ScreenLoadingPanel label="Loading diagnostics, doctor checks, and security capabilities..." />;
  }

  const canDiscovery = Boolean(capabilities?.features.discovery);
  const canDoctor = Boolean(capabilities?.features.doctor);
  const canProbes = Boolean(capabilities?.features.probes);
  const canExport = Boolean(capabilities?.features.diagnostic_export);
  const isUnavailable = snapshot.connection.lifecycle === "unavailable";
  const securityPosture = getSecurityPostureItems(snapshot, capabilities);
  const featureFlags = capabilities
    ? ([
        ["Discovery", capabilities.features.discovery],
        ["Doctor", capabilities.features.doctor],
        ["Probes", capabilities.features.probes],
        ["Tunnel Control", capabilities.features.tunnel_control],
        ["Wintun Routing", capabilities.features.wintun_routing],
        ["Secret Storage", capabilities.features.secret_storage],
        ["Live Analytics", capabilities.features.live_analytics],
        ["Bundle Export", capabilities.features.diagnostic_export],
        ["Local Preferences", Boolean(capabilities.features.local_preferences)],
      ] as const)
    : [];

  const logs = snapshot.events.filter((e) => {
    if (logSeverity === "all") return true;
    if (logSeverity === "warn") return e.severity === "warn" || e.severity === "error";
    return e.severity === "error";
  });

  const doctorChecks = snapshot.doctor?.checks ?? [];
  const runtimeDoctorChecks = doctorChecks.filter((c) => !DEV_TOOLCHAIN_CHECK_IDS.has(c.id));
  const devDoctorChecks = doctorChecks.filter((c) => DEV_TOOLCHAIN_CHECK_IDS.has(c.id));
  const doctorWarnFail = doctorChecks.filter((c) => c.status !== "ok").length;

  const renderDoctorCheck = (check: (typeof doctorChecks)[number]) => (
    <div key={check.id} className="px-4 py-3 text-xs space-y-1">
      <div className="flex items-center justify-between gap-2">
        <span className="font-mono font-medium text-[var(--text-primary)]">{check.id}</span>
        <DoctorStatusBadge status={check.status} />
      </div>
      <p className="text-[var(--text-primary)]">{check.summary}</p>
      {check.detail ? (
        <p className="text-[11px] text-[var(--text-secondary)]">{check.detail}</p>
      ) : null}
      {check.recommendation ? (
        <p className="text-[11px] text-[var(--accent-primary)]">{check.recommendation}</p>
      ) : null}
    </div>
  );

  return (
    <div className="space-y-4">
      {/* Action Header */}
      <Panel>
        <PanelBody className="flex flex-wrap items-center justify-between gap-3 py-3">
          <div className="flex items-center gap-2">
            <EvidenceSourceBadge source={snapshot.evidence_source} />
            <span className="text-xs text-[var(--text-secondary)]">
              Adapter: <span className="font-mono text-[var(--text-primary)]">{capabilities?.adapter_id ?? "—"}</span>
            </span>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {isUnavailable ? (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void recheckBackend()}
              >
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                <span>Recheck Backend</span>
              </Button>
            ) : null}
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
              <span>Run Discovery</span>
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={!canDoctor || actionPending === "doctor"}
              onClick={() => void runDoctor()}
            >
              <Stethoscope className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Run Doctor</span>
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={!canProbes || actionPending === "probes"}
              onClick={() => void runProbes()}
            >
              <Play className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Run Interface Probes</span>
            </Button>
            <Button
              size="sm"
              disabled={!canExport || actionPending === "diagnostics"}
              onClick={() => void requestDiagnosticsExport()}
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Export Redacted Bundle</span>
            </Button>
          </div>
        </PanelBody>
      </Panel>

      {/* Summary Strip */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-3 text-xs">
          <div className="text-[var(--text-muted)]">Discovered Adapters</div>
          <div className="mt-1 text-lg font-semibold tabular-nums text-[var(--text-primary)]">
            {snapshot.discovery ? snapshot.discovery.adapters.length : "—"}
          </div>
          <div className="text-[11px] text-[var(--text-secondary)]">
            {snapshot.discovery ? `${snapshot.discovery.default_routes.length} default routes` : "Discovery not run"}
          </div>
        </div>
        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-3 text-xs">
          <div className="text-[var(--text-muted)]">Doctor Status</div>
          <div className="mt-1 text-lg font-semibold tabular-nums text-[var(--text-primary)]">
            {snapshot.doctor ? `${doctorChecks.length - doctorWarnFail}/${doctorChecks.length} OK` : "—"}
          </div>
          <div className="text-[11px] text-[var(--text-secondary)]">
            {snapshot.doctor ? `${doctorWarnFail} warning/fail check(s)` : "Doctor not run"}
          </div>
        </div>
        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-3 text-xs">
          <div className="text-[var(--text-muted)]">TCP Interface Probes</div>
          <div className="mt-1 text-lg font-semibold tabular-nums text-[var(--text-primary)]">
            {snapshot.probes
              ? `${snapshot.probes.summary.succeeded}/${snapshot.probes.summary.total}`
              : "—"}
          </div>
          <div className="text-[11px] text-[var(--text-secondary)]">
            {snapshot.probes ? `${snapshot.probes.summary.failed} failed` : "Probes not run"}
          </div>
        </div>
        <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-3 text-xs">
          <div className="text-[var(--text-muted)]">Redacted Events</div>
          <div className="mt-1 text-lg font-semibold tabular-nums text-[var(--text-primary)]">
            {snapshot.events.length}
          </div>
          <div className="text-[11px] text-[var(--text-secondary)]">
            {snapshot.events.filter((e) => e.severity === "error").length} error ·{" "}
            {snapshot.events.filter((e) => e.severity === "warn").length} warn
          </div>
        </div>
      </div>

      {/* Doctor & Interface Probes */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Panel>
          <PanelHeader>
            <div className="flex items-center gap-2">
              <Stethoscope className="h-4 w-4 text-[var(--text-secondary)]" aria-hidden="true" />
              <PanelTitle>Backend Health &amp; Doctor Checks</PanelTitle>
            </div>
            {snapshot.doctor ? (
              <Badge tone={snapshot.doctor.ok ? "ok" : "error"}>
                {snapshot.doctor.ok ? "Checks OK" : "Action Needed"}
              </Badge>
            ) : (
              <Badge tone="neutral">Not run</Badge>
            )}
          </PanelHeader>
          <PanelBody className="divide-y divide-[var(--border-subtle)] p-0">
            {!snapshot.doctor ? (
              <div className="p-6 text-center text-xs text-[var(--text-muted)]">
                {canDoctor
                  ? "Doctor has not run yet — click Run Doctor to inspect Windows toolchain and adapter checks."
                  : "Doctor checks are unavailable until the backend is connected."}
              </div>
            ) : (
              <>
                {runtimeDoctorChecks.map(renderDoctorCheck)}
                {devDoctorChecks.length > 0 ? (
                  <div className="bg-[var(--bg-recessed)]/60 px-4 py-2 text-[11px] font-medium text-[var(--text-muted)]">
                    Developer Toolchain Checks ({devDoctorChecks.length})
                  </div>
                ) : null}
                {devDoctorChecks.map(renderDoctorCheck)}
              </>
            )}
          </PanelBody>
        </Panel>

        <Panel>
          <PanelHeader>
            <div className="flex items-center gap-2">
              <Activity className="h-4 w-4 text-[var(--text-secondary)]" aria-hidden="true" />
              <PanelTitle>Interface-Bound TCP Probes &amp; Path Health</PanelTitle>
            </div>
            {snapshot.probes ? (
              <span className="text-xs tabular-nums text-[var(--text-secondary)]">
                {snapshot.probes.summary.succeeded}/{snapshot.probes.summary.total} passed
              </span>
            ) : null}
          </PanelHeader>
          <PanelBody className="p-0">
            {!snapshot.probes || snapshot.probes.results.length === 0 ? (
              <div className="p-6 text-center text-xs text-[var(--text-muted)]">
                No probe results available — run interface probes to verify IP_UNICAST_IF / IPV6_UNICAST_IF binding.
              </div>
            ) : (
              <div className="overflow-x-auto">
                <table className="w-full text-left text-xs">
                  <thead className="border-b border-[var(--border-subtle)] bg-[var(--bg-recessed)] text-[var(--text-secondary)]">
                    <tr>
                      <th className="px-4 py-2 font-medium">Adapter</th>
                      <th className="px-3 py-2 font-medium">Target</th>
                      <th className="px-3 py-2 font-medium">Socket Option</th>
                      <th className="px-4 py-2 font-medium text-right">Outcome</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-[var(--border-subtle)]">
                    {snapshot.probes.results.map((res, idx) => (
                      <tr key={`${res.interface_index}-${res.family}-${idx}`}>
                        <td className="px-4 py-2 font-medium text-[var(--text-primary)]">
                          {res.interface_alias}
                        </td>
                        <td className="px-3 py-2 font-mono text-[var(--text-secondary)]">
                          {res.target}
                        </td>
                        <td className="px-3 py-2 font-mono text-[11px] text-[var(--text-muted)]">
                          {res.socket_option}
                        </td>
                        <td className="px-4 py-2 text-right tabular-nums">
                          {res.success ? (
                            <span className="text-[var(--status-ok)] font-medium">
                              {res.latency_us !== null
                                ? `${(res.latency_us / 1000).toFixed(1)} ms`
                                : "OK"}
                            </span>
                          ) : (
                            <span className="text-[var(--status-error)] font-medium">
                              {res.error ?? "Failed"}
                            </span>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}

            {/* Path health table */}
            {snapshot.paths.length > 0 ? (
              <div className="border-t border-[var(--border-subtle)] p-4 space-y-2">
                <div className="text-xs font-medium text-[var(--text-primary)]">
                  Scheduler Path Health Telemetry
                </div>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {snapshot.paths
                    .filter((p) => p.bonding_state !== "excluded")
                    .map((p) => (
                      <div
                        key={p.adapter_luid}
                        className="flex items-center justify-between rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3 py-2 text-xs"
                      >
                        <div>
                          <div className="font-medium text-[var(--text-primary)]">{p.name}</div>
                          <div className="text-[11px] tabular-nums text-[var(--text-muted)]">
                            SRTT {formatLatencyMs(p.srtt_ms)} · Q-delay {formatLatencyMs(p.queue_delay_ms)}
                          </div>
                        </div>
                        <PathStateBadge state={p.bonding_state} />
                      </div>
                    ))}
                </div>
              </div>
            ) : null}
          </PanelBody>
        </Panel>
      </div>

      {/* Adapter Discovery & Default Routes */}
      <Panel>
        <PanelHeader>
          <PanelTitle>Adapter Discovery Results</PanelTitle>
          <span className="text-xs text-[var(--text-muted)]">
            {snapshot.discovery
              ? `${snapshot.discovery.adapters.length} adapters · ${snapshot.discovery.default_routes.length} default routes`
              : "No discovery snapshot"}
          </span>
        </PanelHeader>
        <PanelBody className="p-0">
          {!snapshot.discovery ? (
            <div className="p-6 text-center text-xs text-[var(--text-muted)]">
              Discovery results unavailable.
            </div>
          ) : snapshot.discovery.adapters.length === 0 ? (
            <div className="p-6 text-center text-xs text-[var(--text-muted)]">
              No Windows adapters reported in discovery snapshot.
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-xs">
                <thead className="border-b border-[var(--border-subtle)] bg-[var(--bg-recessed)] text-[var(--text-secondary)]">
                  <tr>
                    <th className="px-4 py-2 font-medium">Adapter</th>
                    <th className="px-3 py-2 font-medium">ifIndex / LUID</th>
                    <th className="px-3 py-2 font-medium">Class (Confidence)</th>
                    <th className="px-4 py-2 font-medium">PnP &amp; Discovery Evidence</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-[var(--border-subtle)]">
                  {snapshot.discovery.adapters.map((a) => (
                    <tr key={a.luid}>
                      <td className="px-4 py-2.5">
                        <div className="font-medium text-[var(--text-primary)]">{a.name}</div>
                        <div className="text-[11px] text-[var(--text-muted)]">{a.description}</div>
                      </td>
                      <td className="px-3 py-2.5 font-mono text-[11px] text-[var(--text-secondary)]">
                        <div>ifIndex {a.if_index}</div>
                        <div>{a.luid}</div>
                      </td>
                      <td className="px-3 py-2.5">
                        <Badge tone={a.classification.confidence === "manual" ? "accent" : "neutral"}>
                          {a.classification.class} ({a.classification.confidence})
                        </Badge>
                      </td>
                      <td className="px-4 py-2.5">
                        <div className="flex flex-wrap gap-1 max-w-[340px]">
                          {a.classification.evidence.map((ev, i) => (
                            <span
                              key={i}
                              className="rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--text-secondary)] break-all"
                            >
                              {ev.kind}={ev.detail}
                            </span>
                          ))}
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </PanelBody>
      </Panel>

      {/* Logs & Integration Test Status */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <Panel className="lg:col-span-7">
          <PanelHeader>
            <PanelTitle>Structured Logs (Redacted)</PanelTitle>
            <div className="flex items-center gap-1" role="group" aria-label="Filter logs">
              {(["all", "warn", "error"] as const).map((sev) => (
                <button
                  key={sev}
                  type="button"
                  aria-pressed={logSeverity === sev}
                  onClick={() => setLogSeverity(sev)}
                  className={`rounded px-2 py-0.5 text-xs capitalize cursor-pointer ${
                    logSeverity === sev
                      ? "bg-[var(--bg-elevated)] font-medium text-[var(--text-primary)] border border-[var(--border-subtle)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {sev}
                </button>
              ))}
            </div>
          </PanelHeader>
          <PanelBody className="max-h-64 overflow-y-auto bg-[var(--bg-recessed)] font-mono text-[11px] space-y-1.5">
            {logs.length === 0 ? (
              <div className="text-[var(--text-muted)]">No log entries for selected filter.</div>
            ) : (
              logs.map((evt) => (
                <div key={evt.id} className="flex gap-2 leading-relaxed">
                  <span className="text-[var(--text-muted)] shrink-0">
                    {formatTimestampTime(evt.timestamp_utc)}
                  </span>
                  <span
                    className={`uppercase shrink-0 w-11 ${
                      evt.severity === "error"
                        ? "text-[var(--status-error)]"
                        : evt.severity === "warn"
                          ? "text-[var(--status-warn)]"
                          : "text-[var(--accent-primary)]"
                    }`}
                  >
                    [{evt.severity}]
                  </span>
                  <span className="text-[var(--text-secondary)] shrink-0">[{evt.component}]</span>
                  <span className="text-[var(--text-primary)] break-words">{evt.message}</span>
                </div>
              ))
            )}
          </PanelBody>
        </Panel>

        <Panel className="lg:col-span-5">
          <PanelHeader>
            <div className="flex items-center gap-2">
              <ShieldCheck className="h-4 w-4 text-[var(--text-secondary)]" aria-hidden="true" />
              <PanelTitle>Backend Capability &amp; Security Posture</PanelTitle>
            </div>
            <Badge tone="neutral">
              {capabilities?.backend_version ? `v${capabilities.backend_version}` : "No service"}
            </Badge>
          </PanelHeader>
          <PanelBody className="space-y-3 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3 py-2 text-[11px] text-[var(--text-secondary)]">
              <span>
                Protocol v<strong className="text-[var(--text-primary)]">{capabilities?.protocol_version ?? 1}</strong> ·{" "}
                Paths:{" "}
                <strong className="text-[var(--text-primary)]">
                  {capabilities?.max_paths_supported ? `Max ${capabilities.max_paths_supported}` : "Dynamic / Unbound"}
                </strong>
              </span>
              <span className="font-mono">{capabilities?.adapter_id ?? "unknown"}</span>
            </div>

            {featureFlags.length > 0 ? (
              <div className="flex flex-wrap gap-1.5" role="group" aria-label="Runtime capability flags">
                {featureFlags.map(([label, enabled]) => (
                  <Badge key={label} tone={enabled ? "ok" : "muted"}>
                    {label}: {enabled ? "On" : "Off"}
                  </Badge>
                ))}
              </div>
            ) : null}

            <div className="space-y-2">
              {securityPosture.map((row) => (
                <div
                  key={row.id}
                  className="rounded border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3 py-2 space-y-1"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-medium text-[var(--text-primary)]">{row.label}</span>
                    <Badge tone={row.tone} className="whitespace-normal">
                      {row.status}
                    </Badge>
                  </div>
                  <p className="text-[11px] text-[var(--text-secondary)] leading-snug [overflow-wrap:anywhere]">
                    {row.detail}
                  </p>
                </div>
              ))}
            </div>
          </PanelBody>
        </Panel>
      </div>
    </div>
  );
}
