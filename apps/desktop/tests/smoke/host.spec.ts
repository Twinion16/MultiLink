import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { chromium, expect, test } from "@playwright/test";
import requests from "../contract/ipc-requests.json" with { type: "json" };

// Drives the compiled Tauri executable through WebView2's DevTools port, so the
// real Rust commands, CSP and capability file are exercised instead of a mock.
// The port comes from tauri.smoke.conf.json; run "npm run build:host" first.
const exe = path.resolve("src-tauri/target/debug/multilink-desktop.exe");
const port = 9333;

const SERVICE_COMMANDS = new Set(["ml_plan_connect", "ml_connect", "ml_disconnect"]);

let app: ChildProcess;
let profile: string;
let output = "";

test.beforeAll(() => {
  profile = mkdtempSync(path.join(tmpdir(), "multilink-smoke-"));
  app = spawn(exe, [], {
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: profile,
      MULTILINK_DESKTOP_CONFIG_DIR: profile,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  app.stdout?.on("data", (chunk) => (output += chunk));
  app.stderr?.on("data", (chunk) => (output += chunk));
});

test.afterAll(async () => {
  // WebView2 runs in child processes that outlive a plain kill and hold the profile open.
  if (app.pid && app.exitCode === null) {
    spawnSync("taskkill", ["/PID", String(app.pid), "/T", "/F"]);
  }
  await expect(() => rmSync(profile, { recursive: true, force: true })).toPass({ timeout: 20000 });
});

test("built Tauri app serves real read-only discovery while reporting service unavailable", async () => {
  await expect
    .poll(
      () =>
        fetch(`http://127.0.0.1:${port}/json/version`).then(
          (r) => r.ok,
          () => false,
        ),
      {
        timeout: 45000,
        message: "WebView2 did not open its DevTools port",
      },
    )
    .toBe(true)
    .catch((err: Error) => {
      throw new Error(`${err.message}\napp exit code: ${app.exitCode}\napp output: ${output || "none"}`);
    });
  const browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const context = browser.contexts()[0];
  await expect.poll(() => context.pages().length).toBeGreaterThan(0);
  const page = context.pages()[0];

  const banner = page.getByRole("region", { name: "Backend data source status" });
  await expect(banner).toContainText("LOCAL (READ-ONLY)", { timeout: 30000 });
  // Proves capabilities and snapshot came from the real Rust multilink-core/control backend.
  await expect(
    banner.getByTitle(
      /Live read-only Windows adapter discovery|Read-only Windows discovery|The MultiLink service is not running/,
    ),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();
  await expect(page.getByText("Backend service is not connected")).toBeVisible();
  await expect(page.getByTestId("combined-download-speed")).toHaveText("—");

  // Connections view renders real Windows adapters instead of hiding them behind discovery-unavailable.
  await page.getByRole("button", { name: "Connections", exact: true }).click();
  await expect(page.getByText("Interface discovery unavailable")).toHaveCount(0);
  await expect(page.getByText("Read-only paths:")).toBeVisible();

  const invoke = (
    command: string,
    args: object,
  ): Promise<{ ok?: unknown; err?: unknown }> =>
    page.evaluate(
      ([cmd, payload]) =>
        (
          window as unknown as {
            __TAURI_INTERNALS__: { invoke: (cmd: string, args: object) => Promise<unknown> };
          }
        ).__TAURI_INTERNALS__
          .invoke(cmd, payload)
          .then(
            (ok) => ({ ok }),
            (err) => ({ err }),
          ),
      [command, args] as const,
    );

  // Read-only commands succeed with real Windows data; probes never auto-run on snapshot.
  const caps = await invoke("ml_get_capabilities", {});
  expect(caps.ok).toMatchObject({
    adapter_id: "multilink-core-readonly",
    evidence_source: "local",
    features: {
      discovery: true,
      doctor: true,
      probes: true,
      tunnel_control: false,
      live_analytics: false,
      diagnostic_export: true,
      local_preferences: true,
    },
  });

  const snapReq = requests.find((r) => r.command === "ml_get_snapshot")!;
  const snap = await invoke(snapReq.command, snapReq.args);
  expect(snap.ok).toMatchObject({
    evidence_source: "local",
    connection: { lifecycle: "unavailable" },
    probes: null,
  });
  expect((snap.ok as { discovery: { adapters: unknown[] } }).discovery.adapters.length).toBeGreaterThan(0);

  const discoverReq = requests.find((r) => r.command === "ml_discover_adapters")!;
  const discovered = await invoke(discoverReq.command, discoverReq.args);
  expect((discovered.ok as { adapters: unknown[] }).adapters.length).toBeGreaterThan(0);

  const doctorReq = requests.find((r) => r.command === "ml_run_doctor")!;
  const doc = await invoke(doctorReq.command, doctorReq.args);
  expect((doc.ok as { checks: unknown[] }).checks.length).toBeGreaterThan(0);

  const probeReq = requests.find((r) => r.command === "ml_run_probes")!;
  const probed = await invoke(probeReq.command, probeReq.args);
  if ("err" in probed) {
    expect(probed.err).toMatchObject({ code: "PROBE_FAILED" });
  } else {
    expect(probed.ok).toMatchObject({ timeout_ms: 1500 });
  }

  // Settings expose only local UI preferences and refuse backend/path changes with NOT_IMPLEMENTED.
  const loadedSettings = await invoke("ml_get_settings", {});
  expect(loadedSettings.ok).toMatchObject({
    local_preferences_only: true,
    configured_inner_mtu: null,
    policy: null,
    server: { host: null, port: null, server_public_key: null, psk_configured: null },
    preferences: { theme: "dark", refresh_interval_ms: 1000 },
  });

  const mixedSettingsReq = requests.find((r) => r.command === "ml_update_settings")!;
  expect((await invoke(mixedSettingsReq.command, mixedSettingsReq.args)).err).toMatchObject({
    code: "NOT_IMPLEMENTED",
  });
  const pathPrefReq = requests.find((r) => r.command === "ml_set_path_preference")!;
  expect((await invoke(pathPrefReq.command, pathPrefReq.args)).err).toMatchObject({
    code: "NOT_IMPLEMENTED",
  });

  // UI persists only desktop preferences to user app config directory.
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await expect(page.getByText("Service & tunnel settings unavailable:")).toBeVisible();
  await expect(page.getByLabel("Inner MTU (576–1400 B)")).toBeDisabled();
  await page.getByLabel("Status refresh interval ms").fill("2500");
  await page.getByRole("button", { name: "Save Changes" }).click();
  await expect(page.getByText("Saved", { exact: true })).toBeVisible();

  const prefsFile = path.join(profile, "preferences.json");
  await expect.poll(() => existsSync(prefsFile)).toBe(true);
  expect(JSON.parse(readFileSync(prefsFile, "utf8"))).toMatchObject({
    refresh_interval_ms: 2500,
  });

  // Redacted diagnostic bundle preview scrubs sensitive addresses/MACs/keys/user paths.
  await page.getByRole("button", { name: "Diagnostics", exact: true }).click();
  await page.getByRole("button", { name: "Export Redacted Bundle" }).click();
  const exportDialog = page.getByRole("dialog");
  await expect(exportDialog).toBeVisible();
  await expect(exportDialog).toContainText("Redacted Diagnostic Bundle Preview");
  await page.keyboard.press("Escape");

  const previewRes = await invoke("ml_export_diagnostics_preview", {});
  const preview = previewRes.ok as { filename: string; redacted_fields: string[]; json_preview: string };
  expect(preview.filename).toMatch(/^multilink-diagnostics-/);
  expect(preview.redacted_fields.length).toBeGreaterThan(0);
  expect(preview.json_preview).not.toMatch(/\b([0-9a-f]{2}[:-]){5}[0-9a-f]{2}\b/i);

  // Service pipe commands return actionable SERVICE_UNAVAILABLE when service is stopped.
  for (const { command, args } of requests.filter((r) => SERVICE_COMMANDS.has(r.command))) {
    const res = await invoke(command, args);
    expect(res.err, command).toMatchObject({ code: "SERVICE_UNAVAILABLE" });
  }

  // UT-10: a wrong name is an error, not a silently ignored argument.
  expect((await invoke("ml_get_snapshot", { windowSeconds: 60 })).err).toContain("request");
  expect((await invoke("ml_get_snapshot", { request: { windowSeconds: 60 } })).err).toContain(
    "windowSeconds",
  );
  expect(
    (await invoke("ml_connect", { request: { plan_id: "plan-1", confirmed: false } })).err,
  ).toMatchObject({ code: "VALIDATION_ERROR" });

  // UT-12: the window may only listen for events and call the ml_* commands.
  const listenRes = await invoke("plugin:event|listen", {
    event: "multilink://log",
    target: { kind: "Any" },
    handler: 0,
  });
  expect(listenRes).toEqual({ ok: expect.anything() });
  for (const [command, args] of [
    ["plugin:event|emit", { event: "multilink://lifecycle", payload: {} }],
    ["plugin:app|version", {}],
    ["plugin:window|title", { label: "main" }],
    ["plugin:path|resolve_directory", { directory: 1 }],
  ] as const) {
    expect((await invoke(command, args)).err, command).toContain("not allowed");
  }

  // External URL navigation inside the desktop webview is cancelled by nav-guard.
  const originUrl = page.url();
  await page.evaluate(() => {
    window.location.href = "https://example.com/";
  });
  await page.waitForTimeout(400);
  expect(page.url()).toBe(originUrl);

  await browser.close();
});
