import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { chromium, expect, test } from "@playwright/test";
import requests from "../contract/ipc-requests.json" with { type: "json" };

// Drives the compiled Tauri executable through WebView2's DevTools port, so the
// real Rust commands, CSP and capability file are exercised instead of a mock.
// The port comes from tauri.smoke.conf.json; run "npm run build:host" first.
const exe = path.resolve("src-tauri/target/debug/multilink-desktop.exe");
const port = 9333;

let app: ChildProcess;
let profile: string;
let output = "";

test.beforeAll(() => {
  profile = mkdtempSync(path.join(tmpdir(), "multilink-smoke-"));
  app = spawn(exe, [], {
    env: {
      ...process.env,
      WEBVIEW2_USER_DATA_FOLDER: profile,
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

test("built Tauri app reaches the Rust stubs and reports them as not connected", async () => {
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
  await expect(banner).toContainText("BACKEND UNAVAILABLE", { timeout: 30000 });
  // This text exists only in the Rust stub, so it proves a real IPC round trip.
  await expect(banner.getByTitle(/Tauri IPC host shell is ready/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();

  const send = (command: string, args: object) =>
    page.evaluate(
      ([cmd, payload]) =>
        (
          window as unknown as {
            __TAURI_INTERNALS__: { invoke: (cmd: string, args: object) => Promise<unknown> };
          }
        ).__TAURI_INTERNALS__
          .invoke(cmd, payload)
          .then(
            () => null,
            (err: unknown) => err,
          ),
      [command, args] as const,
    );

  // UT-10: every argument the frontend sends is accepted by the real command.
  for (const { command, args } of requests.filter((r) => r.command !== "ml_get_capabilities")) {
    expect(await send(command, args), command).toMatchObject({ code: "BACKEND_NOT_CONNECTED" });
  }
  // UT-10: a wrong name is an error, not a silently ignored argument.
  expect(await send("ml_get_snapshot", { windowSeconds: 60 })).toContain("request");
  expect(await send("ml_get_snapshot", { request: { windowSeconds: 60 } })).toContain(
    "windowSeconds",
  );
  expect(
    await send("ml_connect", { request: { plan_id: "plan-1", confirmed: false } }),
  ).toMatchObject({ code: "VALIDATION_ERROR" });
  // UT-12: the window may only listen for events and call the ml_* commands.
  expect(await send("plugin:event|listen", { event: "multilink://log", target: { kind: "Any" }, handler: 0 })).toBeNull();
  for (const [command, args] of [
    ["plugin:event|emit", { event: "multilink://lifecycle", payload: {} }],
    ["plugin:app|version", {}],
    ["plugin:window|title", { label: "main" }],
    ["plugin:path|resolve_directory", { directory: 1 }],
  ] as const) {
    expect(await send(command, args), command).toContain("not allowed");
  }
  await browser.close();
});
