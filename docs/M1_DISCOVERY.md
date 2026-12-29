# M1 — Windows Network Discovery CLI

**Status:** M1 non-hardware implementation complete and locally verified on 2026-12-22. **Two-phone USB-tether characterization remains pending** (see [M1_PHONE_TEST_PLAN.md](M1_PHONE_TEST_PLAN.md)); final M1 review/acceptance should record that as verified or explicitly track it as an unverified field gap.

**Safety:** Read-only, standard-user operation. No Wintun adapter, route, DNS, firewall, proxy, adapter or service changes. No administrator rights are required.

---

## 1. Commands

```powershell
# Human-readable native discovery
cargo run -p multilink-cli -- discover

# Machine-readable discovery (contains MAC/private addresses — do not commit raw output)
cargo run -p multilink-cli -- discover --json

# Environment and prerequisite checks
cargo run -p multilink-cli -- doctor
cargo run -p multilink-cli -- doctor --json

# Interface-bound TCP probes (default targets: 1.1.1.1:443 and [2606:4700:4700::1111]:443)
cargo run -p multilink-cli -- probe
cargo run -p multilink-cli -- probe --interface WiFi --timeout-ms 3000 --json
cargo run -p multilink-cli -- probe --interface 10 --ipv4-target 1.1.1.1:443 --ipv6-target "[2606:4700:4700::1111]:443"

# Optional read-only JSON config file and in-memory class overrides (repeatable)
cargo run -p multilink-cli -- discover --config .\multilink.json --override "WiFi=wifi" --json
cargo run -p multilink-cli -- doctor --override "Ethernet=usb_tether" --json
cargo run -p multilink-cli -- probe --override "WiFi=wifi" --interface WiFi --timeout-ms 3000 --json
```

`probe --interface` (and override selectors) accept a case-insensitive adapter alias, decimal `ifIndex`, or full-width LUID (16 hex digits, with or without `0x`). Without `--interface`, probing selects only adapters that are `Up` and not classified as loopback, virtual, or tunnel. An explicit selector may target any discovered adapter, including loopback, for local verification.

`--timeout-ms` accepts `1..=60000` ms (default `1000`). Targets are literal IP literals only; no DNS resolution is performed. IPv4 targets use `ADDRESS:PORT`; IPv6 targets use `[ADDRESS]:PORT`. Port `0` is rejected.

Exit codes:

- `discover`: `0` on success, `1` on error (including invalid config or override).
- `doctor`: `0` when `report.ok` is true (no failed check; warnings are allowed), `2` when a failed check exists, `1` on a fatal error.
- `probe`: `0` only when every probe succeeded, `2` when at least one probe failed, `1` on selector, target, validation, discovery or runtime errors.

### 1.1 Configuration and manual classification overrides

M1 reads an optional read-only JSON file; it never creates or writes configuration. Only `adapter_overrides` is accepted (unknown fields are rejected):

```json
{
  "adapter_overrides": {
    "Ethernet 3": "usb_tether",
    "10": "wifi",
    "0x000000000000000A": "ethernet"
  }
}
```

- **Resolution order:** explicit `--config PATH` > `MULTILINK_CONFIG` environment variable > `%APPDATA%\MultiLink\config.json` when that default file exists. An explicit or environment-specified path must exist and parse; a missing default file is treated as an empty configuration.
- **Class values:** `wifi`, `ethernet`, `usb_tether`, `bluetooth`, `virtual`, `loopback`, `tunnel`, `other`.
- **Precedence:** file overrides are applied in deterministic selector order, then repeatable CLI `--override SELECTOR=CLASS` values are applied in argument order. Later matching overrides win.
- **Effect:** an override changes the in-memory classification for that invocation, sets `classification.confidence` to `manual`, appends `{"kind":"manual_override","detail":"selector '<selector>' -> <class>"}`, and adds a note. It does not modify the adapter or any persistent setting.
- **Diagnostics:** a selector that matches no discovered adapter produces the warning `manual override selector '<selector>' matched no adapter`. Invalid JSON, unknown fields, bad selectors, bad class names or an unreadable explicit config exit `1` with a typed error.
- **Downstream:** `discover`, `doctor` and `probe` all use the same in-memory options and therefore report the effective class; warnings (for example, `tunnel_adapters` or `usb_tether`) are computed after overrides.

