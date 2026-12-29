import type {
  AdapterClass,
  AppSettings,
  AppSettingsPatch,
  BackendCapabilities,
  ConnectDryRunPlan,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  DiagnosticEvent,
  DiscoverySnapshot,
  DoctorReport,
  LifecycleEvent,
  PathPreferencePatch,
  ProbeReport,
  ProbeRequest,
} from "@/contracts/backend";

export type DemoScenarioId =
  | "multi-wan-4path"
  | "single-wan"
  | "failover-outage"
  | "duplicate-subnet"
  | "connecting-handshake"
  | "empty-adapters";

export interface DemoScenarioMeta {
  id: DemoScenarioId;
  label: string;
  summary: string;
}

export interface AdapterEventHandlers {
  onSnapshot?: (snapshot: DashboardSnapshot) => void;
  onLifecycle?: (event: LifecycleEvent) => void;
  onLog?: (event: DiagnosticEvent) => void;
}

export interface BackendAdapter {
  readonly id: string;
  getCapabilities(): Promise<BackendCapabilities>;
  getSnapshot(windowSeconds?: number): Promise<DashboardSnapshot>;
  discoverAdapters(overrides?: Record<string, AdapterClass>): Promise<DiscoverySnapshot>;
  runDoctor(overrides?: Record<string, AdapterClass>): Promise<DoctorReport>;
  runProbes(request?: ProbeRequest): Promise<ProbeReport>;
  planConnect(): Promise<ConnectDryRunPlan>;
  connect(planId: string): Promise<DashboardSnapshot>;
  disconnect(): Promise<DashboardSnapshot>;
  getSettings(): Promise<AppSettings>;
  updateSettings(patch: AppSettingsPatch): Promise<AppSettings>;
  setPathPreference(patch: PathPreferencePatch): Promise<DashboardSnapshot>;
  exportDiagnosticsPreview(): Promise<DiagnosticBundlePreview>;
  subscribeSnapshots?(onSnapshot: (snapshot: DashboardSnapshot) => void): () => void;
  subscribeLifecycle?(onLifecycle: (event: LifecycleEvent) => void): () => void;
  subscribeLogs?(onLog: (event: DiagnosticEvent) => void): () => void;
  getDemoScenarios?(): DemoScenarioMeta[];
  setDemoScenario?(scenario: DemoScenarioId): Promise<DashboardSnapshot>;
  getDemoScenario?(): DemoScenarioId;
}

/**
 * Subscribe to all supported snapshot, lifecycle, and log push channels on an
 * adapter and return a single idempotent cleanup function.
 */
export function subscribeToAdapterEvents(
  adapter: BackendAdapter,
  handlers: AdapterEventHandlers,
): () => void {
  const unsubs: Array<() => void> = [];
  if (handlers.onSnapshot && adapter.subscribeSnapshots) {
    unsubs.push(adapter.subscribeSnapshots(handlers.onSnapshot));
  }
  if (handlers.onLifecycle && adapter.subscribeLifecycle) {
    unsubs.push(adapter.subscribeLifecycle(handlers.onLifecycle));
  }
  if (handlers.onLog && adapter.subscribeLogs) {
    unsubs.push(adapter.subscribeLogs(handlers.onLog));
  }

  let cleaned = false;
  return () => {
    if (cleaned) return;
    cleaned = true;
    for (const unsub of unsubs) {
      unsub();
    }
  };
}
