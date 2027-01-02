import type {
  AdapterClass,
  AdapterInfo,
  AnalyticsSeries,
  AppSettings,
  BondedPathView,
  DashboardSnapshot,
  DiagnosticEvent,
  DiscoverySnapshot,
  DoctorReport,
  ProbeReport,
  TimeSeriesSample,
} from "@/contracts/backend";
import type { DemoScenarioId, DemoScenarioMeta } from "./types";

export const DEMO_SCENARIOS: DemoScenarioMeta[] = [
  {
    id: "multi-wan-4path",
    label: "4-Device Multi-WAN Bond (Demo)",
    summary: "Wi-Fi + 2 Android USB tethers + Gigabit Ethernet standby",
  },
  {
    id: "single-wan",
    label: "Single Active Path (Demo)",
    summary: "Single Wi-Fi link only; illustrates zero bonding gain without a 2nd WAN",
  },
  {
    id: "failover-outage",
    label: "Path Outage & Failover (Demo)",
    summary: "USB Tether A dead, Ethernet backup promoted automatically",
  },
  {
    id: "duplicate-subnet",
    label: "Duplicate USB Subnets Warning (Demo)",
    summary: "Two Android RNDIS devices sharing 192.168.42.0/24 & gateway",
  },
  {
    id: "connecting-handshake",
    label: "Handshaking / Connecting (Demo)",
    summary: "Active Noise IKpsk2 handshake before session telemetry begins",
  },
  {
    id: "empty-adapters",
    label: "No Eligible Adapters (Demo Empty State)",
    summary: "All physical interfaces disconnected; tests empty/guidance UI",
  },
];

export const DEFAULT_DEMO_SETTINGS: AppSettings = {
  bonding_mode: "automatic",
  policy: "balanced",
  redundant_copies: 2,
  reorder_timeout_ms: 5,
  configured_inner_mtu: 1400,
  fallback_inner_mtu: 1280,
  ipv6_policy: "block_v1",
  server: {
    host: "demo-vps.example.invalid",
    port: 51820,
    server_public_key: "demo_sha256:9f84b2c1a03e...e72a (DEMO)",
    psk_configured: true,
  },
  adapter_overrides: {},
  path_preferences: {},
  preferences: {
    theme: "dark",
    refresh_interval_ms: 1000,
    minimize_to_tray: true,
    auto_refresh_discovery: true,
  },
};

