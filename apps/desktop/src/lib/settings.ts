import type { AppSettings, AppSettingsPatch } from "@/contracts/backend";

const SCALAR_KEYS = [
  "bonding_mode",
  "policy",
  "redundant_copies",
  "reorder_timeout_ms",
  "configured_inner_mtu",
  "fallback_inner_mtu",
  "ipv6_policy",
] as const;

type MutableBackendScalarKey = (typeof SCALAR_KEYS)[number];

function changedFields<T extends object>(from: T, to: T, keys: ReadonlyArray<keyof T>): Partial<T> {
  return Object.fromEntries(
    keys.filter((key) => !Object.is(from[key], to[key])).map((key) => [key, to[key]]),
  ) as Partial<T>;
}

const isEmpty = (value: object) => Object.keys(value).length === 0;

/** Only the fields the settings form edits; path preferences have their own command. */
export function diffSettings(from: AppSettings, to: AppSettings): AppSettingsPatch {
  const patch: AppSettingsPatch = changedFields(
    from,
    to,
    SCALAR_KEYS as ReadonlyArray<MutableBackendScalarKey>,
  ) as AppSettingsPatch;
  const server = changedFields(from.server, to.server, ["host", "port", "server_public_key"]);
  const preferences = changedFields(from.preferences, to.preferences, [
    "theme",
    "refresh_interval_ms",
    "minimize_to_tray",
    "auto_refresh_discovery",
  ]);
  const overrides: NonNullable<AppSettingsPatch["adapter_overrides"]> = {};
  for (const key of Object.keys(from.adapter_overrides)) {
    if (!Object.hasOwn(to.adapter_overrides, key)) overrides[key] = null;
  }
  for (const [key, value] of Object.entries(to.adapter_overrides)) {
    if (from.adapter_overrides[key] !== value) overrides[key] = value;
  }
  if (!isEmpty(server)) patch.server = server as AppSettingsPatch["server"];
  if (!isEmpty(preferences)) patch.preferences = preferences;
  if (!isEmpty(overrides)) patch.adapter_overrides = overrides;
  return patch;
}

export function applySettingsPatch(settings: AppSettings, patch: AppSettingsPatch): AppSettings {
  const { server, preferences, adapter_overrides, ...scalars } = patch;
  const overrides = { ...settings.adapter_overrides };
  for (const [key, value] of Object.entries(adapter_overrides ?? {})) {
    if (value === null) delete overrides[key];
    else overrides[key] = value;
  }
  return {
    ...settings,
    ...scalars,
    server: { ...settings.server, ...server },
    preferences: { ...settings.preferences, ...preferences },
    adapter_overrides: overrides,
  };
}

const inRange = (value: unknown, min: number, max: number) =>
  typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;

/** 32 bytes as padded base64 or as hex. */
const PUBLIC_KEY = /^(?:[A-Za-z0-9+/]{42}[AEIMQUYcgkosw048]=|[0-9a-fA-F]{64})$/;

/**
 * Returns the first problem, or null. The Rust commands repeat these checks.
 * Text is only checked when edited, so an old stored value cannot block other changes.
 * Null daemon/tunnel fields mean unavailable via IPC and do not block saving local preferences.
 */
export function validateSettingsPatch(patch: AppSettingsPatch, next: AppSettings): string | null {
  if (
    (patch.configured_inner_mtu !== undefined || next.configured_inner_mtu !== null) &&
    !inRange(next.configured_inner_mtu, 576, 1400)
  ) {
    return "Configured inner MTU must be between 576 and 1400 bytes (PROTOCOL.md §10).";
  }
  if (
    (patch.fallback_inner_mtu !== undefined || next.fallback_inner_mtu !== null) &&
    !inRange(next.fallback_inner_mtu, 576, 1400)
  ) {
    return "Fallback inner MTU must be between 576 and 1400 bytes (PROTOCOL.md §10).";
  }
  if (
    (patch.reorder_timeout_ms !== undefined || next.reorder_timeout_ms !== null) &&
    !inRange(next.reorder_timeout_ms, 0, 64)
  ) {
    return "Reorder timeout must be a whole number between 0 and 64 ms.";
  }
  if (
    (patch.redundant_copies !== undefined || next.redundant_copies !== null) &&
    !inRange(next.redundant_copies, 2, 8)
  ) {
    return "Redundant copies must be between 2 and 8 paths.";
  }
  if (
    (patch.server?.port !== undefined || next.server.port !== null) &&
    !inRange(next.server.port, 1, 65535)
  ) {
    return "Server UDP port must be between 1 and 65535.";
  }
  if (
    patch.server?.host !== undefined &&
    (typeof patch.server.host !== "string" || !/^[^\s/]{1,253}$/.test(patch.server.host))
  ) {
    return "Server host must be a host name or IP address without spaces.";
  }
  if (
    patch.server?.server_public_key !== undefined &&
    (typeof patch.server.server_public_key !== "string" ||
      !PUBLIC_KEY.test(patch.server.server_public_key))
  ) {
    return "Server public key must be 32 bytes, written as base64 or hex.";
  }
  if (
    patch.preferences?.refresh_interval_ms !== undefined &&
    !inRange(patch.preferences.refresh_interval_ms, 500, 30000)
  ) {
    return "Status refresh interval must be a whole number between 500 and 30000 ms.";
  }
  return null;
}

export const hasEdits = (patch: AppSettingsPatch) => !isEmpty(patch);