A manual override is a user-controlled escape hatch for misclassified or unusual adapters; it is evidence-labeled as `manual` and does not replace automatic PnP/description evidence.

---

## 2. Native implementation

### 2.1 Adapters, PnP identity and routes

`multilink-core` uses the Windows IP Helper, CfgMgr32 and Registry APIs directly through `windows-sys`:

- `GetAdaptersAddresses(AF_UNSPEC, GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_INCLUDE_ALL_INTERFACES, ...)` with retry-sized buffers for friendly name, description, LUID, ifIndex/IPv6 ifIndex, operational status, `IfType`, addresses/prefix lengths, gateways, DNS servers, IPv4/IPv6 metrics and MTU.
- `GetIfEntry2` by LUID (falling back to ifIndex) for operational status, media type, physical medium, hardware/filter flags, MTU, receive/transmit link speed and byte/unicast counters. If `GetIfEntry2` fails for one adapter, the adapter is retained with a note and a warning rather than aborting discovery.
- `GetIpForwardTable2` for IPv4 and IPv6 routes and default routes; the table is released with `FreeMibTable`. Route interface metrics are joined from the discovered adapters.
- `GetComputerNameExW(ComputerNameDnsHostname)` for the hostname.

**NDIS filter pseudo-interfaces:** `GAA_FLAG_INCLUDE_ALL_INTERFACES` is required to see all real adapters, but it also exposes filter-layer pseudo-interfaces. Discovery skips entries where `MIB_IF_ROW2.InterfaceAndOperStatusFlags` bit `0x02` (`FilterInterface`) is set.

**PnP evidence lookup (read-only):**

1. `ConvertInterfaceLuidToGuid` resolves the adapter LUID to its network class GUID.
2. Read `HKLM\SYSTEM\CurrentControlSet\Control\Network\{4d36e972-e325-11ce-bfc1-08002be10318}\{GUID}\Connection` value `PnpInstanceID` (`REG_SZ`).
3. `CM_Locate_DevNodeW` locates the device node; `CM_Get_DevNode_Registry_PropertyW` reads the enumerator (`CM_DRP_ENUMERATOR_NAME`, with a device-ID prefix fallback) and driver service (`CM_DRP_SERVICE`).
4. `CM_Get_Parent` walks the parent chain (bounded to eight ancestors), collecting deduplicated enumerator names.

Only safe evidence labels are emitted: `pnp_bus`, `pnp_service`, and `pnp_parent_chain` (for example `PCI > ACPI > ACPI_HAL > ROOT > HTREE`). Raw PnP instance IDs/serials are never emitted. Missing registry/device data simply omits PnP evidence; it does not fail discovery.

### 2.2 JSON fields

`discover --json` emits `timestamp_utc`, `hostname`, `os`, `adapters`, `routes`, `default_routes` and `warnings`.

Each adapter includes: `name`, `description`, `if_index`, `ipv6_if_index`, `luid` (16 hex digits prefixed with `0x`), `mac`, `status`, `adapter_type`, `classification` (`class`, `confidence`, `evidence`), `ipv4_addresses`/`ipv6_addresses` with prefix lengths, `gateways`, `dns_servers`, `ipv4_metric`/`ipv6_metric`, `mtu`, `link_speed_bps`, `receive_link_speed_bps`, `transmit_link_speed_bps`, `counters` and `notes`.

Each route includes family, destination prefix, next hop, interface index/alias, route metric, interface metric and protocol. `default_routes` extracts `0.0.0.0/0` and `::/0`. Warnings are emitted for multiple active USB-tether adapters sharing an IPv4 `/24` subnet or gateway, and when an active tunnel adapter is present (including one produced by a manual override).

### 2.3 Classification and evidence

