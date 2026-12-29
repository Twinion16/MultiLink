import {
  Bluetooth,
  Cable,
  Cpu,
  Globe,
  HardDrive,
  ShieldAlert,
  Smartphone,
  Wifi,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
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
  return <Badge tone={tone}>{bondingStateLabel(state)}</Badge>;
}

export function LifecycleBadge({ state }: { state: ConnectionLifecycleState }) {
  const tone =
    state === "connected"
      ? "ok"
      : state === "degraded" ||
          state === "handshaking" ||
          state === "discovering" ||
          state === "reconnecting" ||
          state === "disconnecting"
        ? "warn"
        : state === "error" || state === "unavailable"
          ? "error"
          : "neutral";
  return <Badge tone={tone}>{lifecycleLabel(state)}</Badge>;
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