function makeAdapters(scenario: DemoScenarioId, overrides: Record<string, AdapterClass>): AdapterInfo[] {
  if (scenario === "empty-adapters") {
    return [
      {
        name: "Loopback Pseudo-Interface 1",
        description: "Software Loopback Interface 1",
        if_index: 1,
        ipv6_if_index: 1,
        luid: "0x0018000000000000",
        mac: null,
        status: "up",
        adapter_type: "SoftwareLoopback",
        classification: {
          class: overrides["Loopback Pseudo-Interface 1"] ?? overrides["1"] ?? "loopback",
          confidence: overrides["Loopback Pseudo-Interface 1"] ? "manual" : "high",
          evidence: [{ kind: "if_type", detail: "IF_TYPE_SOFTWARE_LOOPBACK (24)" }],
        },
        ipv4_addresses: [{ address: "127.0.0.1", prefix_length: 8 }],
        ipv6_addresses: [{ address: "::1", prefix_length: 128 }],
        gateways: [],
        dns_servers: [],
        ipv4_metric: 75,
        ipv6_metric: 75,
        mtu: 4294967295,
        link_speed_bps: 1_073_741_824,
        receive_link_speed_bps: 1_073_741_824,
        transmit_link_speed_bps: 1_073_741_824,
        counters: { rx_bytes: 0, tx_bytes: 0, rx_unicast_packets: 0, tx_unicast_packets: 0 },
        notes: [],
      },
    ];
  }

  if (scenario === "single-wan") {
    return [
      {
        name: "WiFi",
        description: "Intel(R) Dual Band Wireless-AC 8260",
        if_index: 10,
        ipv6_if_index: 10,
        luid: "0x0047008000000000",
        mac: null,
        status: "up",
        adapter_type: "Ieee80211",
        classification: {
          class: overrides["WiFi"] ?? overrides["10"] ?? "wifi",
          confidence: overrides["WiFi"] ? "manual" : "high",
          evidence: [
            { kind: "pnp_bus", detail: "PCI" },
            { kind: "pnp_service", detail: "Netwtw06" },
          ],
        },
        ipv4_addresses: [{ address: "192.168.29.x", prefix_length: 24 }],
        ipv6_addresses: [{ address: "fe80::10", prefix_length: 64 }],
        gateways: ["192.168.29.1"],
        dns_servers: ["1.1.1.1"],
        ipv4_metric: 35,
        ipv6_metric: 35,
        mtu: 1500,
        link_speed_bps: 780_000_000,
        receive_link_speed_bps: 780_000_000,
        transmit_link_speed_bps: 650_000_000,
        counters: { rx_bytes: 512_000_000, tx_bytes: 128_000_000, rx_unicast_packets: 390_000, tx_unicast_packets: 140_000 },
        notes: ["Single active WAN path — add another interface to enable bandwidth aggregation."],
      },
      {
        name: "Loopback Pseudo-Interface 1",
        description: "Software Loopback Interface 1",
        if_index: 1,
        ipv6_if_index: 1,
        luid: "0x0018000000000000",
        mac: null,
        status: "up",
        adapter_type: "SoftwareLoopback",
        classification: {
          class: "loopback",
          confidence: "high",
          evidence: [{ kind: "if_type", detail: "IF_TYPE_SOFTWARE_LOOPBACK (24)" }],
        },
        ipv4_addresses: [{ address: "127.0.0.1", prefix_length: 8 }],
        ipv6_addresses: [{ address: "::1", prefix_length: 128 }],
        gateways: [],
        dns_servers: [],
        ipv4_metric: 75,
        ipv6_metric: 75,
        mtu: 4294967295,
        link_speed_bps: 1_073_741_824,
        receive_link_speed_bps: 1_073_741_824,
        transmit_link_speed_bps: 1_073_741_824,
        counters: { rx_bytes: 1_200_000, tx_bytes: 1_200_000, rx_unicast_packets: 4_000, tx_unicast_packets: 4_000 },
        notes: [],
      },
    ];
  }

  const phoneBSubnet = scenario === "duplicate-subnet" ? "192.168.42.138" : "192.168.137.44";
  const phoneBGateway = scenario === "duplicate-subnet" ? "192.168.42.1" : "192.168.137.1";

  const base: AdapterInfo[] = [
    {
      name: "WiFi",
      description: "Intel(R) Dual Band Wireless-AC 8260",
      if_index: 10,
      ipv6_if_index: 10,
      luid: "0x0047008000000000",
      mac: null,
      status: "up",
      adapter_type: "Ieee80211",
      classification: {
        class: "wifi",
        confidence: "high",
        evidence: [
          { kind: "pnp_bus", detail: "PCI" },
          { kind: "pnp_service", detail: "Netwtw06" },
          { kind: "pnp_parent_chain", detail: "PCI > ACPI > ACPI_HAL > ROOT > HTREE" },
        ],
      },
      ipv4_addresses: [{ address: "192.168.29.x", prefix_length: 24 }],
      ipv6_addresses: [{ address: "fe80::10", prefix_length: 64 }],
      gateways: ["192.168.29.1"],
      dns_servers: ["1.1.1.1", "1.0.0.1"],
      ipv4_metric: 35,
      ipv6_metric: 35,
      mtu: 1500,
      link_speed_bps: 780_000_000,
      receive_link_speed_bps: 780_000_000,
      transmit_link_speed_bps: 650_000_000,
      counters: { rx_bytes: 1_842_300_120, tx_bytes: 412_980_440, rx_unicast_packets: 1_412_000, tx_unicast_packets: 521_000 },
      notes: [],
    },
    {
      name: "USB Tether A",
      description: "Remote NDIS based Internet Sharing Device",
      if_index: 22,
      ipv6_if_index: 22,
      luid: "0x0006008001000000",
      mac: null,
      status: scenario === "failover-outage" ? "down" : "up",
      adapter_type: "EthernetCsmacd",
      classification: {
        class: "usb_tether",
        confidence: "high",
        evidence: [
          { kind: "pnp_bus", detail: "USB" },
          { kind: "pnp_service", detail: "rndismp6" },
          { kind: "pnp_parent_chain", detail: "USB > PCI > ACPI > ROOT" },
        ],
      },
      ipv4_addresses: [{ address: "192.168.42.129", prefix_length: 24 }],
      ipv6_addresses: [],
      gateways: ["192.168.42.1"],
      dns_servers: ["192.168.42.1"],
      ipv4_metric: 45,
      ipv6_metric: null,
      mtu: 1500,
      link_speed_bps: 425_000_000,
      receive_link_speed_bps: 425_000_000,
      transmit_link_speed_bps: 425_000_000,
      counters: { rx_bytes: 984_110_200, tx_bytes: 204_820_110, rx_unicast_packets: 760_100, tx_unicast_packets: 294_500 },
      notes: scenario === "failover-outage" ? ["Simulated link loss / cable unplugged event"] : [],
    },
    {
      name: "USB Tether B",
      description: "Samsung Mobile USB NCM Network Adapter",
      if_index: 25,
      ipv6_if_index: 25,
      luid: "0x0006008002000000",
      mac: null,
      status: "up",
      adapter_type: "EthernetCsmacd",
      classification: {
        class: "usb_tether",
        confidence: "high",
        evidence: [
          { kind: "pnp_bus", detail: "USB" },
          { kind: "pnp_service", detail: "usbncm" },
          { kind: "pnp_parent_chain", detail: "USB > PCI > ACPI > ROOT" },
        ],
      },
      ipv4_addresses: [{ address: phoneBSubnet, prefix_length: 24 }],
      ipv6_addresses: [{ address: "fe80::25", prefix_length: 64 }],
      gateways: [phoneBGateway],
      dns_servers: [phoneBGateway],
      ipv4_metric: 50,
      ipv6_metric: 50,
      mtu: 1500,
      link_speed_bps: 480_000_000,
      receive_link_speed_bps: 480_000_000,
      transmit_link_speed_bps: 480_000_000,
      counters: { rx_bytes: 612_450_800, tx_bytes: 129_100_320, rx_unicast_packets: 482_200, tx_unicast_packets: 192_400 },
      notes: [],
    },
    {
      name: "Ethernet",
      description: "Intel(R) Ethernet Connection (I219-LM)",
      if_index: 12,
      ipv6_if_index: 12,
      luid: "0x0006008000000000",
      mac: null,
      status: "up",
      adapter_type: "EthernetCsmacd",
      classification: {
        class: "ethernet",
        confidence: "high",
        evidence: [
          { kind: "pnp_bus", detail: "PCI" },
          { kind: "pnp_service", detail: "e1dexpress" },
          { kind: "pnp_parent_chain", detail: "PCI > ACPI > ROOT" },
        ],
      },
      ipv4_addresses: [{ address: "10.20.4.x", prefix_length: 24 }],
      ipv6_addresses: [],
      gateways: ["10.20.4.1"],
      dns_servers: ["8.8.8.8", "4.2.2.2"],
      ipv4_metric: 25,
      ipv6_metric: null,
      mtu: 1500,
      link_speed_bps: 1_000_000_000,
      receive_link_speed_bps: 1_000_000_000,
      transmit_link_speed_bps: 1_000_000_000,
      counters: { rx_bytes: 310_240_120, tx_bytes: 82_120_000, rx_unicast_packets: 215_000, tx_unicast_packets: 98_200 },
      notes: [],
    },
    {
      name: "vEthernet (WSL (Hyper-V firewall))",
      description: "Hyper-V Virtual Ethernet Adapter",
      if_index: 52,
      ipv6_if_index: 52,
      luid: "0x0006008005000000",
      mac: null,
      status: "up",
      adapter_type: "EthernetCsmacd",
      classification: {
        class: "virtual",
        confidence: "high",
        evidence: [{ kind: "description", detail: "Hyper-V Virtual Ethernet Adapter" }],
      },
      ipv4_addresses: [{ address: "172.21.80.1", prefix_length: 20 }],
      ipv6_addresses: [],
      gateways: [],
      dns_servers: [],
      ipv4_metric: 5000,
      ipv6_metric: null,
      mtu: 1500,
      link_speed_bps: 10_000_000_000,
      receive_link_speed_bps: 10_000_000_000,
      transmit_link_speed_bps: 10_000_000_000,
      counters: { rx_bytes: 18_420_000, tx_bytes: 9_120_000, rx_unicast_packets: 21_400, tx_unicast_packets: 18_200 },
      notes: ["Virtual switch excluded from WAN bonding by default"],
    },
    {
      name: "Loopback Pseudo-Interface 1",
      description: "Software Loopback Interface 1",
      if_index: 1,
      ipv6_if_index: 1,
      luid: "0x0018000000000000",
      mac: null,
      status: "up",
      adapter_type: "SoftwareLoopback",
      classification: {
        class: "loopback",
        confidence: "high",
        evidence: [{ kind: "if_type", detail: "IF_TYPE_SOFTWARE_LOOPBACK (24)" }],
      },
      ipv4_addresses: [{ address: "127.0.0.1", prefix_length: 8 }],
      ipv6_addresses: [{ address: "::1", prefix_length: 128 }],
      gateways: [],
      dns_servers: [],
      ipv4_metric: 75,
      ipv6_metric: 75,
      mtu: 4294967295,
      link_speed_bps: 1_073_741_824,
      receive_link_speed_bps: 1_073_741_824,
      transmit_link_speed_bps: 1_073_741_824,
      counters: { rx_bytes: 4_200_000, tx_bytes: 4_200_000, rx_unicast_packets: 11_000, tx_unicast_packets: 11_000 },
      notes: [],
    },
  ];

  return base.map((adapter) => {
    const manualClass =
      overrides[adapter.name] ??
      overrides[String(adapter.if_index)] ??
      overrides[adapter.luid];
    if (!manualClass) {
      return adapter;
    }
    return {
      ...adapter,
      classification: {
        class: manualClass,
        confidence: "manual",
        evidence: [
          ...adapter.classification.evidence,
          { kind: "manual_override", detail: `selector '${adapter.name}' -> ${manualClass}` },
        ],
      },
      notes: [...adapter.notes, `Manual classification override active: ${manualClass}`],
    };
  });
}

