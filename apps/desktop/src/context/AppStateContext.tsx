import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createBackendAdapter, defaultAdapterMode, type AdapterMode } from "@/adapters/registry";
import type { BackendAdapter, DemoScenarioId } from "@/adapters/types";
import type {
  AdapterClass,
  AppSettings,
  BackendCapabilities,
  ConnectDryRunPlan,
  ContractError,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  PathPreferencePatch,
  ProbeRequest,
} from "@/contracts/backend";

interface AppStateContextValue {
  adapterMode: AdapterMode;
  demoScenario: DemoScenarioId;
  analyticsWindowSeconds: number;
  capabilities: BackendCapabilities | null;
  snapshot: DashboardSnapshot | null;
  settings: AppSettings | null;
  loading: boolean;
  actionPending: string | null;
  error: ContractError | null;
  theme: "dark" | "light";
  connectPlan: ConnectDryRunPlan | null;
  diagnosticsPreview: DiagnosticBundlePreview | null;
  switchAdapterMode: (mode: AdapterMode) => Promise<void>;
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
  const [demoScenario, setDemoScenario] = useState<DemoScenarioId>("multi-wan-4path");
  const [analyticsWindowSeconds, setAnalyticsWindowState] = useState<number>(60);
  const adapterRef = useRef<BackendAdapter>(createBackendAdapter(adapterMode));

  const [capabilities, setCapabilities] = useState<BackendCapabilities | null>(null);
  const [snapshot, setSnapshot] = useState<DashboardSnapshot | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [actionPending, setActionPending] = useState<string | null>(null);
  const [error, setError] = useState<ContractError | null>(null);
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

  const loadAdapter = useCallback(async (adapter: BackendAdapter) => {
    setLoading(true);
    setError(null);
    try {
      const [caps, snap, cfg] = await Promise.all([
        adapter.getCapabilities(),
        adapter.getSnapshot(),
        adapter.getSettings(),
      ]);
      setCapabilities(caps);
      setSnapshot(snap);
      setSettings(cfg);
      if (adapter.getDemoScenario) {
        setDemoScenario(adapter.getDemoScenario());
      }
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    const adapter = createBackendAdapter(adapterMode);
    adapterRef.current = adapter;
    void loadAdapter(adapter);

    const unsubscribe = adapter.subscribeSnapshots?.((nextSnap) => {
      setSnapshot(nextSnap);
    });
    return () => {
      unsubscribe?.();
    };
  }, [adapterMode, loadAdapter]);

  const switchAdapterMode = useCallback(async (mode: AdapterMode) => {
    setConnectPlan(null);
    setDiagnosticsPreview(null);
    setAdapterMode(mode);
  }, []);

  const switchDemoScenario = useCallback(async (scenario: DemoScenarioId) => {
    const adapter = adapterRef.current;
    if (!adapter.setDemoScenario) return;
    setActionPending("scenario");
    setError(null);
    try {
      const next = await adapter.setDemoScenario(scenario);
      setDemoScenario(scenario);
      setSnapshot(next);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const refreshSnapshot = useCallback(async () => {
    setActionPending("refresh");
    setError(null);
    try {
      const next = await adapterRef.current.getSnapshot();
      setSnapshot(next);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const requestConnectPlan = useCallback(async () => {
    setActionPending("plan");
    setError(null);
    try {
      const plan = await adapterRef.current.planConnect();
      setConnectPlan(plan);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const cancelConnectPlan = useCallback(() => {
    setConnectPlan(null);
  }, []);

  const confirmConnect = useCallback(async () => {
    setActionPending("connect");
    setError(null);
    try {
      const next = await adapterRef.current.connect(true);
      setSnapshot(next);
      setConnectPlan(null);
    } catch (err) {
      setError(normalizeError(err));
      setConnectPlan(null);
    } finally {
      setActionPending(null);
    }
  }, []);

  const disconnect = useCallback(async () => {
    setActionPending("disconnect");
    setError(null);
    try {
      const next = await adapterRef.current.disconnect();
      setSnapshot(next);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const refreshDiscovery = useCallback(async (overrides?: Record<string, AdapterClass>) => {
    setActionPending("discover");
    setError(null);
    try {
      await adapterRef.current.discoverAdapters(overrides);
      const [next, nextCfg] = await Promise.all([
        adapterRef.current.getSnapshot(),
        adapterRef.current.getSettings(),
      ]);
      setSnapshot(next);
      setSettings(nextCfg);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const setAnalyticsWindowSeconds = useCallback(async (seconds: number) => {
    setAnalyticsWindowState(seconds);
    try {
      const next = await adapterRef.current.getSnapshot(seconds);
      setSnapshot(next);
    } catch (err) {
      setError(normalizeError(err));
    }
  }, []);

  const runDoctor = useCallback(async () => {
    setActionPending("doctor");
    setError(null);
    try {
      await adapterRef.current.runDoctor();
      const next = await adapterRef.current.getSnapshot();
      setSnapshot(next);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const runProbes = useCallback(async (req?: ProbeRequest) => {
    setActionPending("probes");
    setError(null);
    try {
      await adapterRef.current.runProbes(req);
      const next = await adapterRef.current.getSnapshot();
      setSnapshot(next);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const saveSettings = useCallback(async (nextSettings: AppSettings) => {
    setActionPending("settings");
    setError(null);
    try {
      const saved = await adapterRef.current.updateSettings(nextSettings);
      setSettings(saved);
      setThemeState(saved.preferences.theme === "light" ? "light" : "dark");
      const nextSnap = await adapterRef.current.getSnapshot();
      setSnapshot(nextSnap);
    } catch (err) {
      setError(normalizeError(err));
      throw err;
    } finally {
      setActionPending(null);
    }
  }, []);

  const updatePathPreference = useCallback(async (patch: PathPreferencePatch) => {
    setActionPending("preference");
    setError(null);
    try {
      const nextSnap = await adapterRef.current.setPathPreference(patch);
      setSnapshot(nextSnap);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const requestDiagnosticsExport = useCallback(async () => {
    setActionPending("diagnostics");
    setError(null);
    try {
      const preview = await adapterRef.current.exportDiagnosticsPreview();
      setDiagnosticsPreview(preview);
    } catch (err) {
      setError(normalizeError(err));
    } finally {
      setActionPending(null);
    }
  }, []);

  const closeDiagnosticsPreview = useCallback(() => {
    setDiagnosticsPreview(null);
  }, []);

  const setTheme = useCallback((nextTheme: "dark" | "light") => {
    setThemeState(nextTheme);
  }, []);

  const clearError = useCallback(() => {
    setError(null);
  }, []);

  const value = useMemo<AppStateContextValue>(
    () => ({
      adapterMode,
      demoScenario,
      analyticsWindowSeconds,
      capabilities,
      snapshot,
      settings,
      loading,
      actionPending,
      error,
      theme,
      connectPlan,
      diagnosticsPreview,
      switchAdapterMode,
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
      demoScenario,
      analyticsWindowSeconds,
      capabilities,
      snapshot,
      settings,
      loading,
      actionPending,
      error,
      theme,
      connectPlan,
      diagnosticsPreview,
      switchAdapterMode,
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
