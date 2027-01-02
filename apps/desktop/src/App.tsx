import { lazy, Suspense, useState } from "react";
import {
  Activity,
  AlertTriangle,
  BarChart3,
  Cable,
  CheckCircle2,
  Copy,
  Download,
  LayoutDashboard,
  Moon,
  Power,
  PowerOff,
  RefreshCw,
  Settings,
  Sun,
  X,
} from "lucide-react";
import { isTauriRuntime } from "@/adapters/tauri-ipc";
import type { DemoScenarioId } from "@/adapters/types";
import { ErrorBoundary } from "@/components/shared/ErrorBoundary";
import {
  EvidenceSourceBadge,
  LifecycleBadge,
  ScreenLoadingPanel,
} from "@/components/shared/StatusHelpers";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { SelectField } from "@/components/ui/input";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { AppStateProvider, useAppState } from "@/context/AppStateContext";
import type { EvidenceSource } from "@/contracts/backend";
import { hasEdits } from "@/lib/settings";
import { lifecycleLabel } from "@/lib/format";
import { getTruthBannerState } from "@/lib/telemetry";
import { OverviewScreen } from "@/screens/OverviewScreen";

const ConnectionsScreen = lazy(() =>
  import("@/screens/ConnectionsScreen").then((m) => ({ default: m.ConnectionsScreen })),
);
const AnalyticsScreen = lazy(() =>
  import("@/screens/AnalyticsScreen").then((m) => ({ default: m.AnalyticsScreen })),
);
const SettingsScreen = lazy(() =>
  import("@/screens/SettingsScreen").then((m) => ({ default: m.SettingsScreen })),
);
const DiagnosticsScreen = lazy(() =>
  import("@/screens/DiagnosticsScreen").then((m) => ({ default: m.DiagnosticsScreen })),
);

export type ScreenId = "overview" | "connections" | "analytics" | "settings" | "diagnostics";

const NAV_ITEMS: Array<{
  id: ScreenId;
  group: "core" | "system";
  label: string;
  subtitle: string;
  icon: typeof LayoutDashboard;
}> = [
  {
    id: "overview",
    group: "core",
    label: "Overview",
    subtitle: "Combined throughput, active path pool, server state, and recent events.",
    icon: LayoutDashboard,
  },
  {
    id: "connections",
    group: "core",
    label: "Connections",
    subtitle: "Discovered physical and virtual interfaces, priorities, and manual overrides.",
    icon: Cable,
  },
  {
    id: "analytics",
    group: "core",
    label: "Analytics",
    subtitle: "Bandwidth history, per-network throughput, latency, loss, and availability.",
    icon: BarChart3,
  },
  {
    id: "settings",
    group: "system",
    label: "Settings",
    subtitle: "Bonding policy, MTU, data caps, server configuration, and preferences.",
    icon: Settings,
  },
  {
    id: "diagnostics",
    group: "system",
    label: "Diagnostics",
    subtitle: "Adapter discovery, doctor checks, interface probes, logs, and bundle export.",
    icon: Activity,
  },
];