function buildAnalytics(
  paths: BondedPathView[],
  nowMs: number,
  tick: number,
  connected: boolean,
  scenario: DemoScenarioId,
  windowSeconds: number,
): AnalyticsSeries {
  const pathLabels: AnalyticsSeries["path_labels"] = {};
  for (const path of paths) {
    if (path.bonding_state !== "excluded") {
      pathLabels[path.adapter_luid] = {
        name: path.name,
        adapter_class: path.adapter_class,
      };
    }
  }

  const samples: TimeSeriesSample[] = [];
  const totalPoints = 30;
  const stepSeconds = Math.max(2, Math.round(windowSeconds / (totalPoints - 1)));
  for (let i = 0; i < totalPoints; i++) {
    const offsetS = (i - (totalPoints - 1)) * stepSeconds;
    const sampleTs = new Date(nowMs + offsetS * 1000).toISOString();
    const phase = (i + tick) * 0.45;
    let aggDl = 0;
    let aggUl = 0;
    const perPath: TimeSeriesSample["per_path"] = {};

    for (const p of paths) {
      if (p.bonding_state === "excluded") continue;
      if (!connected) {
        perPath[p.adapter_luid] = {
          throughput_bps: null,
          latency_ms: null,
          loss_pct: null,
          state: p.bonding_state,
        };
        continue;
      }

      const wave = 0.86 + 0.14 * Math.sin(phase + p.adapter_if_index * 0.7);
      const isOutageWindow = scenario === "failover-outage" && p.name === "USB Tether A" && i >= 18;
      const effectiveState = isOutageWindow ? "dead" : p.bonding_state;
      const dl = isOutageWindow ? null : Math.round((p.download_bps ?? 0) * wave);
      const ul = isOutageWindow ? null : Math.round((p.upload_bps ?? 0) * wave);
      if (dl !== null) aggDl += dl;
      if (ul !== null) aggUl += ul;

      perPath[p.adapter_luid] = {
        throughput_bps: dl !== null && ul !== null ? dl + ul : null,
        latency_ms: isOutageWindow
          ? null
          : p.srtt_ms !== null
            ? Number((p.srtt_ms + Math.sin(phase + i * 0.3) * 2.1).toFixed(1))
            : null,
        loss_pct: isOutageWindow
          ? 100
          : p.loss_pct !== null
            ? Number(Math.max(0, p.loss_pct + Math.cos(phase) * 0.08).toFixed(2))
            : null,
        state: effectiveState,
      };
    }

    samples.push({
      timestamp_utc: sampleTs,
      offset_s: offsetS,
      aggregate_download_bps: connected ? aggDl : null,
      aggregate_upload_bps: connected ? aggUl : null,
      per_path: perPath,
    });
  }

  return {
    window_seconds: windowSeconds,
    path_labels: pathLabels,
    samples,
  };
}

