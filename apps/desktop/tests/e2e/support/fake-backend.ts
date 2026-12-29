import type { Page } from "@playwright/test";
import type { ConnectionLifecycleState, EvidenceSource } from "../../../src/contracts/backend";
import { buildMockTauriInitScript } from "./mock-tauri";

export interface FakeBackendOptions {
  /** Theme stored in the backend settings. */
  theme?: "dark" | "light";
  lifecycle?: ConnectionLifecycleState;
  evidence?: EvidenceSource;
  connectFails?: boolean;
  /** The backend reports a session but does not offer tunnel control. */
  readOnly?: boolean;
  /** Dotted snapshot field that is dropped from every snapshot, e.g. "connection.lifecycle". */
  dropField?: string;
  /** Milliseconds each command takes, keyed by command name. */
  delays?: Record<string, number>;
}

export interface FakeBackend {
  tunnel: ConnectionLifecycleState;
  calls: Array<{ cmd: string; args: Record<string, unknown> }>;
  push: (lifecycle: ConnectionLifecycleState) => Promise<void>;
  options: FakeBackendOptions;
}

type FakeWindow = Window & {
  __fake: FakeBackend;
  __emitTauriEvent: (event: string, payload: unknown) => void;
  __TAURI_INTERNALS__: {
    invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
  };
};

/**
 * Loads the app against a mocked Tauri runtime whose tunnel really changes state,
 * so a test can compare what the UI says with what the backend is doing.
 */
export async function openWithFakeBackend(page: Page, options: FakeBackendOptions = {}) {
  await page.addInitScript(buildMockTauriInitScript(), {});
  await page.addInitScript((opts: FakeBackendOptions) => {
    const win = window as unknown as FakeWindow;
    const base = win.__TAURI_INTERNALS__.invoke;
    let sequence = 0;
    let issuedPlans = 0;
    let openPlan: string | null = null;

    const snapshot = async (lifecycle = fake.tunnel) => {
      sequence += 1;
      const stamp = sequence;
      const snap = (await base("ml_get_snapshot", {})) as {
        evidence_source: string;
        freshness: Record<string, unknown>;
        connection: Record<string, unknown>;
      };
      snap.evidence_source = opts.evidence ?? "field";
      snap.freshness = { ...snap.freshness, instance_id: "fake-1", sequence: stamp };
      snap.connection.lifecycle = lifecycle;
      if (lifecycle === "disconnected") snap.connection.session_id = null;
      if (opts.dropField) {
        const keys = opts.dropField.split(".");
        const last = keys.pop() as string;
        delete keys.reduce<any>((node, key) => node[key], snap)[last];
      }
      return snap;
    };

    const fake: FakeBackend = {
      tunnel: opts.lifecycle ?? "connected",
      calls: [],
      options: opts,
      push: async (lifecycle) => {
        fake.tunnel = lifecycle;
        win.__emitTauriEvent("multilink://snapshot", await snapshot());
      },
    };
    win.__fake = fake;

    win.__TAURI_INTERNALS__.invoke = async (cmd, args = {}) => {
      if (!cmd.startsWith("ml_")) return base(cmd, args);
      fake.calls.push({ cmd, args });
      // Captured before the delay, like a reply that was already on its way.
      const early = cmd === "ml_get_snapshot" ? await snapshot() : null;
      const delay = opts.delays?.[cmd];
      if (delay) await new Promise((resolve) => setTimeout(resolve, delay));

      switch (cmd) {
        case "ml_get_snapshot":
          return early;
        case "ml_get_capabilities": {
          const caps = (await base(cmd)) as { features: Record<string, boolean> };
          if (opts.readOnly) caps.features.tunnel_control = false;
          return caps;
        }
        case "ml_plan_connect":
          issuedPlans += 1;
          openPlan = `plan-${issuedPlans}`;
          return {
            plan_id: openPlan,
            requires_elevation: true,
            simulated_only: false,
            selected_paths: [],
            planned_actions: [{ category: "route", description: "Change routes", reversible: true }],
            warnings: [],
            rollback_summary: "Restore routes",
          };
        case "ml_connect": {
          const request = args.request as { plan_id?: string; confirmed?: boolean } | undefined;
          if (!request?.confirmed || !request.plan_id || request.plan_id !== openPlan) {
            throw { code: "VALIDATION_ERROR", message: "Unknown plan", action_hint: null, retryable: true };
          }
          openPlan = null;
          if (opts.connectFails) {
            throw { code: "HANDSHAKE_FAILED", message: "Handshake timeout", action_hint: null, retryable: true };
          }
          fake.tunnel = "connected";
          return snapshot();
        }
        case "ml_disconnect":
          fake.tunnel = "disconnected";
          return snapshot();
        case "ml_set_path_preference":
          return snapshot();
        case "ml_update_settings": {
          const current = (await base("ml_get_settings")) as Record<string, unknown>;
          return { ...current, ...(args.patch as Record<string, unknown>), server: current.server, preferences: current.preferences };
        }
        case "ml_get_settings": {
          const stored = (await base(cmd)) as { preferences: Record<string, unknown> };
          return { ...stored, preferences: { ...stored.preferences, theme: opts.theme ?? "dark" } };
        }
        default:
          return base(cmd, args);
      }
    };
  }, options);
  await page.goto("/");

  return {
    tunnel: () => page.evaluate(() => (window as unknown as FakeWindow).__fake.tunnel),
    count: (cmd: string) =>
      page.evaluate(
        (name) => (window as unknown as FakeWindow).__fake.calls.filter((c) => c.cmd === name).length,
        cmd,
      ),
    args: (cmd: string) =>
      page.evaluate(
        (name) =>
          (window as unknown as FakeWindow).__fake.calls.filter((c) => c.cmd === name).map((c) => c.args),
        cmd,
      ),
    push: (lifecycle: ConnectionLifecycleState) =>
      page.evaluate((next) => (window as unknown as FakeWindow).__fake.push(next), lifecycle),
    emit: (event: string, payload: unknown) =>
      page.evaluate(
        ([name, body]) => (window as unknown as FakeWindow).__emitTauriEvent(name as string, body),
        [event, payload] as const,
      ),
  };
}
