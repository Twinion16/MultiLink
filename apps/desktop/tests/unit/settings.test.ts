import { describe, expect, it } from "vitest";
import { DEFAULT_DEMO_SETTINGS } from "@/adapters/demo-data";
import { applySettingsPatch, diffSettings, validateSettingsPatch } from "@/lib/settings";

const base = DEFAULT_DEMO_SETTINGS;
const KEY = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

describe("settings patch", () => {
  it("contains only changed fields and never path preferences", () => {
    const draft = {
      ...base,
      configured_inner_mtu: 1300,
      server: { ...base.server, port: 4000 },
      path_preferences: { x: { enabled: true, priority: 1, backup: false, data_limit_gb: null } },
    };
    expect(diffSettings(base, draft)).toEqual({ configured_inner_mtu: 1300, server: { port: 4000 } });
    expect(diffSettings(base, structuredClone(base))).toEqual({});
  });

  it("records added and removed adapter overrides one by one", () => {
    const from = { ...base, adapter_overrides: { a: "wifi", b: "wifi" } as const };
    const to = { ...base, adapter_overrides: { a: "wifi", c: "ethernet" } as const };
    const patch = diffSettings(from, to);
    expect(patch).toEqual({ adapter_overrides: { b: null, c: "ethernet" } });
    expect(applySettingsPatch(from, patch)).toEqual(to);
  });

  it("applies on top of newer settings without undoing them", () => {
    const newer = { ...base, policy: "latency" as const };
    expect(applySettingsPatch(newer, { reorder_timeout_ms: 9 })).toEqual({
      ...newer,
      reorder_timeout_ms: 9,
    });
  });
});

describe("settings validation", () => {
  const check = (patch: Parameters<typeof validateSettingsPatch>[0]) =>
    validateSettingsPatch(patch, applySettingsPatch(base, patch));

  it.each([
    [{ reorder_timeout_ms: Number.NaN }, /Reorder timeout/],
    [{ reorder_timeout_ms: 1.5 }, /Reorder timeout/],
    [{ configured_inner_mtu: 400 }, /576 and 1400/],
    [{ server: { port: 70000 } }, /port/],
    [{ server: { host: "  " } }, /host/i],
    [{ server: { host: "a b" } }, /host/i],
    [{ server: { server_public_key: "not a key" } }, /public key/],
    [{ server: { server_public_key: KEY.slice(0, -1) } }, /public key/],
  ])("rejects %j", (patch, message) => {
    expect(check(patch)).toMatch(message);
  });

  it("accepts a 32-byte key as base64 or hex", () => {
    expect(check({ server: { server_public_key: KEY } })).toBeNull();
    expect(check({ server: { server_public_key: "ab".repeat(32) } })).toBeNull();
  });

  it("does not block an unrelated edit because of a key that was already stored", () => {
    expect(check({ configured_inner_mtu: 1300 })).toBeNull();
  });
});
