import { expect, test } from "@playwright/test";

interface MockTauriOptions {
  tunnelControl?: boolean;
  failSettings?: boolean;
  failSnapshot?: boolean;
}

function buildMockTauriInitScript(options: MockTauriOptions = {}) {
  return (opts: MockTauriOptions) => {
    const {
      tunnelControl = true,
      failSettings = false,
      failSnapshot = false,
    } = opts;
    const listeners: Record<string, Array<{ id: number; callbackId: number }>> = {};
    const stats = {
      listenCalls: {} as Record<string, number>,
      unlistenCalls: {} as Record<string, number>,
      discoverAttempts: 0,
      activeCount: (ev: string) => (listeners[ev] ?? []).length,
    };
    const callbacks = new Map<number, (data: unknown) => void>();
    let nextId = 100;
    let currentWindowSeconds = 60;
    let failFirstDiscover = true;

    const baseSnapshot = (windowSeconds: number) => ({
      evidence_source: "local",
      freshness: {
        captured_at_utc: "2026-12-29T14:20:00.000Z",
        age_ms: 120,
        stale: false,
        note: "Local M3 loopback integration fixture via mocked Tauri IPC.",
      },
      connection: {
        lifecycle: tunnelControl ? "connected" : "disconnected",
        bonding_mode: "automatic",
        policy: "balanced",
        session_id: tunnelControl ? "fffffffffffffffe" : null,
        connected_since_utc: tunnelControl ? "2026-12-29T14:00:00.000Z" : null,
        uptime_seconds: tunnelControl ? 1200 : null,
        reconnect_attempts: 0,
        last_error: null,
      },
      server: {
        endpoint: "127.0.0.1:51820",
        label: "local-wsl2-kali",
        status: "online",
        rtt_ms: 11.4,
        handshake_protocol: "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s",
        server_key_fingerprint: "ab12:cd34:ef56:7890:1234",
        psk_configured: true,
        replay_window_bits: 1024,
        effective_inner_mtu: 1400,
        configured_inner_mtu: 1400,
      },
      aggregate: {
        download_bps: 72_000_000,
        upload_bps: 19_000_000,
        combined_bps: 91_000_000,
        sample_window_ms: 1000,
        active_paths: 2,
        standby_paths: 0,
        total_adapters: 2,
        total_rx_bytes: 54_200_000,
        total_tx_bytes: 18_400_000,
        protocol_overhead_ppm: 34482,
        wire_overhead_ppm: 52774,
        overhead_note: "50 B protocol overhead vs 78 B wire overhead (ADR-0042).",
        reorder: {
          data_received: 9200,
          data_delivered: 9195,
          bytes_delivered: 12_400_000,
          duplicate_packets: 1,
          late_packets: 0,
          oversized_dropped: 0,
          gaps_skipped: 0,
          sequences_skipped: 0,
          timeout_skips: 0,
          overflow_skips: 0,
          controls_recorded: 42,
          controls_advanced: 42,
          controls_evicted: 0,
          peak_buffered_packets: 6,
          peak_buffered_bytes: 8400,
          final_buffered_packets: 0,
          final_buffered_bytes: 0,
        },
        transport: {
          sent: 9400,
          received: 9237,
          codec_errors: 0,
          wrong_session: 0,
          wrong_outer_type: 0,
          replay_duplicates: 1,
          replay_too_old: 0,
          sequence_out_of_range: 0,
          aead_failures: 0,
          type_mismatches: 0,
          send_exhausted: 0,
        },
      },
      paths: [
        {
          path_id: 0,
          adapter_if_index: 10,
          adapter_luid: "0x0047008000000000",
          name: "WiFi Local",
          description: "Intel(R) Wireless Local Path",
          adapter_class: "wifi",
          network_identity: "192.168.1.50/24",
          interface_status: "up",
          bonding_state: "ready",
          enabled: true,
          backup: false,
          priority: 1,
          weight_share_pct: 55,
          download_bps: 40_000_000,
          upload_bps: 11_000_000,
          link_speed_bps: 300_000_000,
          srtt_ms: 14.2,
          min_rtt_ms: 11.1,
          queue_delay_ms: 3.1,
          loss_pct: 0.05,
          rx_bytes: 32_000_000,
          tx_bytes: 10_000_000,
          inflight_bytes: 14_000,
          inflight_cap_bytes: 64_000,
          data_limit_bytes: null,
          observed_endpoint: "127.0.0.1:50001",
          warnings: [],
          evidence: [{ kind: "pnp_bus", detail: "PCI" }],
        },
        {
          path_id: 1,
          adapter_if_index: 22,
          adapter_luid: "0x0006008001000000",
          name: "USB Local",
          description: "Android RNDIS Local Path",
          adapter_class: "usb_tether",
          network_identity: "192.168.42.10/24",
          interface_status: "up",
          bonding_state: "ready",
          enabled: true,
          backup: false,
          priority: 2,
          weight_share_pct: 45,
          download_bps: 32_000_000,
          upload_bps: 8_000_000,
          link_speed_bps: 425_000_000,
          srtt_ms: 18.4,
          min_rtt_ms: 14.0,
          queue_delay_ms: 4.4,
          loss_pct: 0.1,
          rx_bytes: 22_200_000,
          tx_bytes: 8_400_000,
          inflight_bytes: 11_200,
          inflight_cap_bytes: 64_000,
          data_limit_bytes: null,
          observed_endpoint: "127.0.0.1:50002",
          warnings: [],
          evidence: [{ kind: "pnp_bus", detail: "USB" }],
        },
      ],
      discovery: {
        timestamp_utc: "2026-12-29T14:20:00.000Z",
        hostname: "WIN11-LOCAL",
        os: "windows",
        adapters: [],
        routes: [],
        default_routes: [],
        warnings: [],
      },
      doctor: {
        timestamp_utc: "2026-12-29T14:20:00.000Z",
        ok: true,
        checks: [
          {
            id: "adapters",
            status: "ok",
            summary: "2 local adapters active",
            detail: null,
            recommendation: null,
          },
        ],
      },
      probes: {
        timestamp_utc: "2026-12-29T14:20:00.000Z",
        timeout_ms: 3000,
        targets: [],
        results: [],
        summary: { total: 0, succeeded: 0, failed: 0 },
      },
      analytics: {
        window_seconds: windowSeconds,
        path_labels: {
          "0x0047008000000000": { name: "WiFi Local", adapter_class: "wifi" },
          "0x0006008001000000": { name: "USB Local", adapter_class: "usb_tether" },
        },
        samples: [
          {
            timestamp_utc: "2026-12-29T14:19:00.000Z",
            offset_s: -60,
            aggregate_download_bps: 64_000_000,
            aggregate_upload_bps: 15_000_000,
            per_path: {
              "0x0047008000000000": { throughput_bps: 42_000_000, latency_ms: 14.0, loss_pct: 0.05, state: "ready" },
              "0x0006008001000000": { throughput_bps: 37_000_000, latency_ms: 19.0, loss_pct: 0.1, state: "ready" },
            },
          },
          {
            timestamp_utc: "2026-12-29T14:19:15.000Z",
            offset_s: -45,
            aggregate_download_bps: 68_000_000,
            aggregate_upload_bps: 17_000_000,
            per_path: {
              "0x0047008000000000": { throughput_bps: 45_000_000, latency_ms: 14.4, loss_pct: 0.05, state: "ready" },
              "0x0006008001000000": { throughput_bps: 40_000_000, latency_ms: 18.2, loss_pct: 0.1, state: "ready" },
            },
          },
          {
            timestamp_utc: "2026-12-29T14:19:30.000Z",
            offset_s: -30,
            aggregate_download_bps: null,
            aggregate_upload_bps: null,
            per_path: {
              "0x0047008000000000": { throughput_bps: null, latency_ms: null, loss_pct: null, state: "suspect" },
              "0x0006008001000000": { throughput_bps: null, latency_ms: null, loss_pct: null, state: "suspect" },
            },
          },
          {
            timestamp_utc: "2026-12-29T14:19:45.000Z",
            offset_s: -15,
            aggregate_download_bps: 70_000_000,
            aggregate_upload_bps: 18_000_000,
            per_path: {
              "0x0047008000000000": { throughput_bps: 49_000_000, latency_ms: 14.1, loss_pct: 0.05, state: "ready" },
              "0x0006008001000000": { throughput_bps: 39_000_000, latency_ms: 18.0, loss_pct: 0.09, state: "ready" },
            },
          },
          {
            timestamp_utc: "2026-12-29T14:20:00.000Z",
            offset_s: 0,
            aggregate_download_bps: 72_000_000,
            aggregate_upload_bps: 19_000_000,
            per_path: {
              "0x0047008000000000": { throughput_bps: 51_000_000, latency_ms: 14.2, loss_pct: 0.05, state: "ready" },
              "0x0006008001000000": { throughput_bps: 40_000_000, latency_ms: 18.4, loss_pct: 0.1, state: "ready" },
            },
          },
        ],
      },
      events: [
        {
          id: "evt-local-initial",
          timestamp_utc: "2026-12-29T14:19:50.000Z",
          severity: "info",
          component: "handshake",
          message: "Local session fffffffffffffffe active.",
          redacted: true,
        },
      ],
    });

    const mockWin = window as unknown as {
      __TAURI_INTERNALS__: Record<string, unknown>;
      __TAURI_EVENT_PLUGIN_INTERNALS__: Record<string, unknown>;
      __emitTauriEvent: (event: string, payload: unknown) => void;
      __mockTauriStats: typeof stats;
      __getTauriCleanupBalance: () => {
        balanced: boolean;
        counts: Record<string, { listen: number; unlisten: number; active: number }>;
      };
    };

    mockWin.__getTauriCleanupBalance = () => {
      const channels = ["multilink://snapshot", "multilink://lifecycle", "multilink://log"];
      const counts: Record<string, { listen: number; unlisten: number; active: number }> = {};
      let balanced = true;
      for (const ch of channels) {
        const listen = stats.listenCalls[ch] ?? 0;
        const unlisten = stats.unlistenCalls[ch] ?? 0;
        const active = (listeners[ch] ?? []).length;
        counts[ch] = { listen, unlisten, active };
        if (listen < 1 || listen !== unlisten || active !== 0) {
          balanced = false;
        }
      }
      return { balanced, counts };
    };

    mockWin.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: (_event: string, id: number) => {
        callbacks.delete(id);
      },
    };
    mockWin.__mockTauriStats = stats;
    mockWin.__emitTauriEvent = (event: string, payload: unknown) => {
      for (const h of [...(listeners[event] ?? [])]) {
        callbacks.get(h.callbackId)?.({ event, id: h.id, payload });
      }
    };
    mockWin.__TAURI_INTERNALS__ = {
      metadata: {
        currentWindow: { label: "main" },
        currentWebview: { windowLabel: "main", label: "main" },
      },
      transformCallback: (cb: (data: unknown) => void, once = false) => {
        const id = ++nextId;
        callbacks.set(id, (data: unknown) => {
          if (once) callbacks.delete(id);
          cb(data);
        });
        return id;
      },
      unregisterCallback: (id: number) => {
        callbacks.delete(id);
      },
      invoke: async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "plugin:event|listen") {
          const ev = String(args?.event);
          const handler = Number(args?.handler);
          stats.listenCalls[ev] = (stats.listenCalls[ev] ?? 0) + 1;
          listeners[ev] = listeners[ev] ?? [];
          listeners[ev].push({ id: handler, callbackId: handler });
          return handler;
        }
        if (cmd === "plugin:event|unlisten") {
          const ev = String(args?.event);
          const eventId = Number(args?.eventId);
          stats.unlistenCalls[ev] = (stats.unlistenCalls[ev] ?? 0) + 1;
          listeners[ev] = (listeners[ev] ?? []).filter((h) => h.id !== eventId);
          return null;
        }
        if (cmd === "ml_get_capabilities") {
          return {
            adapter_id: "tauri-mock-v1",
            backend_version: "0.3.0-local",
            protocol_version: 1,
            evidence_source: "local",
            max_paths_supported: 8,
            features: {
              discovery: true,
              doctor: true,
              probes: true,
              tunnel_control: tunnelControl,
              wintun_routing: false,
              secret_storage: false,
              live_analytics: true,
              diagnostic_export: false,
            },
            unavailable_reason: tunnelControl
              ? null
              : "Read-only M1/M3 observation mode without tunnel control.",
          };
        }
        if (cmd === "ml_get_snapshot") {
          if (failSnapshot) {
            throw {
              code: "SERVICE_UNAVAILABLE",
              message: "Simulated Rust service snapshot IPC timeout.",
              action_hint: "Ensure multilinkd is running.",
              retryable: true,
            };
          }
          if (typeof args?.windowSeconds === "number") {
            currentWindowSeconds = args.windowSeconds;
          }
          return baseSnapshot(currentWindowSeconds);
        }
        if (cmd === "ml_get_settings") {
          if (failSettings) {
            throw {
              code: "CONFIG_ERROR",
              message: "Real backend settings request failed over IPC.",
              action_hint: "Verify config permissions and recheck.",
              retryable: true,
            };
          }
          return {
            bonding_mode: "automatic",
            policy: "balanced",
            redundant_copies: 2,
            reorder_timeout_ms: 5,
            configured_inner_mtu: 1400,
            fallback_inner_mtu: 1280,
            ipv6_policy: "block_v1",
            server: {
              host: "127.0.0.1",
              port: 51820,
              server_public_key: "local_pubkey_fingerprint",
              psk_configured: true,
            },
            adapter_overrides: {},
            path_preferences: {},
            preferences: {
              theme: "dark",
              refresh_interval_ms: 1000,
              minimize_to_tray: false,
              auto_refresh_discovery: true,
            },
          };
        }
        if (cmd === "ml_discover_adapters") {
          stats.discoverAttempts += 1;
          if (failFirstDiscover) {
            failFirstDiscover = false;
            throw {
              code: "DISCOVERY_FAILED",
              message: "Simulated transient Win32 adapter enumeration timeout.",
              action_hint: "Click Retry to re-run adapter discovery.",
              retryable: true,
            };
          }
          return {
            timestamp_utc: "2026-12-29T14:20:05.000Z",
            hostname: "WIN11-LOCAL",
            os: "windows",
            adapters: [],
            routes: [],
            default_routes: [],
            warnings: [],
          };
        }
        throw {
          code: "NOT_IMPLEMENTED",
          message: `Unmocked command ${cmd}`,
          action_hint: null,
          retryable: false,
        };
      },
    };
  };
}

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
    await expect(page.getByRole("img", { name: /Aggregate download and upload/ })).toBeVisible();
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

    const aggSvg = page.getByRole("img", { name: "Aggregate download and upload bandwidth history" });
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
});
