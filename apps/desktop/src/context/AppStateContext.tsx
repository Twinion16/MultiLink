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
  BackendCapabilities,
  ConnectDryRunPlan,
  ContractError,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  DiagnosticEvent,
  PathPreferencePatch,
  ProbeRequest,
} from "@/contracts/backend";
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
  saveSettings: (next: AppSettings) => Promise<void>;
  updatePathPreference: (patch: PathPreferencePatch) => Promise<void>;
  requestDiagnosticsExport: () => Promise<void>;
  closeDiagnosticsPreview: () => void;
  setTheme: (theme: "dark" | "light") => void;
  clearError: () => void;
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
  const lastRetryFnRef = useRef<(() => Promise<void>) | null>(null);
  const pushedLogsRef = useRef<DiagnosticEvent[]>([]);

  const [capabilities, setCapabilities] = useState<BackendCapabilities | null>(null);
  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [settingsError, setSettingsError] = useState<ContractError | null>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [actionPending, setActionPending] = useState<string | null>(null);
  const [error, setError] = useState<ContractError | null>(null);
  const [canRetryError, setCanRetryError] = useState<boolean>(false);
  const [theme, setThemeState] = useState<"dark" | "light">("dark");
  const [connectPlan, setConnectPlan] = useState<ConnectDryRunPlan | null>(null);
  const [diagnosticsPreview, setDiagnosticsPreview] = useState<DiagnosticBundlePreview | null>(null);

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

  const commitSnapshot = useCallback((next: DashboardSnapshot) => {
    setSnapshot(mergeDiagnosticLogs(next, pushedLogsRef.current));
  }, []);

  const clearError = useCallback(() => {
    lastRetryFnRef.current = null;
    setCanRetryError(false);
    setError(null);
  }, []);

  const loadAdapter = useCallback(
    async (adapter: BackendAdapter) => {
      const seq = ++loadSeqRef.current;
      setLoading(true);
      clearError();
      setDemoScenarios(adapter.getDemoScenarios?.() ?? []);
      if (adapter.getDemoScenario) {
        setDemoScenario(adapter.getDemoScenario());
      }
      try {
        const [capsRes, snapRes, cfgRes] = await Promise.allSettled([
          adapter.getCapabilities(),
          adapter.getSnapshot(analyticsWindowRef.current),
          adapter.getSettings(),
        ]);
        if (seq !== loadSeqRef.current) return;

        if (capsRes.status === "fulfilled") {
          setCapabilities(capsRes.value);
        } else {
          setCapabilities(null);
          recordActionError(capsRes.reason, () => loadAdapter(adapter));
        }

        if (snapRes.status === "fulfilled") {
          commitSnapshot(snapRes.value);
        } else {
          setSnapshot(null);
          recordActionError(snapRes.reason, () => loadAdapter(adapter));
        }

        if (cfgRes.status === "fulfilled") {
          setSettings(cfgRes.value);
          setSettingsError(null);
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
    [clearError, commitSnapshot, recordActionError],
  );

  useEffect(() => {
    const adapter = createBackendAdapter(adapterMode);
    adapterRef.current = adapter;
    const seqAtMount = loadSeqRef.current + 1;
    void loadAdapter(adapter);

    const unsubscribe = subscribeToAdapterEvents(adapter, {
      onSnapshot: (nextSnap) => {
        if (adapterRef.current === adapter && loadSeqRef.current >= seqAtMount) {
          commitSnapshot(nextSnap);
        }
      },
      onLifecycle: (lifecycleEvent) => {
        if (adapterRef.current === adapter && loadSeqRef.current >= seqAtMount) {
          setSnapshot((prev) => (prev ? applyLifecycleEvent(prev, lifecycleEvent) : prev));
        }
      },
      onLog: (logEvent) => {
        if (adapterRef.current === adapter && loadSeqRef.current >= seqAtMount) {
          pushedLogsRef.current = [
            logEvent,
            ...pushedLogsRef.current.filter((e) => e.id !== logEvent.id),
          ].slice(0, 120);
          setSnapshot((prev) => (prev ? appendDiagnosticLog(prev, logEvent) : prev));
        }
      },
    });

    return () => {
      unsubscribe();
    };
  }, [adapterMode, commitSnapshot, loadAdapter]);

  const switchAdapterMode = useCallback(
    async (mode: AdapterMode) => {
      setConnectPlan(null);
      setDiagnosticsPreview(null);
      pushedLogsRef.current = [];
      clearError();
      setSnapshot(null);
      setCapabilities(null);
      setSettings(null);
      setSettingsError(null);
      setAdapterMode(mode);
    },
    [clearError],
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
        setActionPending(null);
      }
    },
    [clearError, recordActionError],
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
      const next = await adapterRef.current.getSnapshot(analyticsWindowRef.current);
      commitSnapshot(next);
    });
  }, [commitSnapshot, runAction]);

  const requestConnectPlan = useCallback(async () => {
    await runAction("plan", async () => {
      const plan = await adapterRef.current.planConnect();
      setConnectPlan(plan);
    });
  }, [runAction]);

  const cancelConnectPlan = useCallback(() => {
    setConnectPlan(null);
  }, []);

  const confirmConnect = useCallback(async () => {
    setActionPending("connect");
    clearError();
    try {
      const next = await adapterRef.current.connect(true);
      commitSnapshot(next);
      setConnectPlan(null);
    } catch (err) {
      recordActionError(err, confirmConnect);
      setConnectPlan(null);
    } finally {
      setActionPending(null);
    }
  }, [clearError, commitSnapshot, recordActionError]);

  const disconnect = useCallback(async () => {
    await runAction("disconnect", async () => {
      const next = await adapterRef.current.disconnect();
      commitSnapshot(next);
    });
  }, [commitSnapshot, runAction]);

  const refreshDiscovery = useCallback(
    async (overrides?: Record<string, AdapterClass>) => {
      await runAction("discover", async () => {
        await adapterRef.current.discoverAdapters(overrides);
        const [snapRes, cfgRes] = await Promise.allSettled([
          adapterRef.current.getSnapshot(analyticsWindowRef.current),
          adapterRef.current.getSettings(),
        ]);
        if (snapRes.status === "fulfilled") {
          commitSnapshot(snapRes.value);
        } else {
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
    [commitSnapshot, runAction],
  );

  const setAnalyticsWindowSeconds = useCallback(
    async (seconds: number) => {
      setAnalyticsWindowState(seconds);
      analyticsWindowRef.current = seconds;
      try {
        const next = await adapterRef.current.getSnapshot(seconds);
        commitSnapshot(next);
      } catch (err) {
        recordActionError(err, () => setAnalyticsWindowSeconds(seconds));
      }
    },
    [commitSnapshot, recordActionError],
  );

  const runDoctor = useCallback(async () => {
    await runAction("doctor", async () => {
      await adapterRef.current.runDoctor();
      const next = await adapterRef.current.getSnapshot(analyticsWindowRef.current);
      commitSnapshot(next);
    });
  }, [commitSnapshot, runAction]);

  const runProbes = useCallback(
    async (req?: ProbeRequest) => {
      await runAction("probes", async () => {
        await adapterRef.current.runProbes(req);
        const next = await adapterRef.current.getSnapshot(analyticsWindowRef.current);
        commitSnapshot(next);
      });
    },
    [commitSnapshot, runAction],
  );

  const saveSettings = useCallback(
    async (nextSettings: AppSettings) => {
      await runAction(
        "settings",
        async () => {
          const saved = await adapterRef.current.updateSettings(nextSettings);
          setSettings(saved);
          setSettingsError(null);
          setThemeState(saved.preferences.theme === "light" ? "light" : "dark");
          const nextSnap = await adapterRef.current.getSnapshot(analyticsWindowRef.current);
          commitSnapshot(nextSnap);
        },
        { rethrow: true },
      );
    },
    [commitSnapshot, runAction],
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

  const setTheme = useCallback((nextTheme: "dark" | "light") => {
    setThemeState(nextTheme);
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
      settingsError,
      loading,
      actionPending,
      error,
      canRetryError,
      theme,
      connectPlan,
      diagnosticsPreview,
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
      settingsError,
      loading,
      actionPending,
      error,
      canRetryError,
      theme,
      connectPlan,
      diagnosticsPreview,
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