Classification records evidence from description, `IfType`, media type, physical medium, hardware-interface flag and any PnP evidence. The class order is: loopback, tunnel, USB tether, Bluetooth, virtual, Wi-Fi, Ethernet, other. Confidence is `high` when strong device/type evidence determines the class, `medium` for description/fallback evidence, and `manual` for overrides.

- **USB tether:** PnP service containing `rndis`, `usbncm` or `tether`; otherwise description heuristics including RNDIS, Remote NDIS, Android USB tethering/sharing, or USB plus NDIS/tether/Android. A generic USB Ethernet controller (for example a Realtek USB GbE with a non-tether service) remains `ethernet`; this is covered by a test.
- **Bluetooth:** PnP enumerator starting with `bth`, PnP service containing `bthpan`, or Bluetooth in description/media/physical medium.
- **Tunnel/virtual/loopback/Wi-Fi/Ethernet:** `IfType`, known tunnel names/descriptions, virtual switch/WAN miniport evidence and media type, as before.

PnP bus/service evidence strengthens classification where Windows exposes it, but it is not a guarantee for every tether driver or phone. Real USB-tether behavior remains subject to the pending two-phone plan; `adapter_overrides` is the documented fallback and is exposed in JSON as manual evidence.

---

## 3. Interface-bound probe behavior

For each selected adapter and target, `probe` creates a fresh Winsock TCP socket, sets the interface option, enables nonblocking mode, starts a TCP connect and waits with `select` up to the timeout, then reads `SO_ERROR`. All handles and Winsock state are closed on exit.

- IPv4: `setsockopt(IPPROTO_IP, IP_UNICAST_IF, ...)` with the interface index in **network byte order**.
- IPv6: `setsockopt(IPPROTO_IPV6, IPV6_UNICAST_IF, ...)` with the interface index in **host byte order**.
- The `socket_option` result field records which option/index was applied.
- Bind failures/timeouts are reported per result with the WSA symbol/code or timeout message; one failed probe does not abort other probes.

JSON result fields: `interface_index`, `interface_alias`, `interface_class`, `family`, `target`, `socket_option`, `success`, `latency_us` and `error`; the report adds `timeout_ms`, `targets` and a `summary` of total/succeeded/failed. No system configuration is read-modified or persisted by probing. The probe path uses the same config/override options as discovery, so `interface_class` reflects any manual override.

---

## 4. Tests

