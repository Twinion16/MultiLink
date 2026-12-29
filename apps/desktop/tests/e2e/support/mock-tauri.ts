export interface MockTauriOptions {
  tunnelControl?: boolean;
  failSettings?: boolean;
  failSnapshot?: boolean;
}

export function buildMockTauriInitScript() {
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
        replay_window_bits: 4096,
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
          const request = args?.request as { window_seconds?: number } | undefined;
          if (typeof request?.window_seconds === "number") {
            currentWindowSeconds = request.window_seconds;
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
