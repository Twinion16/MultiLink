import type { ReactNode } from "react";
import {
  Bluetooth,
  Cable,
  Cpu,
  Globe,
  HardDrive,
  Loader2,
  RefreshCw,
  ShieldAlert,
  Smartphone,
  Wifi,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Panel, PanelBody } from "@/components/ui/panel";
import { Status, StatusIndicator, StatusLabel } from "@/components/ui/status";
import type {
  AdapterClass,
  BondingPathState,
  ConnectionLifecycleState,
  DoctorStatus,
  EvidenceSource,
} from "@/contracts/backend";
import { bondingStateLabel, evidenceSourceLabel, lifecycleLabel } from "@/lib/format";

export function AdapterClassIcon({
  adapterClass,
  className = "h-4 w-4",
}: {
  adapterClass: AdapterClass;
  className?: string;
}) {
  switch (adapterClass) {
    case "wifi":
      return <Wifi className={className} aria-hidden="true" />;
    case "usb_tether":
      return <Smartphone className={className} aria-hidden="true" />;
    case "ethernet":
      return <Cable className={className} aria-hidden="true" />;
    case "bluetooth":
      return <Bluetooth className={className} aria-hidden="true" />;
    case "tunnel":
      return <ShieldAlert className={className} aria-hidden="true" />;
    case "virtual":
      return <Cpu className={className} aria-hidden="true" />;
    case "loopback":
      return <HardDrive className={className} aria-hidden="true" />;
    case "other":
      return <Globe className={className} aria-hidden="true" />;
  }
}

export function PathStateBadge({ state }: { state: BondingPathState }) {
  const tone =
    state === "ready"
      ? "ok"
      : state === "degraded" || state === "suspect"
        ? "warn"
        : state === "dead"
          ? "error"
          : state === "backup"
            ? "accent"
            : "muted";
  return (
    <Status tone={tone}>
      <StatusIndicator />
      <StatusLabel>{bondingStateLabel(state)}</StatusLabel>
    </Status>
  );
}

export function LifecycleBadge({ state }: { state: ConnectionLifecycleState }) {
  const tone =
    state === "connected"
      ? "ok"
      : state === "handshaking" ||
          state === "discovering" ||
          state === "reconnecting" ||
          state === "disconnecting"
        ? "info"
        : state === "degraded"
          ? "warn"
          : state === "error" || state === "unavailable"
            ? "error"
            : "neutral";
  const isTransitioning =
    state === "handshaking" ||
    state === "discovering" ||
    state === "reconnecting" ||
    state === "disconnecting";
  return (
    <Status tone={tone}>
      <StatusIndicator pulse={isTransitioning} />
      <StatusLabel>{lifecycleLabel(state)}</StatusLabel>
    </Status>
  );
}

export function DoctorStatusBadge({ status }: { status: DoctorStatus }) {
  const tone = status === "ok" ? "ok" : status === "warn" ? "warn" : "error";
  return <Badge tone={tone}>{status.toUpperCase()}</Badge>;
}

export function EvidenceSourceBadge({ source }: { source: EvidenceSource }) {
  const tone =
    source === "field"
      ? "ok"
      : source === "demo" || source === "simulated" || source === "local"
        ? "warn"
        : "error";
  return <Badge tone={tone}>{evidenceSourceLabel(source)}</Badge>;
}

export function ScreenLoadingPanel({ label }: { label: string }) {
  return (
    <Panel role="status" aria-busy="true">
      <PanelBody className="flex items-center justify-center gap-3 py-12 text-xs text-[var(--text-secondary)]">
        <Loader2 className="h-4 w-4 animate-spin text-[var(--accent-primary)]" aria-hidden="true" />
        <span>{label}</span>
      </PanelBody>
    </Panel>
  );
}

export function UnavailableStatePanel({
  title,
  detail,
  onRecheck,
  busy = false,
  action,
}: {
  title: string;
  detail: string;
  onRecheck?: () => void;
  busy?: boolean;
  action?: ReactNode;
}) {
  return (
    <Panel>
      <PanelBody className="py-10 text-center space-y-3">
        <p className="text-sm font-semibold text-[var(--text-primary)]">{title}</p>
        <p className="text-xs text-[var(--text-secondary)] max-w-lg mx-auto leading-relaxed">
          {detail}
        </p>
        {onRecheck || action ? (
          <div className="flex flex-wrap items-center justify-center gap-2 pt-1">
            {onRecheck ? (
              <Button variant="secondary" size="sm" disabled={busy} onClick={onRecheck}>
                <RefreshCw
                  className={`h-3.5 w-3.5 ${busy ? "animate-spin" : ""}`}
                  aria-hidden="true"
                />
                <span>Recheck Backend</span>
              </Button>
            ) : null}
            {action}
          </div>
        ) : null}
      </PanelBody>
    </Panel>
  );
}

export function StateNotice({
  tone = "neutral",
  title,
  detail,
  action,
  role,
}: {
  tone?: "neutral" | "info" | "warn" | "error";
  title: string;
  detail: string;
  action?: ReactNode;
  role?: "status" | "alert";
}) {
  const toneClasses =
    tone === "error"
      ? "border-[color-mix(in_srgb,var(--status-error)_40%,transparent)] bg-[var(--status-error-soft)]"
      : tone === "warn"
        ? "border-[color-mix(in_srgb,var(--status-warn)_40%,transparent)] bg-[var(--status-warn-soft)]"
        : tone === "info"
          ? "border-[color-mix(in_srgb,var(--status-info)_35%,transparent)] bg-[var(--status-info-soft)]"
          : "border-[var(--border-subtle)] bg-[var(--bg-recessed)]";

  return (
    <div
      role={role}
      className={`flex flex-wrap items-center justify-between gap-3 rounded-lg border px-4 py-3 text-xs ${toneClasses}`}
    >
      <div className="space-y-0.5 min-w-0">
        <p className="font-semibold text-[var(--text-primary)]">{title}</p>
        <p className="text-[var(--text-secondary)] leading-relaxed">{detail}</p>
      </div>
      {action ? <div className="shrink-0">{action}</div> : null}
    </div>
  );
}
