import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  createBackendAdapter,
  defaultAdapterMode,
  listAdapterDescriptors,
  type AdapterDescriptor,
  type AdapterMode,
} from "@/adapters/registry";
import {
  subscribeToAdapterEvents,
  type BackendAdapter,
  type DemoScenarioId,
  type DemoScenarioMeta,
} from "@/adapters/types";
import type {
  AdapterClass,
  AppSettings,
  AppSettingsPatch,
  BackendCapabilities,
  ConnectDryRunPlan,
  ContractError,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  DiagnosticEvent,
  LifecycleEvent,
  PathPreferencePatch,
  ProbeRequest,
} from "@/contracts/backend";
import {
  expectsUpdates,
  isEventOlderThanSnapshot,
  isOlderSnapshot,
  isSnapshotOlderThanEvent,
  sessionMayExist,
  staleAfterMs,
  withoutLiveRates,
} from "@/lib/session";
import {
  appendDiagnosticLog,
  applyLifecycleEvent,
  mergeDiagnosticLogs,
} from "@/lib/telemetry";

interface AppStateContextValue {
  adapterMode: AdapterMode;
  adapterDescriptors: readonly AdapterDescriptor[];
  demoScenarios: DemoScenarioMeta[];
  demoScenario: DemoScenarioId;
  analyticsWindowSeconds: number;
  capabilities: BackendCapabilities | null;
  snapshot: DashboardSnapshot | null;
  settings: AppSettings | null;
  settingsError: ContractError | null;
  loading: boolean;
  actionPending: string | null;
  error: ContractError | null;
  canRetryError: boolean;
  theme: "dark" | "light";
  connectPlan: ConnectDryRunPlan | null;
  diagnosticsPreview: DiagnosticBundlePreview | null;
  /** A real tunnel may be up, even if the backend stopped answering. */
  sessionPossible: boolean;
  connecting: boolean;
  canConnect: boolean;
  canDisconnect: boolean;
  switchAdapterMode: (mode: AdapterMode) => Promise<void>;
  recheckBackend: () => Promise<void>;
  retryLastAction: () => Promise<void>;
  switchDemoScenario: (scenario: DemoScenarioId) => Promise<void>;
  setAnalyticsWindowSeconds: (seconds: number) => Promise<void>;
  refreshSnapshot: () => Promise<void>;
  requestConnectPlan: () => Promise<void>;
  cancelConnectPlan: () => void;
  confirmConnect: () => Promise<void>;
  disconnect: () => Promise<void>;
  refreshDiscovery: (overrides?: Record<string, AdapterClass>) => Promise<void>;
  runDoctor: () => Promise<void>;
  runProbes: (req?: ProbeRequest) => Promise<void>;
  /** Unsaved changes, kept here so they survive leaving the settings screen. */
  settingsEdits: AppSettingsPatch;
  setSettingsEdits: (edits: AppSettingsPatch) => void;
  saveSettings: (patch: AppSettingsPatch) => Promise<void>;
  updatePathPreference: (patch: PathPreferencePatch) => Promise<void>;
  requestDiagnosticsExport: () => Promise<void>;
  closeDiagnosticsPreview: () => void;
  setTheme: (theme: "dark" | "light" | "system") => void;
  clearError: () => void;
}

export function resolveThemePreference(pref: "dark" | "light" | "system"): "dark" | "light" {
  if (pref === "light") return "light";
  if (pref === "dark") return "dark";
  if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
    return window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  }
  return "dark";
}

const AppStateContext = createContext<AppStateContextValue | null>(null);

function normalizeError(err: unknown): ContractError {
  if (typeof err === "object" && err !== null && "code" in err && "message" in err) {
    return err as ContractError;
  }
  return {
    code: "INTERNAL_ERROR",
    message: err instanceof Error ? err.message : String(err),
    action_hint: null,
    retryable: true,
  };
}

