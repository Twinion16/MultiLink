import { useEffect, useState } from "react";
import { AlertCircle, Check, Lock, Plus, RefreshCw, RotateCcw, Save, Trash2 } from "lucide-react";
import type { ScreenId } from "@/App";
import { ScreenLoadingPanel, UnavailableStatePanel } from "@/components/shared/StatusHelpers";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input, SelectField } from "@/components/ui/input";
import { Panel, PanelBody, PanelHeader, PanelTitle } from "@/components/ui/panel";
import { Switch } from "@/components/ui/switch";
import { useAppState } from "@/context/AppStateContext";
import type { AdapterClass, AppSettings, SchedulingPolicy } from "@/contracts/backend";
import { adapterClassLabel } from "@/lib/format";
import { applySettingsPatch, diffSettings, hasEdits, validateSettingsPatch } from "@/lib/settings";

const POLICIES: Array<{ value: SchedulingPolicy; label: string; hint: string }> = [
  { value: "balanced", label: "Balanced (WDRR)", hint: "Weighted across healthy paths" },
  { value: "throughput", label: "Throughput", hint: "Favors highest-capacity links" },
  { value: "latency", label: "Latency", hint: "Prefers lowest smoothed RTT" },
  { value: "failover", label: "Failover", hint: "Single primary, standby backups" },
  { value: "redundant", label: "Redundant", hint: "Duplicates packets across N paths" },
];

const CLASSES: AdapterClass[] = [
  "usb_tether",
  "wifi",
  "ethernet",
  "bluetooth",
  "virtual",
  "tunnel",
  "loopback",
  "other",
];

const GIB = 1024 ** 3;
/** Largest cap whose byte count is still exact in JavaScript. */
const MAX_CAP_GB = Math.floor(Number.MAX_SAFE_INTEGER / GIB);

/** An empty field is NaN, not 0, so validation can tell "blank" from a real zero. */
const parseNumber = (text: string) => (text.trim() === "" ? Number.NaN : Number(text));
const numberText = (value: number | null) =>
  value === null || Number.isNaN(value) ? "" : value;

/** Keeps typing local and reports the cap once, on blur or Enter. */
function DataCapField({
  pathName,
  limitBytes,
  disabled,
  onCommit,
}: {
  pathName: string;
  limitBytes: number | null;
  disabled: boolean;
  onCommit: (gb: number | null) => void;
}) {
  const stored = limitBytes ? String(Math.round(limitBytes / GIB)) : "";
  const [text, setText] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);

  const reset = () => {
    setText(null);
    setInvalid(false);
  };

  const commit = (input: HTMLInputElement) => {
    if (text === null) return;
    const value = text.trim();
    // Unreadable input such as "1e" reports an empty value; it must not clear the cap.
    if (
      input.validity.badInput ||
      (value !== "" && (!/^[1-9]\d*$/.test(value) || Number(value) > MAX_CAP_GB))
    ) {
      setInvalid(true);
      return;
    }
    reset();
    if (value !== stored) onCommit(value === "" ? null : Number(value));
  };

  return (
    <Input
      type="number"
      min={1}
      step={1}
      disabled={disabled}
      placeholder="No cap (GB)"
      aria-label={`Data cap GB for ${pathName}`}
      aria-invalid={invalid || undefined}
      title={invalid ? "Enter a whole number of GB, or leave empty for no cap" : undefined}
      value={text ?? stored}
      onChange={(e) => {
        setText(e.target.value);
        setInvalid(false);
      }}
      onBlur={(e) => commit(e.currentTarget)}
      onKeyDown={(e) => {
        if (e.key === "Enter") e.currentTarget.blur();
        if (e.key === "Escape") reset();
      }}
      className="h-8 w-28 text-xs tabular-nums aria-invalid:border-[var(--status-error)]"
    />
  );
}