function DesktopShell() {
  const [activeScreen, setActiveScreen] = useState<ScreenId>("overview");
  const [copyStatus, setCopyStatus] = useState<"idle" | "copied" | "failed">("idle");
  const {
    adapterMode,
    adapterDescriptors,
    demoScenarios,
    demoScenario,
    analyticsWindowSeconds,
    capabilities,
    snapshot,
    loading,
    actionPending,
    error,
    canRetryError,
    theme,
    connectPlan,
    diagnosticsPreview,
    settingsEdits,
    sessionPossible,
    connecting,
    canConnect,
    canDisconnect,
    switchAdapterMode,
    recheckBackend,
    retryLastAction,
    switchDemoScenario,
    requestConnectPlan,
    cancelConnectPlan,
    confirmConnect,
    disconnect,
    closeDiagnosticsPreview,
    setTheme,
    clearError,
  } = useAppState();

  const currentNav = NAV_ITEMS.find((n) => n.id === activeScreen) ?? NAV_ITEMS[0];
  const lifecycle = snapshot?.connection.lifecycle ?? "unavailable";
  const evidenceSource: EvidenceSource | null | undefined =
    snapshot?.evidence_source ?? capabilities?.evidence_source;
  const banner = getTruthBannerState({
    evidenceSource,
    loading,
    hasSnapshot: Boolean(snapshot),
    stale: snapshot?.freshness.stale,
    staleNote: snapshot?.freshness.note,
    unavailableReason: capabilities?.unavailable_reason,
    tunnelUnavailable:
      lifecycle === "unavailable" &&
      evidenceSource === "local" &&
      Boolean(capabilities?.features.discovery) &&
      !capabilities?.features.tunnel_control,
  });

  const isTransitioning =
    lifecycle === "handshaking" ||
    lifecycle === "discovering" ||
    lifecycle === "reconnecting" ||
    lifecycle === "disconnecting";
  const showDisconnect = sessionPossible || connecting;
  const tunnelEnabled = Boolean(capabilities?.features.tunnel_control);
  const tauriHostDetected = isTauriRuntime();

  const handleDownloadDiagnostics = () => {
    if (!diagnosticsPreview) return;
    const blob = new Blob([diagnosticsPreview.json_preview], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = diagnosticsPreview.filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  };

  const handleCopyDiagnostics = async () => {
    if (!diagnosticsPreview) return;
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("Clipboard unavailable");
      }
      await navigator.clipboard.writeText(diagnosticsPreview.json_preview);
      setCopyStatus("copied");
      window.setTimeout(() => setCopyStatus("idle"), 2500);
    } catch {
      setCopyStatus("failed");
    }
  };

  const bannerClasses =
    banner.tone === "ok"
      ? "border-[color-mix(in_srgb,var(--status-ok)_35%,transparent)] bg-[var(--status-ok-soft)]"
      : banner.tone === "warn"
        ? "border-[color-mix(in_srgb,var(--status-warn)_35%,transparent)] bg-[var(--status-warn-soft)]"
        : banner.tone === "error"
          ? "border-[color-mix(in_srgb,var(--status-error)_40%,transparent)] bg-[var(--status-error-soft)]"
          : "border-[var(--border-subtle)] bg-[var(--bg-elevated)]";

  const renderNavItem = (item: (typeof NAV_ITEMS)[number]) => {
    const Icon = item.icon;
    const active = activeScreen === item.id;
    const unsaved = item.id === "settings" && hasEdits(settingsEdits);
    const wanCount =
      item.id === "connections" && snapshot
        ? snapshot.paths.filter((p) => p.bonding_state !== "excluded").length
        : null;
    return (
      <Tooltip key={item.id}>
        <TooltipTrigger asChild>
          <button
            type="button"
            aria-label={unsaved ? `${item.label}, unsaved changes` : item.label}
            aria-current={active ? "page" : undefined}
            onClick={() => setActiveScreen(item.id)}
            className={`group relative flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 text-[13px] font-medium transition-colors cursor-pointer ${
              active
                ? "bg-[var(--accent-soft)] text-[var(--accent-primary)] font-semibold before:absolute before:left-0 before:top-1.5 before:bottom-1.5 before:w-0.5 before:rounded-full before:bg-[var(--accent-primary)]"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Icon
              className={`h-4 w-4 shrink-0 transition-colors ${
                active
                  ? "text-[var(--accent-primary)]"
                  : "text-[var(--text-muted)] group-hover:text-[var(--text-primary)]"
              }`}
              aria-hidden="true"
            />
            <span className="hidden md:inline truncate">{item.label}</span>
            {unsaved ? (
              <span
                aria-hidden="true"
                className="ml-auto h-2 w-2 shrink-0 rounded-full bg-[var(--status-warn)]"
              />
            ) : wanCount !== null && wanCount > 0 ? (
              <span
                aria-hidden="true"
                className="hidden md:inline-flex ml-auto items-center rounded-md border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-1.5 py-0.5 text-[10px] font-semibold tabular-nums text-[var(--text-secondary)]"
              >
                {wanCount}
              </span>
            ) : null}
          </button>
        </TooltipTrigger>
        <TooltipContent side="right">
          <span className="block font-medium text-[var(--text-primary)]">{item.label}</span>
          <span className="block text-[11px] text-[var(--text-secondary)]">{item.subtitle}</span>
        </TooltipContent>
      </Tooltip>
    );
  };

  return (
    <div className="flex h-screen overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      <div role="status" className="sr-only" data-testid="connection-announcement">
        {snapshot
          ? `Connection: ${lifecycleLabel(lifecycle)}${
              snapshot.freshness.stale && lifecycle !== "unavailable" ? ". Showing old data." : ""
            }`
          : ""}
      </div>

      {/* Full-Height Sidebar Rail (21st.dev DashboardSidebar layout) */}
      <aside
        aria-label="Primary navigation"
        className="flex w-16 md:w-56 shrink-0 flex-col justify-between overflow-y-auto border-r border-[var(--border-subtle)] bg-[var(--bg-rail)]"
      >
        <div>
          <div className="flex h-14 items-center gap-2.5 border-b border-[var(--border-subtle)] px-3.5 md:px-4">
            <img src="/icon.svg" alt="" className="h-7 w-7 shrink-0 rounded-md" />
            <div className="hidden md:block min-w-0">
              <div className="text-sm font-semibold tracking-tight leading-tight text-[var(--text-primary)]">
                MultiLink
              </div>
              <div className="text-[11px] text-[var(--text-muted)] truncate">
                {tauriHostDetected ? "Desktop Console" : "UI Preview"}
              </div>
            </div>
          </div>

          <nav className="p-2.5 space-y-4">
            <div className="space-y-1">
              <div className="hidden md:block px-2.5 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
                Network
              </div>
              {NAV_ITEMS.filter((i) => i.group === "core").map(renderNavItem)}
            </div>

            <div className="space-y-1">
              <div className="hidden md:block px-2.5 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
                System
              </div>
              {NAV_ITEMS.filter((i) => i.group === "system").map(renderNavItem)}
            </div>
          </nav>
        </div>

        <div className="border-t border-[var(--border-subtle)] p-2.5 space-y-2">
          <div className="hidden md:block rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 py-2 text-[11px] text-[var(--text-muted)] space-y-1">
            <div className="flex items-center justify-between">
              <span>Protocol v{capabilities?.protocol_version ?? 1}</span>
              <span className="tabular-nums">
                {capabilities?.max_paths_supported
                  ? `Max ${capabilities.max_paths_supported} paths`
                  : "Dynamic"}
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span>History</span>
              <span className="tabular-nums">{Math.round(analyticsWindowSeconds / 60)}m window</span>
            </div>
          </div>

          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="sm"
                className="w-full justify-center md:justify-start"
                aria-label={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
                onClick={() => setTheme(theme === "dark" ? "light" : "dark")}
              >
                {theme === "dark" ? (
                  <Sun className="h-4 w-4 shrink-0" aria-hidden="true" />
                ) : (
                  <Moon className="h-4 w-4 shrink-0" aria-hidden="true" />
                )}
                <span className="hidden md:inline">
                  {theme === "dark" ? "Light Theme" : "Dark Theme"}
                </span>
              </Button>
            </TooltipTrigger>
            <TooltipContent side="right">
              Switch to {theme === "dark" ? "light" : "dark"} theme
            </TooltipContent>
          </Tooltip>
        </div>
      </aside>

      {/* Main Workspace Column */}
      <div className="flex flex-1 min-w-0 flex-col">
        {/* Truth / Evidence Mode Banner driven strictly by snapshot evidence_source */}
        <div
          role="region"
          aria-label="Backend data source status"
          className={`flex flex-wrap items-center justify-between gap-2 border-b px-3 py-1.5 text-xs sm:px-5 lg:flex-nowrap ${bannerClasses}`}
        >
          <div className="flex min-w-0 basis-full items-center gap-2 sm:basis-auto sm:flex-1">
            {banner.tone === "ok" ? (
              <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]" aria-hidden="true" />
            ) : (
              <AlertTriangle
                className={`h-3.5 w-3.5 shrink-0 ${
                  banner.tone === "warn"
                    ? "text-[var(--status-warn)]"
                    : banner.tone === "error"
                      ? "text-[var(--status-error)]"
                      : "text-[var(--text-secondary)]"
                }`}
                aria-hidden="true"
              />
            )}
            <span className="truncate font-medium" title={banner.detail ?? banner.summary}>
              <strong>{banner.badge}:</strong> {banner.summary}
            </span>
          </div>

          <div className="flex min-w-0 max-w-full flex-wrap items-center gap-1.5 sm:shrink-0">
            {evidenceSource === "unavailable" && !loading ? (
              <Button
                variant="outline"
                size="sm"
                className="h-7 px-2 text-xs bg-[var(--bg-surface)]"
                onClick={() => void recheckBackend()}
              >
                <RefreshCw className="h-3 w-3" aria-hidden="true" />
                <span>Recheck</span>
              </Button>
            ) : null}

            {demoScenarios.length > 0 ? (
              <SelectField
                aria-label="Demo scenario"
                value={demoScenario}
                onChange={(e) => void switchDemoScenario(e.target.value as DemoScenarioId)}
                className="h-7 min-w-0 max-w-full sm:max-w-[205px] px-2 text-xs bg-[var(--bg-surface)]"
              >
                {demoScenarios.map((sc) => (
                  <option key={sc.id} value={sc.id}>
                    {sc.label}
                  </option>
                ))}
              </SelectField>
            ) : null}

            {adapterDescriptors.length > 1 ? (
              <SelectField
                aria-label="Backend data adapter"
                value={adapterMode}
                disabled={adapterMode !== "demo" && showDisconnect}
                title={
                  adapterMode !== "demo" && showDisconnect
                    ? "Disconnect the current session before changing the data source"
                    : undefined
                }
                onChange={(e) => void switchAdapterMode(e.target.value as "demo" | "tauri-ipc")}
                className="h-7 min-w-0 max-w-full sm:max-w-[175px] px-2 text-xs bg-[var(--bg-surface)]"
              >
                {adapterDescriptors.map((desc) => (
                  <option key={desc.mode} value={desc.mode}>
                    {desc.label}
                  </option>
                ))}
              </SelectField>
            ) : null}
          </div>
        </div>

        {/* Workspace Command Header */}
        <header className="flex min-h-14 shrink-0 flex-wrap items-center justify-between gap-x-4 gap-y-1.5 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-2 sm:px-5">
          <div className="min-w-0">
            <h1 className="text-base font-semibold tracking-tight text-[var(--text-primary)] truncate">
              {currentNav.label}
            </h1>
            <p className="hidden sm:block text-xs text-[var(--text-secondary)] truncate">
              {currentNav.subtitle}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {snapshot ? (
              <>
                <EvidenceSourceBadge source={snapshot.evidence_source} />
                <LifecycleBadge state={snapshot.connection.lifecycle} />
                {snapshot.freshness.stale && lifecycle !== "unavailable" ? (
                  <Badge tone="warn">Last known</Badge>
                ) : null}
              </>
            ) : null}

            {showDisconnect ? (
              <Button
                variant="destructive"
                size="sm"
                disabled={!canDisconnect}
                onClick={() => void disconnect()}
              >
                <PowerOff className="h-3.5 w-3.5" aria-hidden="true" />
                <span>
                  {actionPending === "disconnect" || lifecycle === "disconnecting"
                    ? "Disconnecting..."
                    : connecting ||
                        lifecycle === "discovering" ||
                        lifecycle === "handshaking" ||
                        lifecycle === "reconnecting"
                      ? "Cancel Connect"
                      : lifecycle === "error"
                        ? "Reset Session"
                        : "Disconnect"}
                </span>
              </Button>
            ) : (
              <Button
                variant="default"
                size="sm"
                disabled={!canConnect || Boolean(connectPlan) || actionPending === "plan"}
                title={
                  tunnelEnabled
                    ? "Review connection dry-run plan and connect"
                    : "Connect is disabled until Rust backend is connected"
                }
                onClick={() => void requestConnectPlan()}
              >
                <Power className="h-3.5 w-3.5" aria-hidden="true" />
                <span>
                  {!tunnelEnabled
                    ? "Connect Unavailable"
                    : isTransitioning || actionPending === "plan"
                      ? "Preparing..."
                      : "Connect"}
                </span>
              </Button>
            )}
          </div>
        </header>

        {/* Error Alert Banner */}
        {error ? (
          <div
            role="alert"
            className="mx-3 sm:mx-5 mt-3 flex items-start justify-between gap-3 rounded-lg border border-[color-mix(in_srgb,var(--status-error)_45%,transparent)] bg-[var(--status-error-soft)] px-4 py-2.5 text-xs"
          >
            <div>
              <div className="font-semibold text-[var(--text-primary)]">
                [{error.code}] {error.message}
              </div>
              {error.action_hint ? (
                <div className="mt-0.5 text-[var(--text-secondary)]">{error.action_hint}</div>
              ) : null}
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              {canRetryError ? (
                <Button
                  variant="outline"
                  size="sm"
                  className="h-7 px-2 text-xs"
                  onClick={() => void retryLastAction()}
                >
                  <RefreshCw className="h-3 w-3" aria-hidden="true" />
                  <span>Retry</span>
                </Button>
              ) : null}
              <button
                type="button"
                aria-label="Dismiss error"
                onClick={clearError}
                className="rounded p-1 text-[var(--text-secondary)] hover:bg-[var(--bg-elevated)] cursor-pointer"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        ) : null}

        <main className="flex-1 overflow-y-auto p-3 sm:p-5">
          <ErrorBoundary
            key={activeScreen}
            title="This screen could not be shown"
            detail="The other screens and the Disconnect button still work."
          >
            <Suspense fallback={<ScreenLoadingPanel label="Loading screen view..." />}>
              {activeScreen === "overview" ? <OverviewScreen onNavigate={setActiveScreen} /> : null}
              {activeScreen === "connections" ? (
                <ConnectionsScreen onNavigate={setActiveScreen} />
              ) : null}
              {activeScreen === "analytics" ? <AnalyticsScreen /> : null}
              {activeScreen === "settings" ? <SettingsScreen onNavigate={setActiveScreen} /> : null}
              {activeScreen === "diagnostics" ? <DiagnosticsScreen /> : null}
            </Suspense>
          </ErrorBoundary>
        </main>
      </div>

      {/* Connect Confirmation Dialog (Dry-Run Preview FR-049/FR-064) */}
      <Dialog open={Boolean(connectPlan)} onOpenChange={(open) => !open && cancelConnectPlan()}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Confirm Multi-WAN Tunnel Connection</DialogTitle>
            <DialogDescription>
              Review the planned network changes and selected interfaces before starting the tunnel.
            </DialogDescription>
          </DialogHeader>

          {connectPlan ? (
            <div className="space-y-3 text-xs">
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={connectPlan.simulated_only ? "warn" : "info"}>
                  {connectPlan.simulated_only
                    ? "Simulation Only (No Windows Changes)"
                    : connectPlan.requires_elevation
                      ? "Privileged Windows Service Plan"
                      : "Dry-Run Plan"}
                </Badge>
              </div>
              {connectPlan.warnings.map((w, idx) => (
                <div
                  key={idx}
                  className="rounded-lg border border-[color-mix(in_srgb,var(--status-warn)_45%,transparent)] bg-[var(--status-warn-soft)] p-2.5 text-[var(--text-primary)]"
                >
                  {w}
                </div>
              ))}

              <div>
                <div className="mb-1.5 font-medium text-[var(--text-primary)]">
                  Selected Interfaces ({connectPlan.selected_paths.length})
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {connectPlan.selected_paths.map((p) => (
                    <span
                      key={`${p.name}-${p.if_index}`}
                      className="rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2 py-1 text-[11px]"
                    >
                      {p.name} (P{p.priority}
                      {p.backup ? ", backup" : ""})
                    </span>
                  ))}
                </div>
              </div>

              <div>
                <div className="mb-1.5 font-medium text-[var(--text-primary)]">Planned Actions</div>
                <ul className="space-y-1.5">
                  {connectPlan.planned_actions.map((act, idx) => (
                    <li
                      key={idx}
                      className="rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2.5 py-1.5"
                    >
                      <span className="font-mono text-[10px] uppercase text-[var(--accent-primary)] mr-2">
                        [{act.category}]
                      </span>
                      <span>{act.description}</span>
                    </li>
                  ))}
                </ul>
              </div>

              <p className="text-[11px] text-[var(--text-secondary)]">
                Rollback: {connectPlan.rollback_summary}
              </p>
            </div>
          ) : null}

          <DialogFooter>
            <Button variant="outline" size="sm" onClick={cancelConnectPlan}>
              Cancel
            </Button>
            <Button
              size="sm"
              disabled={actionPending === "connect"}
              onClick={() => void confirmConnect()}
            >
              {actionPending === "connect" ? "Connecting..." : "Confirm & Start"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* Redacted Diagnostic Bundle Preview Modal (FR-072) */}
      <Dialog
        open={Boolean(diagnosticsPreview)}
        onOpenChange={(open) => {
          if (!open) {
            setCopyStatus("idle");
            closeDiagnosticsPreview();
          }
        }}
      >
        <DialogContent className="w-[min(94vw,680px)]">
          <DialogHeader>
            <DialogTitle>Redacted Diagnostic Bundle Preview</DialogTitle>
            <DialogDescription>
              Review the exact contents below before saving. Private keys, PSKs, MAC addresses, and raw PnP serials are excluded.
            </DialogDescription>
          </DialogHeader>

          {diagnosticsPreview ? (
            <div className="space-y-3 text-xs">
              <div className="flex flex-wrap gap-1.5">
                {diagnosticsPreview.redacted_fields.map((field) => (
                  <span
                    key={field}
                    className="rounded-md border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2 py-0.5 font-mono text-[11px] text-[var(--text-secondary)]"
                  >
                    redacted: {field}
                  </span>
                ))}
              </div>
              <pre className="max-h-72 overflow-auto rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-3 font-mono text-[11px] text-[var(--text-primary)]">
                {diagnosticsPreview.json_preview}
              </pre>
            </div>
          ) : null}

          <DialogFooter className="items-center">
            {copyStatus === "copied" ? (
              <span role="status" className="mr-auto text-xs text-[var(--status-ok)]">
                Copied redacted JSON to clipboard.
              </span>
            ) : copyStatus === "failed" ? (
              <span role="status" className="mr-auto text-xs text-[var(--status-warn)]">
                Clipboard blocked — use Download JSON instead.
              </span>
            ) : null}
            <Button
              variant="outline"
              size="sm"
              onClick={() => void handleCopyDiagnostics()}
            >
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{copyStatus === "copied" ? "Copied JSON" : "Copy JSON"}</span>
            </Button>
            <Button size="sm" onClick={handleDownloadDiagnostics}>
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Download JSON</span>
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

export default function App() {
  return (
    <TooltipProvider delayDuration={250}>
      <AppStateProvider>
        <DesktopShell />
      </AppStateProvider>
    </TooltipProvider>
  );
}
