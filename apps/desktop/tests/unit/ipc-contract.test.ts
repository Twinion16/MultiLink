import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import requests from "../contract/ipc-requests.json" with { type: "json" };

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const { TauriIpcAdapter } = await import("@/adapters/tauri-ipc");

type Args<K extends keyof InstanceType<typeof TauriIpcAdapter>> = Parameters<
  Extract<InstanceType<typeof TauriIpcAdapter>[K], (...args: never[]) => unknown>
>;

const sent = (command: string) => {
  const request = requests.find((r) => r.command === command);
  if (!request) throw new Error(`No contract entry for ${command}`);
  return request.args as { request?: unknown; patch?: unknown };
};

const capabilities = {
  adapter_id: "test",
  backend_version: null,
  protocol_version: 1,
  evidence_source: "field",
  max_paths_supported: null,
  features: {
    discovery: true,
    doctor: true,
    probes: true,
    tunnel_control: true,
    wintun_routing: true,
    secret_storage: true,
    live_analytics: true,
    diagnostic_export: true,
  },
  unavailable_reason: null,
};

beforeEach(() => {
  vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
  invoke
    .mockReset()
    .mockImplementation(async (command: string) =>
      command === "ml_get_capabilities" ? capabilities : {},
    );
});
afterEach(() => vi.unstubAllGlobals());

describe("UT-10 IPC argument contract", () => {
  it("sends exactly the requests the Rust commands are tested with", async () => {
    const adapter = new TauriIpcAdapter();
    const overrides = { "Wi-Fi": "ethernet" } as const;
    const attempts = [
      () => adapter.getCapabilities(),
      () => adapter.getSnapshot(300),
      () => adapter.discoverAdapters(overrides),
      () => adapter.runDoctor(overrides),
      () => adapter.runProbes((sent("ml_run_probes").request) as Args<"runProbes">[0]),
      () => adapter.planConnect(),
      () => adapter.connect("plan-1"),
      () => adapter.disconnect(),
      () => adapter.getSettings(),
      () => adapter.updateSettings((sent("ml_update_settings").patch) as Args<"updateSettings">[0]),
      () => adapter.setPathPreference((sent("ml_set_path_preference").patch) as Args<"setPathPreference">[0]),
      () => adapter.exportDiagnosticsPreview(),
    ];
    // Replies are deliberately empty; only what was sent matters here.
    for (const attempt of attempts) await attempt().catch(() => undefined);

    const calls = new Map(invoke.mock.calls.map(([command, args]) => [command, args ?? {}]));
    // JSON is what crosses the bridge, so compare after dropping undefined fields.
    expect(JSON.parse(JSON.stringify([...calls]))).toEqual(
      expect.arrayContaining(requests.map((r) => [r.command, r.args])),
    );
    expect(calls.size).toBe(requests.length);
  });
});