export function SettingsScreen({ onNavigate }: { onNavigate?: (screen: ScreenId) => void }) {
  const {
    settings,
    settingsEdits,
    setSettingsEdits,
    settingsError,
    snapshot,
    capabilities,
    loading,
    actionPending,
    saveSettings,
    updatePathPreference,
    recheckBackend,
    setTheme,
  } = useAppState();
  const [savedNotice, setSavedNotice] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);
  const [newSelector, setNewSelector] = useState("");
  const [newClass, setNewClass] = useState<AdapterClass>("usb_tether");

  const localPrefsOnly = Boolean(settings?.local_preferences_only);
  const canEditBackendSettings =
    !localPrefsOnly &&
    Boolean(capabilities?.features.tunnel_control) &&
    snapshot?.evidence_source !== "unavailable";
  const canEditPreferences =
    canEditBackendSettings || Boolean(capabilities?.features.local_preferences);
  const canSave = canEditBackendSettings || canEditPreferences;

  useEffect(() => {
    if (!canSave) {
      setSavedNotice(false);
    }
  }, [canSave]);

  if (loading) {
    return <ScreenLoadingPanel label="Loading desktop and backend configuration..." />;
  }

  if (!settings) {
    const detail = settingsError
      ? `[${settingsError.code}] ${settingsError.message}${settingsError.action_hint ? ` ${settingsError.action_hint}` : ""}`
      : "No settings were loaded because the Rust networking backend is unavailable. No demo fallback values are displayed.";
    return (
      <UnavailableStatePanel
        title="Backend settings unavailable"
        detail={detail}
        busy={loading}
        onRecheck={() => void recheckBackend()}
      />
    );
  }

  const draft = applySettingsPatch(settings, settingsEdits);
  const setDraft = (next: AppSettings) => setSettingsEdits(diffSettings(settings, next));
  const dirty = hasEdits(settingsEdits);
  const wanPaths = (snapshot?.paths ?? []).filter(
    (p) =>
      p.adapter_class !== "loopback" &&
      p.adapter_class !== "virtual" &&
      p.adapter_class !== "tunnel",
  );

  const handleSave = async () => {
    if (!canSave) return;
    const problem = validateSettingsPatch(settingsEdits, draft);
    setValidationError(problem);
    if (problem) return;
    try {
      await saveSettings(settingsEdits);
      setSavedNotice(true);
      window.setTimeout(() => setSavedNotice(false), 2500);
    } catch {
      setSavedNotice(false);
      // Error surfaced via AppStateContext
    }
  };

  const addOverride = () => {
    if (!canEditBackendSettings) return;
    const trimmed = newSelector.trim();
    if (!trimmed) return;
    setDraft({
      ...draft,
      adapter_overrides: { ...draft.adapter_overrides, [trimmed]: newClass },
    });
    setNewSelector("");
  };

  const removeOverride = (selector: string) => {
    if (!canEditBackendSettings) return;
    const copy = { ...draft.adapter_overrides };
    delete copy[selector];
    setDraft({ ...draft, adapter_overrides: copy });
  };

  return (
    <div className="space-y-4">
      {/* Save bar */}
      <Panel>
        <PanelBody className="flex flex-wrap items-center justify-between gap-3 py-2.5">
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <span className="font-semibold text-[var(--text-primary)]">
              Configuration Profile
            </span>
            {dirty ? <Badge tone="warn">Unsaved changes</Badge> : null}
            {savedNotice ? (
              <Badge tone="ok">
                <Check className="h-3 w-3" aria-hidden="true" />
                Saved
              </Badge>
            ) : null}
            {!canSave ? (
              <Badge tone="error">Read-only (no live backend attached)</Badge>
            ) : localPrefsOnly ? (
              <Badge tone="warn">Local app preferences only (daemon settings unavailable)</Badge>
            ) : null}
          </div>

          <div className="flex items-center gap-2">
            {!canEditBackendSettings ? (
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
              variant="outline"
              size="sm"
              disabled={!dirty}
              onClick={() => {
                setSettingsEdits({});
                setValidationError(null);
              }}
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Discard</span>
            </Button>
            <Button
              size="sm"
              disabled={!canSave || !dirty || actionPending === "settings"}
              onClick={() => void handleSave()}
            >
              <Save className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Save Changes</span>
            </Button>
          </div>
        </PanelBody>
      </Panel>

      {!canSave ? (
        <div
          role="status"
          className="rounded-lg border border-[color-mix(in_srgb,var(--status-warn)_45%,transparent)] bg-[var(--status-warn-soft)] px-4 py-2.5 text-xs text-[var(--text-primary)]"
        >
          <strong>Read-only configuration:</strong> Active backend lacks write/tunnel control capability. Controls are locked so unpersisted edits cannot be implied as saved.
        </div>
      ) : localPrefsOnly ? (
        <div
          role="status"
          className="rounded-lg border border-[color-mix(in_srgb,var(--status-warn)_45%,transparent)] bg-[var(--status-warn-soft)] px-4 py-2.5 text-xs text-[var(--text-primary)]"
        >
          <strong>Service &amp; tunnel settings unavailable:</strong>{" "}
          {draft.backend_config_reason ??
            "The MultiLink service pipe exposes only Status, Plan, Connect, and Disconnect. Server, Noise key, scheduling, MTU, IPv6, and path settings are locked as unavailable until a backend settings IPC command is added."}{" "}
          Only the desktop app preferences below are saved in your local app configuration folder.
        </div>
      ) : null}

      {validationError ? (
        <div
          role="alert"
          className="flex items-center gap-2 rounded-lg border border-[color-mix(in_srgb,var(--status-error)_45%,transparent)] bg-[var(--status-error-soft)] px-4 py-2.5 text-xs text-[var(--text-primary)]"
        >
          <AlertCircle className="h-4 w-4 shrink-0 text-[var(--status-error)]" aria-hidden="true" />
          <span>{validationError}</span>
        </div>
      ) : null}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        {/* Desktop Preferences (Local) */}
        <Panel className="lg:col-span-2">
          <PanelHeader>
            <div className="flex items-center gap-2">
              <PanelTitle>Desktop Preferences</PanelTitle>
              <Badge tone={canEditPreferences ? "ok" : "neutral"}>
                {canEditPreferences ? "Local preferences" : "Read-only"}
              </Badge>
            </div>
            <span className="text-xs text-[var(--text-muted)]">
              Local app config directory · does not alter daemon files
            </span>
          </PanelHeader>
          <PanelBody className="grid grid-cols-1 gap-x-6 gap-y-3 text-xs md:grid-cols-2">
            <div className="flex items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3.5 py-2.5">
              <div>
                <div className="font-medium text-[var(--text-primary)]">Interface Theme</div>
                <div className="text-[var(--text-secondary)]">Switch between dark and light UI</div>
              </div>
              <SelectField
                aria-label="Theme preference"
                disabled={!canEditPreferences}
                value={draft.preferences.theme}
                onChange={(e) => {
                  const next = e.target.value as "dark" | "light" | "system";
                  setDraft({
                    ...draft,
                    preferences: { ...draft.preferences, theme: next },
                  });
                  setTheme(next);
                }}
              >
                <option value="dark">Dark</option>
                <option value="light">Light</option>
                <option value="system">System default</option>
              </SelectField>
            </div>

            <div className="flex items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3.5 py-2.5">
              <div>
                <label htmlFor="refresh-interval-input" className="font-medium text-[var(--text-primary)]">
                  Status Refresh Interval (500–30000 ms)
                </label>
                <div className="text-[var(--text-secondary)]">
                  Local service-poll &amp; stale detection cadence
                </div>
              </div>
              <Input
                id="refresh-interval-input"
                type="number"
                min={500}
                max={30000}
                step={250}
                disabled={!canEditPreferences}
                aria-label="Status refresh interval ms"
                value={numberText(draft.preferences.refresh_interval_ms)}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    preferences: {
                      ...draft.preferences,
                      refresh_interval_ms: parseNumber(e.target.value),
                    },
                  })
                }
                className="h-8 w-28 text-xs tabular-nums"
              />
            </div>

            <div className="flex items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3.5 py-2.5">
              <div>
                <div className="font-medium text-[var(--text-primary)]">
                  Auto-refresh adapter discovery
                </div>
                <div className="text-[var(--text-secondary)]">
                  Poll adapter arrivals and route changes automatically
                </div>
              </div>
              <Switch
                checked={draft.preferences.auto_refresh_discovery}
                disabled={!canEditPreferences}
                aria-label="Auto-refresh adapter discovery"
                onCheckedChange={(checked) =>
                  setDraft({
                    ...draft,
                    preferences: { ...draft.preferences, auto_refresh_discovery: checked },
                  })
                }
              />
            </div>

            <div className="flex items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-3.5 py-2.5">
              <div>
                <div className="font-medium text-[var(--text-primary)]">
                  Minimize to Windows system tray
                </div>
                <div className="text-[var(--text-secondary)]">
                  Keep tunnel monitored when window closes — Not available yet
                </div>
              </div>
              <Switch
                checked={draft.preferences.minimize_to_tray}
                disabled
                aria-label="Minimize to tray"
              />
            </div>
          </PanelBody>
        </Panel>

        {/* Bonding & Scheduler */}
        <Panel>
          <PanelHeader>
            <PanelTitle>Bonding &amp; Scheduler</PanelTitle>
            <Badge tone="neutral">{draft.bonding_mode ?? "unavailable"}</Badge>
          </PanelHeader>
          <PanelBody className="space-y-4 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
              <div className="min-w-0 flex-1 basis-40">
                <div className="font-medium text-[var(--text-primary)]">Bonding Mode</div>
                <div className="text-[var(--text-secondary)]">
                  Automatic lets WDRR schedule all eligible WAN paths; Manual respects explicit selection.
                </div>
              </div>
              <SelectField
                aria-label="Bonding mode"
                disabled={!canEditBackendSettings}
                value={draft.bonding_mode ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    bonding_mode: e.target.value as "automatic" | "manual",
                  })
                }
              >
                {draft.bonding_mode === null ? (
                  <option value="" disabled>
                    Unavailable via pipe
                  </option>
                ) : null}
                <option value="automatic">Automatic</option>
                <option value="manual">Manual</option>
              </SelectField>
            </div>

            <div className="space-y-1.5">
              <label htmlFor="policy-select" className="block font-medium text-[var(--text-primary)]">
                Scheduling Policy
              </label>
              <SelectField
                id="policy-select"
                disabled={!canEditBackendSettings}
                value={draft.policy ?? ""}
                onChange={(e) =>
                  setDraft({ ...draft, policy: e.target.value as SchedulingPolicy })
                }
                className="w-full"
              >
                {draft.policy === null ? (
                  <option value="" disabled>
                    Unavailable via pipe
                  </option>
                ) : null}
                {POLICIES.map((p) => (
                  <option key={p.value} value={p.value}>
                    {p.label} — {p.hint}
                  </option>
                ))}
              </SelectField>
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1.5">
                <label htmlFor="mtu-input" className="block font-medium text-[var(--text-primary)]">
                  Inner MTU (576–1400 B)
                </label>
                <Input
                  id="mtu-input"
                  type="number"
                  min={576}
                  max={1400}
                  disabled={!canEditBackendSettings}
                  placeholder={localPrefsOnly ? "Unavailable" : undefined}
                  value={numberText(draft.configured_inner_mtu)}
                  onChange={(e) =>
                    setDraft({ ...draft, configured_inner_mtu: parseNumber(e.target.value) })
                  }
                  className="tabular-nums"
                />
              </div>
              <div className="space-y-1.5">
                <label htmlFor="reorder-input" className="block font-medium text-[var(--text-primary)]">
                  Reorder Timeout (0–64 ms)
                </label>
                <Input
                  id="reorder-input"
                  type="number"
                  min={0}
                  max={64}
                  disabled={!canEditBackendSettings}
                  placeholder={localPrefsOnly ? "Unavailable" : undefined}
                  value={numberText(draft.reorder_timeout_ms)}
                  onChange={(e) =>
                    setDraft({ ...draft, reorder_timeout_ms: parseNumber(e.target.value) })
                  }
                  className="tabular-nums"
                />
              </div>
            </div>

            {draft.policy === "redundant" ? (
              <div className="space-y-1.5">
                <label htmlFor="copies-input" className="block font-medium text-[var(--text-primary)]">
                  Redundant Copies (2–8 paths)
                </label>
                <Input
                  id="copies-input"
                  type="number"
                  min={2}
                  max={8}
                  disabled={!canEditBackendSettings}
                  placeholder={localPrefsOnly ? "Unavailable" : undefined}
                  value={numberText(draft.redundant_copies)}
                  onChange={(e) =>
                    setDraft({ ...draft, redundant_copies: parseNumber(e.target.value) })
                  }
                  className="tabular-nums"
                />
              </div>
            ) : null}

            <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-t border-[var(--border-subtle)] pt-3">
              <div className="min-w-0 flex-1 basis-40">
                <div className="font-medium text-[var(--text-primary)]">IPv6 Leak Policy (v1)</div>
                <div className="text-[var(--text-secondary)]">
                  ADR-0042 / SECURITY.md v1 blocks outside-tunnel IPv6; DNS/IPv6 schema finalizes with IPC v1.
                </div>
              </div>
              <SelectField
                aria-label="IPv6 leak policy"
                disabled={!canEditBackendSettings}
                value={draft.ipv6_policy ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    ipv6_policy: e.target.value as "block_v1" | "allow_with_warning",
                  })
                }
              >
                {draft.ipv6_policy === null ? (
                  <option value="" disabled>
                    Unavailable via pipe
                  </option>
                ) : null}
                <option value="block_v1">Block IPv6 (v1 strict)</option>
                <option value="allow_with_warning">Allow with warning</option>
              </SelectField>
            </div>
          </PanelBody>
        </Panel>

        {/* Server Configuration */}
        <Panel>
          <PanelHeader>
            <PanelTitle>Aggregation Server &amp; Security</PanelTitle>
            <Badge tone="neutral">Noise IKpsk2</Badge>
          </PanelHeader>
          <PanelBody className="space-y-4 text-xs">
            <div className="grid grid-cols-3 gap-3">
              <div className="col-span-2 space-y-1.5">
                <label htmlFor="server-host" className="block font-medium text-[var(--text-primary)]">
                  Server Host / IP
                </label>
                <Input
                  id="server-host"
                  disabled={!canEditBackendSettings}
                  value={draft.server.host ?? ""}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: { ...draft.server, host: e.target.value },
                    })
                  }
                  placeholder={localPrefsOnly ? "Unavailable (managed in client.toml)" : "203.0.113.10"}
                />
              </div>
              <div className="space-y-1.5">
                <label htmlFor="server-port" className="block font-medium text-[var(--text-primary)]">
                  UDP Port
                </label>
                <Input
                  id="server-port"
                  type="number"
                  min={1}
                  max={65535}
                  disabled={!canEditBackendSettings}
                  placeholder={localPrefsOnly ? "—" : undefined}
                  value={numberText(draft.server.port)}
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      server: { ...draft.server, port: parseNumber(e.target.value) },
                    })
                  }
                  className="tabular-nums"
                />
              </div>
            </div>

            <div className="space-y-1.5">
              <label htmlFor="server-pubkey" className="block font-medium text-[var(--text-primary)]">
                Pinned Server Static Public Key
              </label>
              <Input
                id="server-pubkey"
                disabled={!canEditBackendSettings}
                placeholder={localPrefsOnly ? "Unavailable via service pipe" : undefined}
                value={draft.server.server_public_key ?? ""}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    server: { ...draft.server, server_public_key: e.target.value },
                  })
                }
                className="font-mono text-xs"
              />
            </div>

            <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] p-3 space-y-2">
              <div className="flex items-center justify-between">
                <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                  <Lock className="h-3.5 w-3.5 text-[var(--text-secondary)]" aria-hidden="true" />
                  32-Byte PSK &amp; Client Private Key
                </span>
                <Badge
                  tone={
                    draft.server.psk_configured === null
                      ? "neutral"
                      : draft.server.psk_configured
                        ? "ok"
                        : "warn"
                  }
                >
                  {draft.server.psk_configured === null
                    ? "Unavailable"
                    : draft.server.psk_configured
                      ? "Configured"
                      : "Not configured"}
                </Badge>
              </div>
              <p className="text-[11px] text-[var(--text-secondary)] leading-relaxed">
                Secret provisioning is disabled in the unprivileged UI until M4 DPAPI secret storage (%ProgramData%\MultiLink\secrets\) is wired by the backend. Raw PSKs never pass through IPC.
              </p>
              <Button
                variant="secondary"
                size="sm"
                disabled
                title="Requires M4 DPAPI service"
                className="h-auto min-h-8 max-w-full whitespace-normal"
              >
                Provision PSK via Service (Unavailable — M4)
              </Button>
            </div>
          </PanelBody>
        </Panel>

        {/* Connection Priorities & Data Limits */}
        <Panel>
          <PanelHeader>
            <PanelTitle>Connection Priorities &amp; Data Limits</PanelTitle>
            <span className="text-xs text-[var(--text-muted)]">
              {localPrefsOnly ? "Unavailable via pipe (client.toml)" : "Per-interface controls"}
            </span>
          </PanelHeader>
          <PanelBody className="space-y-3 text-xs">
            {wanPaths.length === 0 ? (
              <div className="space-y-2 text-[var(--text-muted)]">
                <p>No configurable WAN interfaces discovered in current snapshot.</p>
                {onNavigate ? (
                  <Button variant="outline" size="sm" onClick={() => onNavigate("connections")}>
                    Inspect Interfaces
                  </Button>
                ) : null}
              </div>
            ) : (
              <div className="divide-y divide-[var(--border-subtle)]">
                {wanPaths.map((path) => {
                  return (
                    <div
                      key={path.adapter_luid}
                      className="flex flex-wrap items-center justify-between gap-2 py-2.5 first:pt-0 last:pb-0"
                    >
                      <div className="min-w-0">
                        <div className="font-medium text-[var(--text-primary)] truncate">
                          {path.name}
                        </div>
                        <div className="text-[11px] text-[var(--text-muted)]">
                          {adapterClassLabel(path.adapter_class)} · ifIndex {path.adapter_if_index}
                        </div>
                      </div>

                      <div className="flex items-center gap-2">
                        <SelectField
                          aria-label={`Priority rank for ${path.name}`}
                          disabled={!canEditBackendSettings || actionPending === "preference"}
                          value={String(path.priority)}
                          onChange={(e) => {
                            if (!canEditBackendSettings) return;
                            void updatePathPreference({
                              selector: path.adapter_luid,
                              priority: Number(e.target.value),
                            });
                          }}
                          className="h-8 text-xs tabular-nums"
                        >
                          {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => (
                            <option key={n} value={n}>
                              Priority {n}
                            </option>
                          ))}
                        </SelectField>

                        <DataCapField
                          pathName={path.name}
                          limitBytes={path.data_limit_bytes}
                          disabled={!canEditBackendSettings || actionPending === "preference"}
                          onCommit={(gb) =>
                            void updatePathPreference({
                              selector: path.adapter_luid,
                              data_limit_gb: gb,
                            })
                          }
                        />
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </PanelBody>
        </Panel>

        {/* Manual Adapter Overrides */}
        <Panel>
          <PanelHeader>
            <PanelTitle>Manual Adapter Overrides</PanelTitle>
            <span className="text-xs text-[var(--text-muted)] font-mono">adapter_overrides</span>
          </PanelHeader>
          <PanelBody className="space-y-3 text-xs">
            <div className="font-medium text-[var(--text-primary)]">
              Classification Overrides (SELECTOR=CLASS)
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <Input
                value={newSelector}
                disabled={!canEditBackendSettings}
                onChange={(e) => setNewSelector(e.target.value)}
                placeholder={localPrefsOnly ? "Unavailable via service pipe" : "Adapter alias, ifIndex, or LUID"}
                aria-label="Override selector"
                className="h-8 min-w-36 flex-1 text-xs"
              />
              <SelectField
                aria-label="Override class"
                disabled={!canEditBackendSettings}
                value={newClass}
                onChange={(e) => setNewClass(e.target.value as AdapterClass)}
                className="h-8 text-xs"
              >
                {CLASSES.map((c) => (
                  <option key={c} value={c}>
                    {c}
                  </option>
                ))}
              </SelectField>
              <Button variant="secondary" size="sm" disabled={!canEditBackendSettings} onClick={addOverride}>
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                <span>Add</span>
              </Button>
            </div>

            {Object.keys(draft.adapter_overrides).length > 0 ? (
              <div className="space-y-1.5 pt-1">
                {Object.entries(draft.adapter_overrides).map(([selector, cls]) => (
                  <div
                    key={selector}
                    className="flex items-center justify-between rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-recessed)] px-2.5 py-1.5"
                  >
                    <span className="font-mono text-[var(--text-primary)]">
                      {selector} &rarr; {cls}
                    </span>
                    <button
                      type="button"
                      disabled={!canEditBackendSettings}
                      onClick={() => removeOverride(selector)}
                      aria-label={`Remove override ${selector}`}
                      className="text-[var(--text-muted)] hover:text-[var(--status-error)] disabled:opacity-45 disabled:cursor-not-allowed cursor-pointer"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            ) : (
              <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                {localPrefsOnly
                  ? "Override editing is unavailable via service pipe; automatic PnP and Win32 discovery heuristics apply."
                  : "No manual overrides configured. Automatic PnP and Win32 heuristics apply."}
              </p>
            )}
          </PanelBody>
        </Panel>
      </div>
    </div>
  );
}