export function buildDemoSnapshot(params: {
  scenario: DemoScenarioId;
  connected: boolean;
  lifecycleOverride?: DashboardSnapshot["connection"]["lifecycle"];
  uptimeSeconds: number;
  tick: number;
  windowSeconds?: number;
  settings: AppSettings;
  events: DiagnosticEvent[];
  probes: ProbeReport | null;
}): DashboardSnapshot {
  const {
    scenario,
    connected,
    lifecycleOverride,
    uptimeSeconds,
    tick,
    windowSeconds = 60,
    settings,
    events,
    probes,
  } = params;
  const now = Date.now();
  const nowIso = new Date(now).toISOString();
  const adapters = makeAdapters(scenario, settings.adapter_overrides);

  const warnings: string[] = [];
  if (scenario === "duplicate-subnet") {
    warnings.push(
      "Multiple active USB-tether adapters share IPv4 prefix 192.168.42.0/24 and gateway 192.168.42.1 (FR-006).",
    );
  }

  const discovery: DiscoverySnapshot = {
    timestamp_utc: nowIso,
    hostname: "DESKTOP-DEMO-WIN11",
    os: "windows",
    adapters,
    routes: [
      {
        address_family: "ipv4",
        destination_prefix: "0.0.0.0/0",
        next_hop: "192.168.29.1",
        interface_index: 10,
        interface_alias: "WiFi",
        route_metric: 0,
        interface_metric: 35,
        protocol: "NetMgmt",
      },
      {
        address_family: "ipv6",
        destination_prefix: "::/0",
        next_hop: "fe80::1",
        interface_index: 10,
        interface_alias: "WiFi",
        route_metric: 16,
        interface_metric: 35,
        protocol: "RouterDiscovery",
      },
    ],
    default_routes:
      scenario === "empty-adapters"
        ? []
        : [
            {
              address_family: "ipv4",
              interface_index: 10,
              interface_alias: "WiFi",
              gateway: "192.168.29.1",
              route_metric: 0,
              interface_metric: 35,
            },
            {
              address_family: "ipv6",
              interface_index: 10,
              interface_alias: "WiFi",
              gateway: "fe80::1",
              route_metric: 16,
              interface_metric: 35,
            },
          ],
    warnings,
  };

  const usbCount = adapters.filter((a) => a.classification.class === "usb_tether").length;
  const upCount = adapters.filter((a) => a.status === "up").length;

  const doctor: DoctorReport = {
    timestamp_utc: nowIso,
    ok: scenario !== "empty-adapters",
    checks: [
      {
        id: "demo_mode",
        status: "warn",
        summary: "Running with simulated Demo Data adapter",
        detail: "No real Windows Wintun adapter or Rust multilinkd service is connected.",
        recommendation: "Switch to Tauri IPC to inspect live host adapters and service pipe status.",
      },
      {
        id: "adapters",
        status: upCount > 1 ? "ok" : "fail",
        summary: `${upCount} adapters up / ${adapters.length} total (demo snapshot)`,
        detail: null,
        recommendation: upCount <= 1 ? "Connect at least one physical WAN adapter." : null,
      },
      {
        id: "usb_tether",
        status: usbCount >= 2 ? "ok" : "warn",
        summary: `${usbCount} USB tether adapter(s) detected (demo)`,
        detail: usbCount >= 2 ? "PnP RNDIS and USB NCM evidence present" : null,
        recommendation:
          usbCount < 2 ? "Connect two Android phones with USB tethering enabled." : null,
      },
      {
        id: "default_route_v4",
        status: discovery.default_routes.some((r) => r.address_family === "ipv4") ? "ok" : "warn",
        summary: discovery.default_routes.some((r) => r.address_family === "ipv4")
          ? "IPv4 default route present (demo)"
          : "No IPv4 default route found",
        detail: "Demo snapshot route state",
        recommendation: null,
      },
      {
        id: "ipv6_leak_policy",
        status: settings.ipv6_policy === "block_v1" ? "ok" : "warn",
        summary:
          settings.ipv6_policy === "block_v1"
            ? "IPv6 policy set to block outside tunnel at v1"
            : "IPv6 leak risk: allow_with_warning active",
        detail: "IPv4-first tunnel requires explicit IPv6 policy at M4/G3.",
        recommendation: null,
      },
    ],
  };

  const rawPaths: BondedPathView[] = adapters.map((adapter, idx) => {
    const pref = settings.path_preferences[adapter.luid] ?? {
      enabled:
        adapter.classification.class !== "loopback" &&
        adapter.classification.class !== "virtual" &&
        adapter.classification.class !== "tunnel",
      priority: idx + 1,
      backup: adapter.classification.class === "ethernet",
      data_limit_gb: adapter.classification.class === "usb_tether" ? 25 : null,
    };

    const isNonWan =
      adapter.classification.class === "loopback" ||
      adapter.classification.class === "virtual" ||
      adapter.classification.class === "tunnel";

    const wave = 0.94 + 0.06 * Math.sin((tick + idx) * 0.7);
    let baseDl = 0;
    let baseUl = 0;
    let baseSrtt: number | null = null;
    let baseMinRtt: number | null = null;
    let baseQueueDelay: number | null = null;
    let baseLoss: number | null = null;
    let bondingState: BondedPathView["bonding_state"] = isNonWan ? "excluded" : "standby";
    const pathWarnings: string[] = [];

    if (!isNonWan && pref.enabled) {
      if (adapter.name === "WiFi") {
        baseDl = 46_200_000;
        baseUl = 14_800_000;
        baseSrtt = 24.4;
        baseMinRtt = 19.2;
        baseQueueDelay = 5.2;
        baseLoss = 0.12;
        bondingState = connected ? "ready" : "standby";
      } else if (adapter.name === "USB Tether A") {
        const isDead = scenario === "failover-outage";
        baseDl = isDead ? 0 : 62_400_000;
        baseUl = isDead ? 0 : 18_600_000;
        baseSrtt = isDead ? null : 38.6;
        baseMinRtt = isDead ? null : 31.0;
        baseQueueDelay = isDead ? null : 7.6;
        baseLoss = isDead ? 100 : 0.34;
        bondingState = isDead ? "dead" : connected ? "ready" : "standby";
        if (isDead) {
          pathWarnings.push("3 missed heartbeats -> Dead; traffic shifted to active/backup paths");
        }
        if (scenario === "duplicate-subnet") {
          pathWarnings.push("Shares 192.168.42.0/24 & gateway with USB Tether B");
        }
      } else if (adapter.name === "USB Tether B") {
        const isDegraded = scenario === "duplicate-subnet";
        baseDl = isDegraded ? 18_400_000 : 34_800_000;
        baseUl = isDegraded ? 6_200_000 : 11_400_000;
        baseSrtt = isDegraded ? 82.5 : 44.1;
        baseMinRtt = 34.0;
        baseQueueDelay = isDegraded ? 48.5 : 10.1;
        baseLoss = isDegraded ? 4.8 : 0.45;
        bondingState = connected ? (isDegraded ? "degraded" : "ready") : "standby";
        if (scenario === "duplicate-subnet") {
          pathWarnings.push("Observed same public NAT endpoint; reduced WDRR weight");
        }
      } else if (adapter.name === "Ethernet") {
        const promoted = scenario === "failover-outage" && connected;
        baseDl = promoted ? 88_000_000 : 0;
        baseUl = promoted ? 29_500_000 : 0;
        baseSrtt = 14.8;
        baseMinRtt = 12.1;
        baseQueueDelay = 2.7;
        baseLoss = 0.02;
        bondingState = !connected ? "standby" : pref.backup && !promoted ? "backup" : "ready";
      }
    } else if (!isNonWan && !pref.enabled) {
      bondingState = "excluded";
    }

    const activeSending = connected && (bondingState === "ready" || bondingState === "degraded");
    const dl = activeSending ? Math.round(baseDl * wave) : connected && !isNonWan ? 0 : null;
    const ul = activeSending ? Math.round(baseUl * wave) : connected && !isNonWan ? 0 : null;

    const ip4 = adapter.ipv4_addresses[0]
      ? `${adapter.ipv4_addresses[0].address}/${adapter.ipv4_addresses[0].prefix_length}`
      : null;

    return {
      path_id: !isNonWan && pref.enabled ? idx : null,
      adapter_if_index: adapter.if_index,
      adapter_luid: adapter.luid,
      name: adapter.name,
      description: adapter.description,
      adapter_class: adapter.classification.class,
      network_identity:
        adapter.name === "WiFi"
          ? `Home-5GHz (Demo) · ${ip4 ?? ""}`
          : adapter.name === "USB Tether A"
            ? `Carrier A 5G (Demo) · ${ip4 ?? ""}`
            : adapter.name === "USB Tether B"
              ? `Carrier B LTE (Demo) · ${ip4 ?? ""}`
              : ip4,
      interface_status: adapter.status,
      bonding_state: bondingState,
      enabled: pref.enabled,
      backup: pref.backup,
      priority: pref.priority,
      weight_share_pct: null,
      download_bps: dl,
      upload_bps: ul,
      link_speed_bps: adapter.link_speed_bps,
      srtt_ms: baseSrtt !== null ? Number((baseSrtt + Math.sin(tick + idx) * 1.1).toFixed(1)) : null,
      min_rtt_ms: baseMinRtt,
      queue_delay_ms: baseQueueDelay,
      loss_pct: baseLoss,
      rx_bytes: adapter.counters.rx_bytes !== null ? adapter.counters.rx_bytes + tick * (dl ? Math.round(dl / 8) : 0) : null,
      tx_bytes: adapter.counters.tx_bytes !== null ? adapter.counters.tx_bytes + tick * (ul ? Math.round(ul / 8) : 0) : null,
      inflight_bytes: activeSending ? Math.round(((dl ?? 0) / 8) * 0.03) : null,
      inflight_cap_bytes: activeSending ? Math.round(((dl ?? 0) / 8) * 0.08 + 2800) : null,
      data_limit_bytes: pref.data_limit_gb !== null ? pref.data_limit_gb * 1024 * 1024 * 1024 : null,
      observed_endpoint:
        connected && !isNonWan && bondingState !== "dead"
          ? scenario === "duplicate-subnet" && adapter.classification.class === "usb_tether"
            ? "198.51.100.42:49152 (shared)"
            : `198.51.100.${10 + idx}:${41000 + idx * 17}`
          : null,
      warnings: pathWarnings,
      evidence: adapter.classification.evidence,
    };
  });

  const activeBpsTotal = rawPaths.reduce(
    (sum, p) => sum + ((p.bonding_state === "ready" || p.bonding_state === "degraded") ? (p.download_bps ?? 0) + (p.upload_bps ?? 0) : 0),
    0,
  );

  const paths = rawPaths.map((p) => ({
    ...p,
    weight_share_pct:
      connected && activeBpsTotal > 0 && (p.bonding_state === "ready" || p.bonding_state === "degraded")
        ? Math.round((((p.download_bps ?? 0) + (p.upload_bps ?? 0)) / activeBpsTotal) * 100)
        : null,
  }));

  const isHandshakeScenario = scenario === "connecting-handshake";
  const effectiveConnected = connected && !isHandshakeScenario;

  const activePaths = paths.filter((p) => p.bonding_state === "ready" || p.bonding_state === "degraded");
  const standbyPaths = paths.filter((p) => p.bonding_state === "backup" || p.bonding_state === "standby");

  const aggDl = effectiveConnected ? activePaths.reduce((s, p) => s + (p.download_bps ?? 0), 0) : null;
  const aggUl = effectiveConnected ? activePaths.reduce((s, p) => s + (p.upload_bps ?? 0), 0) : null;
  const combined = aggDl !== null && aggUl !== null ? aggDl + aggUl : null;

  const lifecycle: DashboardSnapshot["connection"]["lifecycle"] =
    lifecycleOverride ??
    (scenario === "empty-adapters"
      ? "disconnected"
      : isHandshakeScenario
        ? "handshaking"
        : !effectiveConnected
          ? "disconnected"
          : scenario === "failover-outage" || scenario === "duplicate-subnet"
            ? "degraded"
            : "connected");

  const defaultProbes: ProbeReport = probes ?? {
    timestamp_utc: nowIso,
    timeout_ms: 3000,
    targets: [
      { family: "ipv4", address: "1.1.1.1", port: 443 },
      { family: "ipv6", address: "2606:4700:4700::1111", port: 443 },
    ],
    results:
      scenario === "empty-adapters"
        ? []
        : [
            {
              interface_index: 10,
              interface_alias: "WiFi",
              interface_class: "wifi",
              family: "ipv4",
              target: "1.1.1.1:443",
              socket_option: "IP_UNICAST_IF=10",
              success: true,
              latency_us: 25281,
              error: null,
            },
            {
              interface_index: 10,
              interface_alias: "WiFi",
              interface_class: "wifi",
              family: "ipv6",
              target: "[2606:4700:4700::1111]:443",
              socket_option: "IPV6_UNICAST_IF=10",
              success: true,
              latency_us: 28380,
              error: null,
            },
            {
              interface_index: 22,
              interface_alias: "USB Tether A",
              interface_class: "usb_tether",
              family: "ipv4",
              target: "1.1.1.1:443",
              socket_option: "IP_UNICAST_IF=22",
              success: scenario !== "failover-outage",
              latency_us: scenario !== "failover-outage" ? 36410 : null,
              error: scenario === "failover-outage" ? "WSAENETDOWN (10050)" : null,
            },
            {
              interface_index: 25,
              interface_alias: "USB Tether B",
              interface_class: "usb_tether",
              family: "ipv4",
              target: "1.1.1.1:443",
              socket_option: "IP_UNICAST_IF=25",
              success: true,
              latency_us: 42190,
              error: null,
            },
          ],
    summary:
      scenario === "empty-adapters"
        ? { total: 0, succeeded: 0, failed: 0 }
        : scenario === "failover-outage"
          ? { total: 4, succeeded: 3, failed: 1 }
          : { total: 4, succeeded: 4, failed: 0 },
  };

  return {
    evidence_source: "demo",
    freshness: {
      captured_at_utc: nowIso,
      age_ms: 0,
      stale: false,
      note: "DEMO DATA — synthetic scenarios mirroring M1/M2 semantics; not real hardware telemetry.",
    },
    connection: {
      lifecycle,
      bonding_mode: settings.bonding_mode ?? "automatic",
      policy: settings.policy ?? "balanced",
      session_id: effectiveConnected ? "0x1000-DEMO" : null,
      connected_since_utc: effectiveConnected ? new Date(now - uptimeSeconds * 1000).toISOString() : null,
      uptime_seconds: effectiveConnected ? uptimeSeconds : null,
      reconnect_attempts: scenario === "failover-outage" ? 1 : 0,
      last_error:
        scenario === "empty-adapters"
          ? {
              code: "DISCOVERY_FAILED",
              message: "No eligible WAN adapters are currently up.",
              action_hint: "Connect Wi-Fi, Ethernet, or USB tethering and refresh discovery.",
              retryable: true,
            }
          : null,
    },
    server: {
      endpoint: `${settings.server.host}:${settings.server.port}`,
      label: "demo-agg-01 (simulated)",
      status: isHandshakeScenario
        ? "handshaking"
        : !effectiveConnected
          ? "standby"
          : scenario === "empty-adapters"
            ? "unreachable"
            : "online",
      rtt_ms: effectiveConnected ? 21.4 : null,
      handshake_protocol: "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s",
      server_key_fingerprint: "9f84:b2c1:a03e:44d1:e72a",
      psk_configured: Boolean(settings.server.psk_configured),
      replay_window_bits: 4096,
      effective_inner_mtu: effectiveConnected
        ? Math.min(settings.configured_inner_mtu ?? 1400, 1400)
        : null,
      configured_inner_mtu: settings.configured_inner_mtu ?? 1400,
    },
    aggregate: {
      download_bps: aggDl,
      upload_bps: aggUl,
      combined_bps: combined,
      sample_window_ms: 1000,
      active_paths: effectiveConnected ? activePaths.length : 0,
      standby_paths: standbyPaths.length,
      total_adapters: adapters.length,
      total_rx_bytes: effectiveConnected ? 3_749_101_240 + tick * 18_500_000 : null,
      total_tx_bytes: effectiveConnected ? 828_020_870 + tick * 5_600_000 : null,
      protocol_overhead_ppm: effectiveConnected ? 34482 : null,
      wire_overhead_ppm: effectiveConnected ? 52774 : null,
      overhead_note: effectiveConnected
        ? "50 B MultiLink framing (3.45%) vs 78 B outer IPv4+UDP+MultiLink wire overhead (5.28% at 1400 B MTU)."
        : null,
      reorder: effectiveConnected
        ? {
            data_received: 184_210 + tick * 1400,
            data_delivered: 184_168 + tick * 1400,
            bytes_delivered: 257_835_200 + tick * 1_960_000,
            duplicate_packets: 12,
            late_packets: scenario === "failover-outage" ? 38 : 6,
            oversized_dropped: 0,
            gaps_skipped: scenario === "failover-outage" ? 19 : 2,
            sequences_skipped: scenario === "failover-outage" ? 24 : 2,
            timeout_skips: scenario === "failover-outage" ? 19 : 2,
            overflow_skips: 0,
            controls_recorded: 420,
            controls_advanced: 420,
            controls_evicted: 0,
            peak_buffered_packets: scenario === "failover-outage" ? 312 : 28,
            peak_buffered_bytes: scenario === "failover-outage" ? 436_800 : 39_200,
            final_buffered_packets: 2,
            final_buffered_bytes: 2800,
          }
        : null,
      transport: connected
        ? {
            sent: 192_100 + tick * 1400,
            received: 184_630 + tick * 1400,
            codec_errors: 0,
            wrong_session: 0,
            wrong_outer_type: 0,
            replay_duplicates: 12,
            replay_too_old: 0,
            sequence_out_of_range: 0,
            aead_failures: 0,
            type_mismatches: 0,
            send_exhausted: 0,
          }
        : null,
    },
    paths: isHandshakeScenario
      ? paths.map((p) =>
          p.bonding_state === "excluded"
            ? p
            : {
                ...p,
                bonding_state: p.backup ? "backup" : "standby",
                weight_share_pct: null,
                download_bps: null,
                upload_bps: null,
                srtt_ms: null,
                min_rtt_ms: null,
                queue_delay_ms: null,
                loss_pct: null,
                inflight_bytes: null,
                inflight_cap_bytes: null,
                observed_endpoint: null,
              },
        )
      : paths,
    discovery,
    doctor,
    probes: defaultProbes,
    analytics: buildAnalytics(paths, now, tick, effectiveConnected, scenario, windowSeconds),
    events,
  };
}