export function AppStateProvider({ children }: { children: React.ReactNode }) {
  const [adapterMode, setAdapterMode] = useState<AdapterMode>(() => defaultAdapterMode());
  const [demoScenarios, setDemoScenarios] = useState<DemoScenarioMeta[]>([]);
  const [demoScenario, setDemoScenario] = useState<DemoScenarioId>("multi-wan-4path");
  const [analyticsWindowSeconds, setAnalyticsWindowState] = useState<number>(60);

  const adapterRef = useRef<BackendAdapter>(createBackendAdapter(adapterMode));
  const analyticsWindowRef = useRef<number>(analyticsWindowSeconds);
  analyticsWindowRef.current = analyticsWindowSeconds;
  const loadSeqRef = useRef<number>(0);
  const capsSeqRef = useRef<number>(0);
  const lastRetryFnRef = useRef<(() => Promise<void>) | null>(null);
  const pushedLogsRef = useRef<DiagnosticEvent[]>([]);
  const snapshotRef = useRef<DashboardSnapshot | null>(null);
  const lastEventRef = useRef<LifecycleEvent | null>(null);
  const pushCountRef = useRef<number>(0);
  const receivedAtRef = useRef<{ wall: number; monotonic: number } | null>(null);
  const attemptRef = useRef<{ cancelled: boolean } | null>(null);
  const themeChosenRef = useRef<boolean>(false);

  const [capabilities, setCapabilities] = useState<BackendCapabilities | null>(null);
  const [rawSnapshot, setRawSnapshot] = useState<DashboardSnapshot | null>(null);
  const [silent, setSilent] = useState<boolean>(false);
  const [sessionPossible, setSessionPossible] = useState<boolean>(false);
  const [connecting, setConnecting] = useState<boolean>(false);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [settingsEdits, setSettingsEdits] = useState<AppSettingsPatch>({});
  const [settingsError, setSettingsError] = useState<ContractError | null>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [actionPending, setActionPending] = useState<string | null>(null);
  const [error, setError] = useState<ContractError | null>(null);
  const [canRetryError, setCanRetryError] = useState<boolean>(false);
  const [themePreference, setThemePreference] = useState<"dark" | "light" | "system">("dark");
  const [theme, setThemeState] = useState<"dark" | "light">("dark");
  const [connectPlan, setConnectPlan] = useState<ConnectDryRunPlan | null>(null);
  const [diagnosticsPreview, setDiagnosticsPreview] = useState<DiagnosticBundlePreview | null>(null);

  useEffect(() => {
    setThemeState(resolveThemePreference(themePreference));
    if (
      themePreference !== "system" ||
      typeof window === "undefined" ||
      typeof window.matchMedia !== "function"
    ) {
      return;
    }
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const sync = () => setThemeState(media.matches ? "light" : "dark");
    media.addEventListener("change", sync);
    return () => media.removeEventListener("change", sync);
  }, [themePreference]);

  useEffect(() => {
    const root = document.documentElement;
    if (theme === "dark") {
      root.classList.add("dark");
    } else {
      root.classList.remove("dark");
    }
  }, [theme]);

  const recordActionError = useCallback((err: unknown, retryFn: (() => Promise<void>) | null) => {
    const normalized = normalizeError(err);
    setError(normalized);
    if (normalized.retryable && retryFn) {
      lastRetryFnRef.current = retryFn;
      setCanRetryError(true);
    } else {
      lastRetryFnRef.current = null;
      setCanRetryError(false);
    }
    return normalized;
  }, []);

  const refreshCapabilities = useCallback(async (adapter: BackendAdapter) => {
    const seq = ++capsSeqRef.current;
    try {
      const nextCaps = await adapter.getCapabilities();
      if (adapterRef.current !== adapter || seq !== capsSeqRef.current) return;
      setCapabilities(nextCaps);
    } catch {
      // Retain prior capabilities until the next transition or manual Recheck.
    }
  }, []);

  const storeSnapshot = useCallback(
    (next: DashboardSnapshot | null) => {
      const prev = snapshotRef.current;
      snapshotRef.current = next;
      setRawSnapshot(next);
      if (!next) return;
      setSessionPossible((sessionUp) => sessionMayExist(sessionUp, next.connection.lifecycle));
      if (prev) {
        const availabilityChanged =
          (prev.connection.lifecycle === "unavailable") !==
            (next.connection.lifecycle === "unavailable") ||
          Boolean(prev.freshness.stale) !== Boolean(next.freshness.stale) ||
          prev.evidence_source !== next.evidence_source;
        if (availabilityChanged) {
          void refreshCapabilities(adapterRef.current);
        }
      }
    },
    [refreshCapabilities],
  );

  const commitSnapshot = useCallback(
    (incoming: DashboardSnapshot) => {
      const current = snapshotRef.current;
      if (current && isOlderSnapshot(incoming, current)) return;
      let next = mergeDiagnosticLogs(incoming, pushedLogsRef.current);
      const event = lastEventRef.current;
      if (!current && event && isSnapshotOlderThanEvent(next, event)) {
        next = applyLifecycleEvent(next, event);
      }
      receivedAtRef.current = { wall: Date.now(), monotonic: performance.now() };
      setSilent(false);
      storeSnapshot(next);
    },
    [storeSnapshot],
  );

  /** Reads a snapshot, dropping a failed read that a newer push has already overtaken. */
  const pullSnapshot = useCallback(
    async (adapter: BackendAdapter) => {
      const pushesBefore = pushCountRef.current;
      const next = await adapter.getSnapshot(analyticsWindowRef.current);
      if (adapterRef.current !== adapter) return;
      if (next.evidence_source === "unavailable" && pushCountRef.current !== pushesBefore) return;
      commitSnapshot(next);
    },
    [commitSnapshot],
  );

  const refreshIntervalMs = settings?.preferences.refresh_interval_ms;
  useEffect(() => {
    const timer = window.setInterval(() => {
      const current = snapshotRef.current;
      const received = receivedAtRef.current;
      if (!current || !received || !expectsUpdates(current.connection.lifecycle)) {
        setSilent(false);
        return;
      }
      // The wall clock covers sleep; the monotonic clock covers the wall clock being set back.
      const elapsed = Math.max(
        Date.now() - received.wall,
        performance.now() - received.monotonic,
      );
      setSilent(elapsed + (current.freshness.age_ms ?? 0) > staleAfterMs(refreshIntervalMs));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [refreshIntervalMs]);

  const snapshot = useMemo(() => {
    if (!rawSnapshot || rawSnapshot.evidence_source === "unavailable") return rawSnapshot;
    if (!silent && !rawSnapshot.freshness.stale) return rawSnapshot;
    return withoutLiveRates(
      rawSnapshot,
      silent
        ? `No update from the backend since ${rawSnapshot.freshness.captured_at_utc}.`
        : (rawSnapshot.freshness.note ?? "The backend reported this data as stale."),
    );
  }, [rawSnapshot, silent]);

  const lifecycle = rawSnapshot?.connection.lifecycle ?? "unavailable";
  const tunnelControl = Boolean(capabilities?.features.tunnel_control);
  const canConnect =
    !loading && tunnelControl && lifecycle === "disconnected" && !connecting && !sessionPossible;
  // Lost contact clears capabilities or marks the snapshot stale/unavailable; keep Disconnect available.
  const contactLost =
    !capabilities ||
    capabilities.evidence_source === "unavailable" ||
    lifecycle === "unavailable" ||
    silent ||
    Boolean(rawSnapshot?.freshness.stale);
  const canDisconnect =
    (connecting || sessionPossible) &&
    (tunnelControl || contactLost) &&
    lifecycle !== "disconnecting" &&
    actionPending !== "disconnect";
  const sessionLocked = adapterMode !== "demo" && (connecting || sessionPossible);
  const guardsRef = useRef({ canConnect, sessionLocked });
  guardsRef.current = { canConnect, sessionLocked };

  const clearError = useCallback(() => {
    lastRetryFnRef.current = null;
    setCanRetryError(false);
    setError(null);
  }, []);

  const loadAdapter = useCallback(
    async (adapter: BackendAdapter) => {
      const seq = ++loadSeqRef.current;
      const capsSeqAtStart = ++capsSeqRef.current;
      setLoading(true);
      clearError();
      setDemoScenarios(adapter.getDemoScenarios?.() ?? []);
      if (adapter.getDemoScenario) {
        setDemoScenario(adapter.getDemoScenario());
      }
      try {
        const [capsRes, snapRes, cfgRes] = await Promise.allSettled([
          adapter.getCapabilities(),
          pullSnapshot(adapter),
          adapter.getSettings(),
        ]);
        if (seq !== loadSeqRef.current) return;

        if (capsRes.status === "fulfilled") {
          if (capsSeqRef.current === capsSeqAtStart) {
            setCapabilities(capsRes.value);
            const liveSnap = snapshotRef.current;
            if (
              !capsRes.value.features.tunnel_control &&
              liveSnap &&
              liveSnap.connection.lifecycle !== "unavailable" &&
              !liveSnap.freshness.stale
            ) {
              void refreshCapabilities(adapter);
            }
          }
        } else if (capsSeqRef.current === capsSeqAtStart) {
          setCapabilities(null);
          recordActionError(capsRes.reason, () => loadAdapter(adapter));
        }

        if (snapRes.status === "rejected") {
          storeSnapshot(null);
          recordActionError(snapRes.reason, () => loadAdapter(adapter));
        }

        if (cfgRes.status === "fulfilled") {
          setSettings(cfgRes.value);
          setSettingsError(null);
          if (!themeChosenRef.current) {
            setThemePreference(cfgRes.value.preferences.theme);
            setThemeState(resolveThemePreference(cfgRes.value.preferences.theme));
          }
        } else {
          setSettings(null);
          setSettingsError(normalizeError(cfgRes.reason));
        }
      } finally {
        if (seq === loadSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [clearError, pullSnapshot, recordActionError, refreshCapabilities, storeSnapshot],
  );

  useEffect(() => {
    const adapter = createBackendAdapter(adapterMode);
    adapterRef.current = adapter;
    const seqAtMount = loadSeqRef.current + 1;
    void loadAdapter(adapter);

    const unsubscribe = subscribeToAdapterEvents(adapter, {
      onSnapshot: (nextSnap) => {
        if (adapterRef.current === adapter && loadSeqRef.current >= seqAtMount) {
          pushCountRef.current += 1;
          commitSnapshot(nextSnap);
        }
      },
      onLifecycle: (lifecycleEvent) => {
        if (adapterRef.current === adapter && loadSeqRef.current >= seqAtMount) {
          const current = snapshotRef.current;
          if (current && isEventOlderThanSnapshot(lifecycleEvent, current)) return;
          pushCountRef.current += 1;
          lastEventRef.current = lifecycleEvent;
          if (current) {
            storeSnapshot(applyLifecycleEvent(current, lifecycleEvent));
          }
        }
      },
      onLog: (logEvent) => {
        if (adapterRef.current === adapter && loadSeqRef.current >= seqAtMount) {
          pushedLogsRef.current = [
            logEvent,
            ...pushedLogsRef.current.filter((e) => e.id !== logEvent.id),
          ].slice(0, 120);
          if (snapshotRef.current) {
            storeSnapshot(appendDiagnosticLog(snapshotRef.current, logEvent));
          }
        }
      },
    });

    return () => {
      unsubscribe();
    };
  }, [adapterMode, commitSnapshot, loadAdapter, storeSnapshot]);

  const switchAdapterMode = useCallback(
    async (mode: AdapterMode) => {
      // Leaving the real adapter would hide a tunnel that is still routing traffic.
      if (guardsRef.current.sessionLocked) return;
      capsSeqRef.current += 1;
      setConnectPlan(null);
      setDiagnosticsPreview(null);
      pushedLogsRef.current = [];
      clearError();
      lastEventRef.current = null;
      storeSnapshot(null);
      setSessionPossible(false);
      setCapabilities(null);
      setSettings(null);
      setSettingsEdits({});
      setSettingsError(null);
      setAdapterMode(mode);
    },
    [clearError, storeSnapshot],
  );

  const recheckBackend = useCallback(async () => {
    setConnectPlan(null);
    await loadAdapter(adapterRef.current);
  }, [loadAdapter]);

  const retryLastAction = useCallback(async () => {
    const retry = lastRetryFnRef.current;
    if (!retry) return;
    await retry();
  }, []);

  /** Ends one action without hiding another that started in the meantime. */
  const clearPending = useCallback((key: string) => {
    setActionPending((current) => (current === key ? null : current));
  }, []);

  const runAction = useCallback(
    async (
      pendingKey: string,
      fn: () => Promise<void>,
      options?: { rethrow?: boolean },
    ) => {
      setActionPending(pendingKey);
      clearError();
      try {
        await fn();
      } catch (err) {
        recordActionError(err, () => runAction(pendingKey, fn));
        if (options?.rethrow) {
          throw err;
        }
      } finally {
        clearPending(pendingKey);
      }
    },
    [clearError, clearPending, recordActionError],
  );

  const switchDemoScenario = useCallback(
    async (scenario: DemoScenarioId) => {
      const adapter = adapterRef.current;
      if (!adapter.setDemoScenario) return;
      pushedLogsRef.current = [];
      await runAction("scenario", async () => {
        const next = await adapter.setDemoScenario!(scenario);
        setDemoScenario(scenario);
        commitSnapshot(next);
      });
    },
    [commitSnapshot, runAction],
  );

  const refreshSnapshot = useCallback(async () => {
    await runAction("refresh", async () => {
      await pullSnapshot(adapterRef.current);
    });
  }, [pullSnapshot, runAction]);

  const requestConnectPlan = useCallback(async () => {
    if (!guardsRef.current.canConnect) return;
    await runAction("plan", async () => {
      const plan = await adapterRef.current.planConnect();
      setConnectPlan(plan);
    });
  }, [runAction]);

  const disconnect = useCallback(async () => {
    const attempt = attemptRef.current;
    if (attempt) attempt.cancelled = true;
    setConnectPlan(null);
    await runAction("disconnect", async () => {
      commitSnapshot(await adapterRef.current.disconnect());
    });
  }, [commitSnapshot, runAction]);

  const cancelConnectPlan = useCallback(() => {
    setConnectPlan(null);
    if (attemptRef.current && !attemptRef.current.cancelled) {
      void disconnect();
    }
  }, [disconnect]);

  const confirmConnect = useCallback(async () => {
    const planId = connectPlan?.plan_id;
    if (!planId || attemptRef.current) return;
    if (!guardsRef.current.canConnect) {
      setConnectPlan(null);
      recordActionError(
        {
          code: "VALIDATION_ERROR",
          message: "The connection state changed while the plan was open.",
          action_hint: "Check the current state, then review a new plan.",
          retryable: false,
        } satisfies ContractError,
        null,
      );
      return;
    }

    const attempt = { cancelled: false };
    attemptRef.current = attempt;
    setConnecting(true);
    setActionPending("connect");
    clearError();
    try {
      const next = await adapterRef.current.connect(planId);
      commitSnapshot(next);
      // An unreadable reply to an accepted connect must not hide that a tunnel may be up.
      if (next.evidence_source === "unavailable") setSessionPossible(true);
      if (attempt.cancelled) {
        // The tunnel can come up after the first disconnect was answered, so take it down again.
        await disconnect();
      }
    } catch (err) {
      // A failed attempt that was already cancelled is what the user asked for.
      // Otherwise Retry must go back through a new plan, never straight to connect.
      if (!attempt.cancelled) recordActionError(err, requestConnectPlan);
    } finally {
      attemptRef.current = null;
      setConnecting(false);
      clearPending("connect");
      if (!attempt.cancelled) setConnectPlan(null);
    }
  }, [
    clearError,
    clearPending,
    commitSnapshot,
    connectPlan,
    disconnect,
    recordActionError,
    requestConnectPlan,
  ]);

  const refreshDiscovery = useCallback(
    async (overrides?: Record<string, AdapterClass>) => {
      await runAction("discover", async () => {
        await adapterRef.current.discoverAdapters(overrides);
        const [snapRes, cfgRes] = await Promise.allSettled([
          pullSnapshot(adapterRef.current),
          adapterRef.current.getSettings(),
        ]);
        if (snapRes.status === "rejected") {
          throw snapRes.reason;
        }
        if (cfgRes.status === "fulfilled") {
          setSettings(cfgRes.value);
          setSettingsError(null);
        } else {
          setSettings(null);
          setSettingsError(normalizeError(cfgRes.reason));
        }
      });
    },
    [pullSnapshot, runAction],
  );

  const setAnalyticsWindowSeconds = useCallback(
    async (seconds: number) => {
      setAnalyticsWindowState(seconds);
      analyticsWindowRef.current = seconds;
      try {
        await pullSnapshot(adapterRef.current);
      } catch (err) {
        recordActionError(err, () => setAnalyticsWindowSeconds(seconds));
      }
    },
    [pullSnapshot, recordActionError],
  );

  const runDoctor = useCallback(async () => {
    await runAction("doctor", async () => {
      await adapterRef.current.runDoctor();
      await pullSnapshot(adapterRef.current);
    });
  }, [pullSnapshot, runAction]);

  const runProbes = useCallback(
    async (req?: ProbeRequest) => {
      await runAction("probes", async () => {
        await adapterRef.current.runProbes(req);
        await pullSnapshot(adapterRef.current);
      });
    },
    [pullSnapshot, runAction],
  );

  const saveSettings = useCallback(
    async (patch: AppSettingsPatch) => {
      await runAction(
        "settings",
        async () => {
          const saved = await adapterRef.current.updateSettings(patch);
          setSettings(saved);
          // Keep anything typed while the save was running.
          setSettingsEdits((current) => (current === patch ? {} : current));
          setSettingsError(null);
          themeChosenRef.current = false;
          setThemePreference(saved.preferences.theme);
          setThemeState(resolveThemePreference(saved.preferences.theme));
          await pullSnapshot(adapterRef.current);
        },
        { rethrow: true },
      );
    },
    [pullSnapshot, runAction],
  );

  const updatePathPreference = useCallback(
    async (patch: PathPreferencePatch) => {
      await runAction("preference", async () => {
        const nextSnap = await adapterRef.current.setPathPreference(patch);
        commitSnapshot(nextSnap);
      });
    },
    [commitSnapshot, runAction],
  );

  const requestDiagnosticsExport = useCallback(async () => {
    await runAction("diagnostics", async () => {
      const preview = await adapterRef.current.exportDiagnosticsPreview();
      setDiagnosticsPreview(preview);
    });
  }, [runAction]);

  const closeDiagnosticsPreview = useCallback(() => {
    setDiagnosticsPreview(null);
  }, []);

  const setTheme = useCallback((nextTheme: "dark" | "light" | "system") => {
    themeChosenRef.current = true;
    setThemePreference(nextTheme);
    setThemeState(resolveThemePreference(nextTheme));
  }, []);

  const adapterDescriptors = useMemo(() => listAdapterDescriptors(), []);

  const value = useMemo<AppStateContextValue>(
    () => ({
      adapterMode,
      adapterDescriptors,
      demoScenarios,
      demoScenario,
      analyticsWindowSeconds,
      capabilities,
      snapshot,
      settings,
      settingsEdits,
      setSettingsEdits,
      settingsError,
      loading,
      actionPending,
      error,
      canRetryError,
      theme,
      connectPlan,
      diagnosticsPreview,
      sessionPossible,
      connecting,
      canConnect,
      canDisconnect,
      switchAdapterMode,
      recheckBackend,
      retryLastAction,
      switchDemoScenario,
      setAnalyticsWindowSeconds,
      refreshSnapshot,
      requestConnectPlan,
      cancelConnectPlan,
      confirmConnect,
      disconnect,
      refreshDiscovery,
      runDoctor,
      runProbes,
      saveSettings,
      updatePathPreference,
      requestDiagnosticsExport,
      closeDiagnosticsPreview,
      setTheme,
      clearError,
    }),
    [
      adapterMode,
      adapterDescriptors,
      demoScenarios,
      demoScenario,
      analyticsWindowSeconds,
      capabilities,
      snapshot,
      settings,
      settingsEdits,
      settingsError,
      loading,
      actionPending,
      error,
      canRetryError,
      theme,
      connectPlan,
      diagnosticsPreview,
      sessionPossible,
      connecting,
      canConnect,
      canDisconnect,
      switchAdapterMode,
      recheckBackend,
      retryLastAction,
      switchDemoScenario,
      setAnalyticsWindowSeconds,
      refreshSnapshot,
      requestConnectPlan,
      cancelConnectPlan,
      confirmConnect,
      disconnect,
      refreshDiscovery,
      runDoctor,
      runProbes,
      saveSettings,
      updatePathPreference,
      requestDiagnosticsExport,
      closeDiagnosticsPreview,
      setTheme,
      clearError,
    ],
  );

  return <AppStateContext.Provider value={value}>{children}</AppStateContext.Provider>;
}

export function useAppState(): AppStateContextValue {
  const ctx = useContext(AppStateContext);
  if (!ctx) {
    throw new Error("useAppState must be used inside AppStateProvider");
  }
  return ctx;
}