Executed 2026-12-22 from the repository root with Rust `1.100.0` (`x86_64-pc-windows-msvc`):

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pwsh -NoProfile -File scripts/check-licenses.ps1
```

All four commands exited `0`. **46 tests passed, 0 failed:**

- **33 unit tests** in `multilink-core`: 7 config/override/selector tests, 16 discovery/classification/PnP/evidence/formatting tests, 1 doctor serialization test, and 9 probe/selection/target/WSA tests.
- **3 native discovery integration tests** in `crates/multilink-core/tests/native_discovery.rs` (required fields/JSON round-trip, route/default-route consistency, exclusion of NDIS filter pseudo-interfaces).
- **3 interface probe integration tests** in `crates/multilink-core/tests/interface_probe.rs` (IPv4 and IPv6 loopback probes through `IP_UNICAST_IF`/`IPV6_UNICAST_IF`, unreachable-port failure).
- **7 CLI integration tests** in `crates/multilink-cli/tests/cli.rs` (`discover --json` contract, `doctor --json` checks, probe help/options, loopback probe JSON for both families, unknown-interface/bad-target exit codes, config+CLI override precedence including probe, unmatched-selector warning and invalid override/config exit codes).

Tests bind loopback listeners only for local probe verification; no privileged network setup or external dependency is required for the automated suite. `scripts/check-licenses.ps1` verified all 31 resolved packages (29 third-party) use allowlisted licenses and that `THIRD_PARTY_NOTICES.md` lists each third-party package version. `cargo-deny` is configured in `deny.toml`/CI but is not installed locally; at M1 time the GitHub Actions workflow had not been executed.

**Follow-up (2026-12-29):** the repository is pushed to the private GitHub remote `Twinion16/MultiLink` and hosted GitHub Actions CI now runs; run `52515115405` on `def2ad7` passed both the Windows fmt/clippy/test job and the license script + `cargo-deny` job (see `PROJECT_STATE.md` §9.4.2 and ADR-0039). The `cargo-deny` binary is still not installed locally.

---

## 5. Live verification on this machine (2026-12-22)

Run as a standard user (`IsAdmin=False`), with no MultiLink/Wintun adapter and no system changes.

- **Discovery (2026-12-22T16:07:33.213Z, exit 0):** 24 adapters (9 up, 15 down); classes `bluetooth=1`, `ethernet=2`, `loopback=1`, `tunnel=7`, `virtual=12`, `wifi=1`; 56 routes (29 IPv4, 27 IPv6) with interface metrics populated; 2 default routes; 0 warnings. **16 adapters** carried all three PnP evidence kinds (`pnp_bus`, `pnp_service`, `pnp_parent_chain`).
- **Wi-Fi adapter:** ifIndex 10, LUID `0x0047008000000000`, up, class `wifi`, confidence `high`; PnP evidence `pnp_bus=PCI`, `pnp_service=Netwtw06`, `pnp_parent_chain=PCI > ACPI > ACPI_HAL > ROOT > HTREE`.
- **Default routes:** IPv4 via Wi-Fi ifIndex 10, route metric 0, interface metric 35; IPv6 via Wi-Fi ifIndex 10, route metric 16, interface metric 35.
- **Doctor (2026-12-22T16:07:34.541Z, exit 0):** `ok=true`, 13 checks; all adapter/native discovery/probe-transport/default-route checks passed; warnings for `tunnel_adapters` (tunnel-class adapters present) and `usb_tether` (0 detected). Warnings do not make `doctor` fail.
- **Interface-bound probes (2026-12-22T16:07:35.027Z, exit 0):** `--interface WiFi --timeout-ms 3000` succeeded 2/2; IPv4 latency `25281 us`, IPv6 latency `28380 us`.
- **Manual override (2026-12-22T16:07:35.470Z, exit 0):** `discover --override WiFi=tunnel --json` reported Wi-Fi class `tunnel`, confidence `manual`, evidence `selector 'WiFi' -> tunnel`, and one warning because an Up adapter was thereby classified as a tunnel. No config file was written.
- **Earlier probe observation:** at `2026-12-22T15:37:35Z` one 1000 ms IPv6 probe hit an external timeout (exit `2`); an immediate `ping -6` succeeded and retries at 1000, 3000 and 5000 ms succeeded for both families. Recorded rather than hidden; see §6.
- **Safety checks:** standard user; 0 MultiLink/Wintun adapters; 0 `10.77.*` routes; proxy disabled; raw discovery/doctor/probe JSON was written only under `%TEMP%` and deleted after extracting redacted summaries.

---

## 6. Known limits and remaining M1 field work

- **Two-phone USB-tether characterization is pending:** no Android phones were connected during the 2026-12-22 runs. Follow [M1_PHONE_TEST_PLAN.md](M1_PHONE_TEST_PLAN.md). M1 stays open for formal acceptance until that evidence is recorded or explicitly accepted as unverified by the user.
- PnP evidence and manual overrides are implemented and unit/CLI tested, and live PnP evidence was observed on 16 adapters (Wi-Fi `PCI`/`Netwtw06`, Bluetooth `BTH`/`BthPan`, etc.). Real phone USB-tether service names and simultaneous-tether behavior remain unverified until the pending plan runs.
- `cargo-deny` is configured (`deny.toml` + `.github/workflows/ci.yml`) and the local license/notices script passes; hosted GitHub Actions CI (license script + `cargo-deny`) passed on `def2ad7` (run `52515115405`, 2026-12-29), but the `cargo-deny` binary is still not installed locally.
- External probe latency/timeouts vary with the network; the transient IPv6 timeout above is a network observation, not a hidden code failure.
- No actual simultaneous Wi-Fi + two USB-tether multipath, duplicate-subnet behavior, or internet aggregation has been verified; those remain M2/M4/M5 work behind the relevant gates.
- Wintun, routes, DNS, firewall, service and installer work remain deferred behind G3/G5.
