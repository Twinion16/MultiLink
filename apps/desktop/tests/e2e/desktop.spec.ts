import { expect, test } from "@playwright/test";
import { buildMockTauriInitScript } from "./support/mock-tauri";

test.describe("MultiLink Desktop UI", () => {
  test("displays prominent DEMO DATA banner and overview metrics", async ({ page }) => {
    await page.goto("/");

    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("DEMO DATA");

    await expect(page.getByRole("heading", { level: 1, name: "Overview" })).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).not.toHaveText("—");
    await expect(page.getByTestId("combined-upload-speed")).not.toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("3");
  });

  test("enforces connect dry-run confirmation dialog and honest disconnect state", async ({
    page,
  }) => {
    await page.goto("/");

    await page.getByRole("button", { name: "Disconnect" }).click();
    await expect(page.getByText("Tunnel disconnected:")).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");
    await expect(page.getByTestId("combined-upload-speed")).toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("0");

    // Disconnected analytics never plot fabricated zero lines.
    await page.getByRole("button", { name: "Analytics" }).click();
    await expect(page.getByTestId("aggregate-chart-empty")).toBeVisible();
    await page.getByRole("button", { name: "Overview" }).click();

    await page.getByRole("button", { name: "Connect", exact: true }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText("Confirm Multi-WAN Tunnel Connection");
    await expect(dialog).toContainText("Planned Actions");

    await dialog.getByRole("button", { name: "Confirm & Start" }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole("button", { name: "Disconnect" })).toBeVisible();
    await expect(page.getByTestId("active-network-count")).toHaveText("3");
  });

  test("navigates across all 5 screens and verifies interactive controls", async ({ page }) => {
    await page.goto("/");

    // Connections screen
    await page.getByRole("button", { name: "Connections" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Connections" })).toBeVisible();
    await expect(page.getByTestId("connection-card-10")).toContainText("WiFi");
    await expect(page.getByTestId("connection-card-22")).toContainText("USB Tether A");
    await expect(page.getByTestId("connection-card-25")).toContainText("USB Tether B");
    await expect(page.getByTestId("connection-card-12")).toContainText("Ethernet");

    // Filter USB Tether
    await page.getByRole("button", { name: "USB Tether" }).click();
    await expect(page.getByTestId("connection-card-22")).toBeVisible();
    await expect(page.getByTestId("connection-card-10")).toBeHidden();

    // Switch scenario to duplicate subnet warning
    await page.getByLabel("Demo scenario").selectOption("duplicate-subnet");
    await expect(page.getByRole("alert")).toContainText("192.168.42.0/24");

    // Restore 4-path scenario and show all
    await page.getByLabel("Demo scenario").selectOption("multi-wan-4path");
    await page.getByRole("button", { name: "All" }).click();

    // Manual class override on WiFi card
    const wifiCard = page.getByTestId("connection-card-10");
    await wifiCard.getByRole("button", { name: "Class" }).click();
    await wifiCard.getByLabel("Override class for WiFi").selectOption("ethernet");
    await wifiCard.getByRole("button", { name: "Apply" }).click();
    await expect(wifiCard).toContainText("Ethernet");

    // Analytics screen
    await page.getByRole("button", { name: "Analytics" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Analytics" })).toBeVisible();
    await expect(page.getByRole("slider", { name: /Aggregate download and upload/ })).toBeVisible();
    await page.getByRole("tab", { name: "5m", exact: true }).click();
    await expect(page.getByText("Window: 5m")).toBeVisible();

    // Settings screen
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
    await expect(page.getByRole("button", { name: /Provision PSK via Service/ })).toBeDisabled();

    const mtuInput = page.getByLabel("Inner MTU (576–1400 B)");
    await mtuInput.fill("400");
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByRole("alert")).toContainText("576 and 1400");

    await mtuInput.fill("1360");
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();

    // Diagnostics screen
    await page.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Diagnostics" })).toBeVisible();
    await expect(page.getByText("Backend Health & Doctor Checks")).toBeVisible();
    await expect(page.getByText("Backend Capability & Security Posture")).toBeVisible();
    await expect(page.getByText("Partial (ADR-0040)")).toBeVisible();

    await page.getByRole("button", { name: "Export Redacted Bundle" }).click();
    const diagDialog = page.getByRole("dialog");
    await expect(diagDialog).toContainText("Redacted Diagnostic Bundle Preview");
    await expect(diagDialog).toContainText("psk_material");
    await diagDialog.getByRole("button", { name: "Close dialog" }).click();
  });

  test("honestly disables live controls across Overview, Connections, and Settings when Tauri IPC backend is unavailable", async ({ page }) => {
    await page.goto("/");

    await page.getByLabel("Backend data adapter").selectOption("tauri-ipc");
    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("BACKEND UNAVAILABLE");

    await expect(page.getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("0");
    await expect(page.getByRole("button", { name: "Recheck Backend" })).toBeVisible();

    // Connections renders unavailable panel with discovery disabled.
    await page.getByRole("button", { name: "Connections" }).click();
    await expect(page.getByText("Interface discovery unavailable")).toBeVisible();
    await expect(page.getByRole("button", { name: "Refresh Discovery" })).toBeDisabled();

    // Settings refuses to synthesize demo defaults when ml_get_settings fails.
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByText("Backend settings unavailable")).toBeVisible();
    await expect(page.getByText(/BACKEND_NOT_CONNECTED/)).toBeVisible();
    await expect(page.getByLabel("Inner MTU (576–1400 B)")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Recheck Backend" })).toBeVisible();
  });

  test("drives evidence_source banner, Tauri event streams, null chart gaps, retry, and cleanup under mocked Tauri runtime", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {});
    await page.goto("/");

    // CM-004: Tauri IPC mode with evidence_source="local" never displays BACKEND UNAVAILABLE or DEMO DATA.
    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("LOCAL (SHARED UPLINK)");
    await expect(banner).not.toContainText("DEMO DATA");
    await expect(banner).not.toContainText("BACKEND UNAVAILABLE");

    // Verify safe u64 hex session_id preserved intact (> Number.MAX_SAFE_INTEGER).
    await expect(page.getByText("fffffffffffffffe", { exact: true })).toBeVisible();

    // CM-002: Emit live lifecycle transition & redacted log over Tauri IPC.
    await page.evaluate(() => {
      const w = window as unknown as {
        __emitTauriEvent: (event: string, payload: unknown) => void;
      };
      w.__emitTauriEvent("multilink://lifecycle", {
        lifecycle: "degraded",
        reason: "Simulated high jitter on USB Local",
        timestamp_utc: "2026-12-29T14:21:00.000Z",
      });
      w.__emitTauriEvent("multilink://log", {
        id: "evt-pushed-error-1",
        timestamp_utc: "2026-12-29T14:21:02.000Z",
        severity: "error",
        component: "handshake",
        message: "Live pushed error event for Diagnostics verification",
        redacted: true,
      });
    });

    await expect(page.locator("header")).toContainText("Degraded");
    await expect(page.getByText("Live pushed error event for Diagnostics verification")).toBeVisible();

    // CM-007 & CM-012: Analytics splits polylines across null gaps and preserves 5m window across screen refresh.
    await page.getByRole("button", { name: "Analytics" }).click();
    await page.getByRole("tab", { name: "5m", exact: true }).click();
    await expect(page.getByText("Window: 5m")).toBeVisible();

    const aggSvg = page.getByRole("slider", { name: "Aggregate download and upload bandwidth history" });
    // Before and after the -30s null sample, download and upload split into multiple polylines.
    await expect(aggSvg.locator("polyline")).toHaveCount(4);

    // Retryable error flow on Connections Refresh Discovery + window state preserved.
    await page.getByRole("button", { name: "Connections" }).click();
    await page.getByRole("button", { name: "Refresh Discovery" }).click();
    const alertBanner = page.getByRole("alert");
    await expect(alertBanner).toContainText("[DISCOVERY_FAILED]");
    await alertBanner.getByRole("button", { name: "Retry" }).click();
    await expect(page.getByRole("alert")).toBeHidden();

    // Window preference should still be 5m after returning to Analytics.
    await page.getByRole("button", { name: "Analytics" }).click();
    await expect(page.getByText("Window: 5m")).toBeVisible();

    // Security posture reflects capabilities dynamically on Diagnostics.
    await page.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page.getByText("v0.3.0-local")).toBeVisible();
    await expect(page.getByText("Live pushed error event for Diagnostics verification")).toBeVisible();

    // Disconnecting via lifecycle event transitions Overview metrics cleanly to "—".
    await page.getByRole("button", { name: "Overview" }).click();
    await page.evaluate(() => {
      const w = window as unknown as {
        __emitTauriEvent: (event: string, payload: unknown) => void;
      };
      w.__emitTauriEvent("multilink://lifecycle", {
        lifecycle: "disconnected",
        reason: "Disconnected cleanly",
        timestamp_utc: "2026-12-29T14:22:00.000Z",
      });
    });
    await expect(page.getByText("Tunnel disconnected:")).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");
    await expect(page.getByTestId("combined-upload-speed")).toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("0");

    // Switching adapter unsubscribes all 3 Tauri event listeners cleanly with zero leaks.
    await page.getByLabel("Backend data adapter").selectOption("demo");
    await expect(banner).toContainText("DEMO DATA");
    await expect
      .poll(async () =>
        page.evaluate(
          () =>
            (
              window as unknown as {
                __getTauriCleanupBalance: () => { balanced: boolean };
              }
            ).__getTauriCleanupBalance().balanced,
        ),
      )
      .toBe(true);
  });

  test("locks mutating controls on Connections and Settings for read-only backend and shows failed settings honestly", async ({
    page,
  }) => {
    // 1) Read-only backend (tunnel_control=false, settings loaded)
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: false,
      failSettings: false,
    });
    await page.goto("/");

    // Packaged Tauri defaults directly to Tauri IPC, never Demo.
    await expect(page.getByLabel("Backend data adapter")).toHaveValue("tauri-ipc");
    await expect(page.getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();

    // Connections disables path bonding switches/priorities under read-only capabilities.
    await page.getByRole("button", { name: "Connections" }).click();
    await expect(page.getByText("Read-only paths:")).toBeVisible();
    await expect(page.getByRole("switch", { name: "Include WiFi Local in bonding" })).toBeDisabled();
    await expect(page.getByLabel("Priority for WiFi Local")).toBeDisabled();

    // Settings disables form fields & Save Changes when backend cannot write.
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByText("Read-only configuration:")).toBeVisible();
    await expect(page.getByLabel("Inner MTU (576–1400 B)")).toBeDisabled();
    await expect(page.getByLabel("Scheduling Policy")).toBeDisabled();
    await expect(page.getByLabel("Priority rank for WiFi Local")).toBeDisabled();
    await expect(page.getByLabel("Data cap GB for WiFi Local")).toBeDisabled();
    await expect(page.getByRole("button", { name: "Save Changes" })).toBeDisabled();
    await expect(page.getByText("Saved", { exact: true })).toHaveCount(0);
  });

  test("shows failed ml_get_settings error and failed snapshot as unavailable inside mocked Tauri runtime", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: false,
      failSettings: true,
      failSnapshot: true,
    });
    await page.goto("/");

    await expect(page.getByLabel("Backend data adapter")).toHaveValue("tauri-ipc");
    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("BACKEND UNAVAILABLE");
    await expect(banner).not.toContainText("DEMO DATA");

    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByText("Backend settings unavailable")).toBeVisible();
    await expect(page.getByText(/CONFIG_ERROR/)).toBeVisible();
    await expect(page.getByLabel("Inner MTU (576–1400 B)")).toHaveCount(0);
  });

  test("supports dark/light theme switching, visible keyboard focus rings, and accessible narrow sidebar tooltips", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 720, height: 660 });
    await page.goto("/");

    await expect(page.locator("html")).toHaveClass(/dark/);
    await page.getByRole("button", { name: /Switch to light theme/ }).click();
    await expect(page.locator("html")).not.toHaveClass(/dark/);

    // Icon-only sidebar buttons (< 768px) retain explicit accessible names, omit native title fallback, and render Radix tooltips on keyboard Tab focus.
    const overviewBtn = page.getByRole("button", { name: "Overview" });
    const connectionsBtn = page.getByRole("button", { name: "Connections" });
    await expect(connectionsBtn).not.toHaveAttribute("title", /.+/);
    await overviewBtn.focus();
    await page.keyboard.press("Tab");
    await expect(connectionsBtn).toBeFocused();
    await expect(page.getByRole("tooltip")).toContainText("Connections");

    await page.keyboard.press("Enter");
    await expect(connectionsBtn).toHaveAttribute("aria-current", "page");

    // Tabbing into search Input must produce a visible non-none focus-visible outline.
    const searchInput = page.getByPlaceholder("Search interface or IP...");
    await searchInput.focus();
    // Simulate real keyboard Tab progression to activate browser :focus-visible matching.
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
    await expect(searchInput).toBeFocused();
    const focusStyles = await searchInput.evaluate((el) => {
      const cs = window.getComputedStyle(el);
      return {
        outlineStyle: cs.outlineStyle,
        outlineWidth: cs.outlineWidth,
      };
    });
    expect(focusStyles.outlineStyle).not.toBe("none");
    expect(parseFloat(focusStyles.outlineWidth)).toBeGreaterThanOrEqual(2);
  });

  test("renders single-path, handshaking/connecting, and empty-adapter states cleanly across screens", async ({
    page,
  }) => {
    await page.goto("/");

    // 1) Single-path scenario highlights zero bonding gain and navigates cleanly.
    await page.getByLabel("Demo scenario").selectOption("single-wan");
    await expect(page.getByText("Single active network path (no multi-WAN bonding gain)")).toBeVisible();
    await expect(page.getByTestId("active-network-count")).toHaveText("1");
    await page.getByRole("button", { name: "Manage Paths" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Connections" })).toBeVisible();
    await expect(page.getByText("Single WAN path active — add another uplink to bond bandwidth")).toBeVisible();

    // 2) Connecting / handshaking scenario shows transitioning feedback & null speeds without fake Mbps.
    await page.getByRole("button", { name: "Overview" }).click();
    await page.getByLabel("Demo scenario").selectOption("connecting-handshake");
    await expect(page.getByText("Establishing Noise IKpsk2 session...")).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");
    await expect(page.getByRole("button", { name: "Cancel Connect" })).toBeVisible();
    await page.getByRole("button", { name: "Cancel Connect" }).click();
    await expect(page.getByRole("button", { name: "Connect", exact: true })).toBeVisible();

    // 3) Empty-adapters scenario renders clean empty guidance across Overview, Analytics, and Settings.
    await page.getByLabel("Demo scenario").selectOption("empty-adapters");
    await expect(page.getByText("No eligible WAN interfaces available")).toBeVisible();

    await page.getByRole("button", { name: "Analytics" }).click();
    await expect(page.getByText(/No eligible WAN adapters discovered in this snapshot/)).toBeVisible();
    await expect(page.getByText(/Reorder buffer counters remain unmeasured/)).toBeVisible();

    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByText("No configurable WAN interfaces discovered in current snapshot.")).toBeVisible();
    await page.getByRole("button", { name: "Inspect Interfaces" }).click();
    await expect(page.getByText("No eligible WAN adapters discovered")).toBeVisible();
  });

  test("shows real adapter cards while tunnel service is unavailable in read-only local mode", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: false,
      failSettings: false,
    });
    await page.addInitScript(() => {
      const w = window as unknown as {
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
        };
      };
      const orig = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        const res = (await orig(cmd, args)) as Record<string, unknown>;
        if (cmd === "ml_get_snapshot" && res && typeof res === "object") {
          const conn = res.connection as Record<string, unknown>;
          const agg = res.aggregate as Record<string, unknown>;
          conn.lifecycle = "unavailable";
          conn.session_id = null;
          agg.download_bps = null;
          agg.upload_bps = null;
          agg.combined_bps = null;
          agg.active_paths = 0;
          res.probes = null;
          res.doctor = null;
        }
        return res;
      };
    });

    await page.goto("/");
    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("LOCAL (READ-ONLY)");
    await expect(page.getByText("Backend service is not connected")).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");

    await page.getByRole("button", { name: "Connections" }).click();
    await expect(page.getByText("Interface discovery unavailable")).toHaveCount(0);
    await expect(page.getByText("WiFi Local")).toBeVisible();
    await expect(page.getByText("Read-only paths:")).toBeVisible();
    await expect(page.getByRole("switch", { name: "Include WiFi Local in bonding" })).toBeDisabled();

    await page.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page.getByText(/click Run Doctor/i)).toBeVisible();
    await expect(page.getByText(/run interface probes to verify/i)).toBeVisible();
  });

  test("saves local preferences when pipe omits daemon settings and opens redacted diagnostics preview", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: false,
      failSettings: false,
    });
    await page.addInitScript(() => {
      const w = window as unknown as {
        __savedPatches: unknown[];
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
        };
      };
      w.__savedPatches = [];
      let prefs = {
        theme: "dark",
        refresh_interval_ms: 1000,
        minimize_to_tray: false,
        auto_refresh_discovery: true,
      };
      const localOnlyView = () => ({
        local_preferences_only: true,
        backend_config_reason:
          "The MultiLink service pipe exposes only Status, Plan, Connect, and Disconnect.",
        bonding_mode: null,
        policy: null,
        redundant_copies: null,
        reorder_timeout_ms: null,
        configured_inner_mtu: null,
        fallback_inner_mtu: null,
        ipv6_policy: null,
        server: {
          host: null,
          port: null,
          server_public_key: null,
          psk_configured: null,
        },
        adapter_overrides: {},
        path_preferences: {},
        preferences: prefs,
      });
      const orig = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (cmd === "ml_get_capabilities") {
          const base = (await orig(cmd, args)) as { features: Record<string, boolean> };
          return {
            ...base,
            features: {
              ...base.features,
              local_preferences: true,
              diagnostic_export: true,
            },
          };
        }
        if (cmd === "ml_get_settings") {
          return localOnlyView();
        }
        if (cmd === "ml_update_settings") {
          const patch = (args as { patch?: { preferences?: typeof prefs } })?.patch ?? {};
          w.__savedPatches.push(patch);
          if (patch.preferences) {
            prefs = { ...prefs, ...patch.preferences };
          }
          return localOnlyView();
        }
        if (cmd === "ml_export_diagnostics_preview") {
          return {
            filename: "multilink-diagnostics-test.json",
            redacted_fields: ["mac_addresses", "ip_addresses", "secrets_and_keys"],
            json_preview: JSON.stringify(
              { redacted: true, ip: "[REDACTED_IP]", mac: "[REDACTED_MAC]" },
              null,
              2,
            ),
          };
        }
        return orig(cmd, args);
      };
    });

    await page.goto("/");
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByText("Service & tunnel settings unavailable:")).toBeVisible();
    await expect(page.getByLabel("Inner MTU (576–1400 B)")).toBeDisabled();
    await expect(page.getByLabel("Inner MTU (576–1400 B)")).toHaveValue("");
    await expect(page.getByLabel("Server Host / IP")).toBeDisabled();
    await expect(page.getByLabel("Scheduling Policy")).toBeDisabled();

    // Local preferences remain editable and persist cleanly without touching daemon config.
    await page.getByLabel("Theme preference").selectOption("light");
    await page.getByLabel("Status refresh interval ms").fill("2500");
    await expect(page.getByText("Unsaved changes", { exact: true })).toBeVisible();
    await expect(page.getByText("Saved locally", { exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();
    await expect(page.getByText("Unsaved changes", { exact: true })).toHaveCount(0);
    await expect(page.locator("html")).not.toHaveClass(/dark/);

    const patches = await page.evaluate(
      () => (window as unknown as { __savedPatches: unknown[] }).__savedPatches,
    );
    expect(patches).toEqual([
      { preferences: { theme: "light", refresh_interval_ms: 2500 } },
    ]);

    // Diagnostics screen exports the redacted bundle preview modal.
    await page.getByRole("button", { name: "Diagnostics" }).click();
    await page.getByRole("button", { name: "Export Redacted Bundle" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText("Redacted Diagnostic Bundle Preview");
    await expect(dialog).toContainText("redacted: mac_addresses");
    await expect(dialog).toContainText("[REDACTED_IP]");
  });

  test("locks per-path controls on Connections when live service uses local_preferences_only, supports system theme, and handles copy feedback", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: true,
      failSettings: false,
    });
    await page.addInitScript(() => {
      const w = window as unknown as {
        __pathPrefCalls: number;
        __copied: string | null;
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
        };
      };
      w.__pathPrefCalls = 0;
      w.__copied = null;
      let prefs = {
        theme: "dark",
        refresh_interval_ms: 1000,
        minimize_to_tray: false,
        auto_refresh_discovery: true,
      };
      const localOnly = () => ({
        local_preferences_only: true,
        backend_config_reason:
          "The MultiLink service pipe exposes only Status, Plan, Connect, and Disconnect.",
        bonding_mode: null,
        policy: null,
        redundant_copies: null,
        reorder_timeout_ms: null,
        configured_inner_mtu: null,
        fallback_inner_mtu: null,
        ipv6_policy: null,
        server: {
          host: null,
          port: null,
          server_public_key: null,
          psk_configured: null,
        },
        adapter_overrides: {},
        path_preferences: {},
        preferences: prefs,
      });

      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: {
          writeText: async (text: string) => {
            w.__copied = text;
          },
        },
      });

      const orig = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        if (cmd === "ml_get_capabilities") {
          const base = (await orig(cmd, args)) as { features: Record<string, boolean> };
          return {
            ...base,
            features: {
              ...base.features,
              tunnel_control: true,
              local_preferences: true,
              diagnostic_export: true,
            },
          };
        }
        if (cmd === "ml_get_settings") {
          return localOnly();
        }
        if (cmd === "ml_update_settings") {
          const patch = (args as { patch?: { preferences?: typeof prefs } })?.patch ?? {};
          if (patch.preferences) prefs = { ...prefs, ...patch.preferences };
          return localOnly();
        }
        if (cmd === "ml_set_path_preference") {
          w.__pathPrefCalls += 1;
          throw { code: "NOT_IMPLEMENTED", message: "Unsupported over pipe", action_hint: null, retryable: false };
        }
        if (cmd === "ml_export_diagnostics_preview") {
          return {
            filename: "multilink-diagnostics-sim.json",
            redacted_fields: ["mac_addresses", "ip_addresses", "secrets_and_keys"],
            json_preview: "{\"redacted\":true}",
          };
        }
        return orig(cmd, args);
      };
    });

    await page.goto("/");

    // Even when tunnel_control is true, Connections keeps path controls disabled under local_preferences_only.
    await page.getByRole("button", { name: "Connections" }).click();
    await expect(page.getByText("Path edits unavailable via service pipe:")).toBeVisible();
    await expect(page.getByRole("switch", { name: "Include WiFi Local in bonding" })).toBeDisabled();
    await expect(page.getByLabel("Priority for WiFi Local")).toBeDisabled();
    expect(await page.evaluate(() => (window as unknown as { __pathPrefCalls: number }).__pathPrefCalls)).toBe(0);

    // Settings allows selecting and saving "system" theme preference cleanly.
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByText("Unavailable via pipe (client.toml)")).toBeVisible();
    await page.getByLabel("Theme preference").selectOption("system");
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();

    // Diagnostics Copy JSON surfaces explicit confirmation feedback.
    await page.getByRole("button", { name: "Diagnostics" }).click();
    await page.getByRole("button", { name: "Export Redacted Bundle" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "Copy JSON" }).click();
    await expect(dialog.getByText("Copied redacted JSON to clipboard.")).toBeVisible();
    expect(await page.evaluate(() => (window as unknown as { __copied: string | null }).__copied)).toBe(
      "{\"redacted\":true}",
    );
  });

  test("labels upload-only service telemetry honestly (CM-014) and exposes Local Preferences capability", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: true,
      failSettings: false,
    });
    await page.addInitScript(() => {
      const w = window as unknown as {
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: unknown) => Promise<unknown>;
        };
      };
      const orig = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        const res = await orig(cmd, args);
        if (cmd === "ml_get_capabilities") {
          const caps = res as { features: Record<string, boolean> };
          return {
            ...caps,
            features: {
              ...caps.features,
              local_preferences: true,
            },
          };
        }
        if (cmd === "ml_get_snapshot") {
          const snap = res as {
            paths: Array<Record<string, unknown>>;
          };
          return {
            ...snap,
            paths: snap.paths.map((p) => ({
              ...p,
              weight_share_pct: null,
              download_bps: null,
              rx_bytes: null,
            })),
          };
        }
        return res;
      };
    });

    await page.goto("/");

    // Overview contribution bar explicitly indicates upload-only share instead of dividing UL by aggregate DL+UL.
    await expect(page.getByText("11.0 Mbps UL (58%)")).toBeVisible();
    await expect(page.getByText("8.0 Mbps UL (42%)")).toBeVisible();

    // Analytics labels Per-Network Throughput accurately as upload-only and preserves measured UL rate in Usage table.
    await page.getByRole("button", { name: "Analytics" }).click();
    await expect(page.getByText("Upload (egress) only — per-path RX unavailable")).toBeVisible();
    const table = page.getByRole("table");
    await expect(table).toContainText("11.0 Mbps (UL)");
    await expect(table).toContainText("8.0 Mbps (UL)");

    // Diagnostics exposes Local Preferences capability status.
    await page.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page.getByText("Local Preferences: On")).toBeVisible();
  });

  test("refreshes capabilities automatically when background service starts, stops, and restarts", async ({
    page,
  }) => {
    await page.addInitScript(buildMockTauriInitScript(), {
      tunnelControl: true,
      failSettings: false,
    });
    await page.addInitScript(() => {
      const w = window as unknown as {
        __daemonRunning: boolean;
        __emitTauriEvent: (event: string, payload: unknown) => void;
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: unknown) => Promise<unknown>;
        };
      };
      w.__daemonRunning = false;
      const orig = w.__TAURI_INTERNALS__.invoke;
      w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
        const res = await orig(cmd, args);
        if (cmd === "ml_get_capabilities") {
          const caps = res as {
            features: Record<string, boolean>;
            unavailable_reason: string | null;
          };
          return {
            ...caps,
            evidence_source: "simulated",
            features: {
              ...caps.features,
              tunnel_control: w.__daemonRunning,
              live_analytics: w.__daemonRunning,
            },
            unavailable_reason: w.__daemonRunning
              ? null
              : "The MultiLink simulation service is not running.",
          };
        }
        if (cmd === "ml_get_snapshot") {
          const snap = res as {
            freshness: Record<string, unknown>;
            connection: Record<string, unknown>;
          };
          return {
            ...snap,
            evidence_source: "simulated",
            freshness: {
              ...snap.freshness,
              stale: !w.__daemonRunning,
            },
            connection: {
              ...snap.connection,
              lifecycle: w.__daemonRunning ? "disconnected" : "unavailable",
              session_id: null,
            },
          };
        }
        return res;
      };
    });

    await page.goto("/");

    // App starts before daemon: Connect is unavailable.
    await expect(page.locator("header").getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();

    // Daemon starts while app stays open and emits a live snapshot -> Connect unlocks automatically.
    await page.evaluate(async () => {
      const w = window as unknown as {
        __daemonRunning: boolean;
        __emitTauriEvent: (event: string, payload: unknown) => void;
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: unknown) => Promise<unknown>;
        };
      };
      w.__daemonRunning = true;
      const snap = await w.__TAURI_INTERNALS__.invoke("ml_get_snapshot", { request: { window_seconds: 60 } });
      w.__emitTauriEvent("multilink://snapshot", snap);
    });
    const connectBtn = page.locator("header").getByRole("button", { name: "Connect", exact: true });
    await expect(connectBtn).toBeEnabled();

    // Daemon stops -> snapshot becomes unavailable -> Connect locks cleanly again.
    await page.evaluate(async () => {
      const w = window as unknown as {
        __daemonRunning: boolean;
        __emitTauriEvent: (event: string, payload: unknown) => void;
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: unknown) => Promise<unknown>;
        };
      };
      w.__daemonRunning = false;
      const snap = await w.__TAURI_INTERNALS__.invoke("ml_get_snapshot", { request: { window_seconds: 60 } });
      w.__emitTauriEvent("multilink://snapshot", snap);
    });
    await expect(page.locator("header").getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();

    // Daemon restarts -> Connect unlocks automatically again.
    await page.evaluate(async () => {
      const w = window as unknown as {
        __daemonRunning: boolean;
        __emitTauriEvent: (event: string, payload: unknown) => void;
        __TAURI_INTERNALS__: {
          invoke: (cmd: string, args?: unknown) => Promise<unknown>;
        };
      };
      w.__daemonRunning = true;
      const snap = await w.__TAURI_INTERNALS__.invoke("ml_get_snapshot", { request: { window_seconds: 60 } });
      w.__emitTauriEvent("multilink://snapshot", snap);
    });
    await expect(connectBtn).toBeEnabled();
  });

  test("preserves full-height desktop navigation rail, legible packet-loss Y-scale, prominent local preferences, and non-wrapping probe table", async ({
    page,
  }) => {
    await page.goto("/");

    const sidebarBox = await page.getByLabel("Primary navigation").boundingBox();
    const viewport = page.viewportSize();
    expect(sidebarBox?.y).toBe(0);
    expect(sidebarBox?.height).toBe(viewport?.height);

    await page.getByRole("button", { name: "Analytics", exact: true }).click();
    const lossSlider = page.getByRole("slider", { name: "Per-path packet loss history" });
    await expect(lossSlider).not.toContainText("6.0%");

    await page.getByRole("button", { name: "Settings", exact: true }).click();
    const prefsHeading = page.getByRole("heading", { level: 2, name: "Desktop Preferences" });
    const schedulerHeading = page.getByRole("heading", { level: 2, name: "Bonding & Scheduler" });
    const prefsBox = await prefsHeading.boundingBox();
    const schedBox = await schedulerHeading.boundingBox();
    expect(prefsBox!.y).toBeLessThan(schedBox!.y);

    await page.getByRole("button", { name: "Diagnostics", exact: true }).click();
    const probeCell = page.locator("table").first().getByText("USB Tether A").first();
    const cellBox = await probeCell.boundingBox();
    expect(cellBox!.height).toBeLessThan(40);
  });
});
