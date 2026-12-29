import type {
  AdapterClass,
  AppSettings,
  BackendCapabilities,
  ConnectDryRunPlan,
  DashboardSnapshot,
  DiagnosticBundlePreview,
  DiscoverySnapshot,
  DoctorReport,
  PathPreferencePatch,
  ProbeReport,
  ProbeRequest,
} from "@/contracts/backend";

export type DemoScenarioId =
  | "multi-wan-4path"
  | "failover-outage"
  | "duplicate-subnet"
  | "empty-adapters";

export interface DemoScenarioMeta {
  id: DemoScenarioId;
  label: string;
  summary: string;
}

export interface BackendAdapter {
  readonly id: string;
  getCapabilities(): Promise<BackendCapabilities>;
  getSnapshot(windowSeconds?: number): Promise<DashboardSnapshot>;
  discoverAdapters(overrides?: Record<string, AdapterClass>): Promise<DiscoverySnapshot>;
  runDoctor(overrides?: Record<string, AdapterClass>): Promise<DoctorReport>;
  runProbes(request?: ProbeRequest): Promise<ProbeReport>;
  planConnect(): Promise<ConnectDryRunPlan>;
  connect(confirmed: boolean): Promise<DashboardSnapshot>;
  disconnect(): Promise<DashboardSnapshot>;
  getSettings(): Promise<AppSettings>;
  updateSettings(settings: AppSettings): Promise<AppSettings>;
  setPathPreference(patch: PathPreferencePatch): Promise<DashboardSnapshot>;
  exportDiagnosticsPreview(): Promise<DiagnosticBundlePreview>;
  subscribeSnapshots?(onSnapshot: (snapshot: DashboardSnapshot) => void): () => void;
  setDemoScenario?(scenario: DemoScenarioId): Promise<DashboardSnapshot>;
  getDemoScenario?(): DemoScenarioId;
}
