import type { AdapterClass, BondingPathState, ConnectionLifecycleState, EvidenceSource } from "@/contracts/backend";

export function formatMbps(bps: number | null | undefined, digits = 1): string {
  if (bps === null || bps === undefined || !Number.isFinite(bps)) {
    return "—";
  }
  const mbps = bps / 1_000_000;
  if (mbps >= 100) {
    return `${mbps.toFixed(0)} Mbps`;
  }
  if (mbps >= 10) {
    return `${mbps.toFixed(1)} Mbps`;
  }
  return `${mbps.toFixed(digits)} Mbps`;
}

export function formatSpeedParts(bps: number | null | undefined): { value: string; unit: string } {
  if (bps === null || bps === undefined || !Number.isFinite(bps)) {
    return { value: "—", unit: "Mbps" };
  }
  if (bps < 1_000_000 && bps > 0) {
    return { value: (bps / 1_000).toFixed(0), unit: "Kbps" };
  }
  const mbps = bps / 1_000_000;
  return {
    value: mbps >= 100 ? mbps.toFixed(0) : mbps >= 10 ? mbps.toFixed(1) : mbps.toFixed(2),
    unit: "Mbps",
  };
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes)) {
    return "—";
  }
  if (bytes === 0) {
    return "0 B";
  }
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx++;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(val >= 10 ? 1 : 2)} ${units[idx]}`;
}

export function formatLatencyMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) {
    return "—";
  }
  return ms >= 100 ? `${ms.toFixed(0)} ms` : `${ms.toFixed(1)} ms`;
}

export function formatPercent(pct: number | null | undefined, digits = 2): string {
  if (pct === null || pct === undefined || !Number.isFinite(pct)) {
    return "—";
  }
  return `${pct.toFixed(digits)}%`;
}

export function formatDuration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds) || seconds < 0) {
    return "—";
  }
  const total = Math.floor(seconds);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  if (h > 0) {
    return `${h}h ${String(m).padStart(2, "0")}m ${String(s).padStart(2, "0")}s`;
  }
  if (m > 0) {
    return `${m}m ${String(s).padStart(2, "0")}s`;
  }
  return `${s}s`;
}

export function formatTimestampTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return date.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

export function adapterClassLabel(cls: AdapterClass): string {
  switch (cls) {
    case "wifi":
      return "Wi-Fi";
    case "ethernet":
      return "Ethernet";
    case "usb_tether":
      return "USB Tether";
    case "bluetooth":
      return "Bluetooth PAN";
    case "virtual":
      return "Virtual";
    case "loopback":
      return "Loopback";
    case "tunnel":
      return "Tunnel";
    case "other":
      return "Other";
  }
}

export function bondingStateLabel(state: BondingPathState): string {
  switch (state) {
    case "ready":
      return "Ready";
    case "degraded":
      return "Degraded";
    case "suspect":
      return "Suspect";
    case "dead":
      return "Dead";
    case "backup":
      return "Backup";
    case "standby":
      return "Standby";
    case "excluded":
      return "Excluded";
  }
}

export function lifecycleLabel(state: ConnectionLifecycleState): string {
  switch (state) {
    case "disconnected":
      return "Disconnected";
    case "discovering":
      return "Discovering";
    case "handshaking":
      return "Handshaking";
    case "connected":
      return "Connected";
    case "degraded":
      return "Degraded";
    case "reconnecting":
      return "Reconnecting";
    case "disconnecting":
      return "Disconnecting";
    case "error":
      return "Error";
    case "unavailable":
      return "Backend Unavailable";
  }
}

export function evidenceSourceLabel(source: EvidenceSource): string {
  switch (source) {
    case "demo":
      return "DEMO DATA";
    case "simulated":
      return "SIMULATED";
    case "local":
      return "LOCAL (SHARED UPLINK)";
    case "field":
      return "LIVE FIELD";
    case "unavailable":
      return "UNAVAILABLE";
  }
}
