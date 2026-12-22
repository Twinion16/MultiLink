# M1 — Two-Phone USB Tethering Test Plan

**Status:** **PENDING — not executed.** No Android phones were connected to this machine during the 2026-12-22 M1 verification. The current build includes PnP evidence and manual class overrides; the field behavior below still needs to be recorded.  
**Scope:** Manual, standard-user, read-only characterization of two Android phones over USB tethering for M1 discovery and interface-bound probing.  
**Out of scope:** Wintun, routes, DNS, firewall, proxy, services, throughput benchmarking, aggregation claims, or any privileged operation. Real internet aggregation belongs to M5/G4.

This plan exists so M1 can be closed honestly after the phones are available. Until results are recorded below (or the user explicitly accepts the gap), M1 remains open and the USB-tether and simultaneous-path behavior remain unverified.

---

## 1. Prerequisites and consent

- Two Android phones available, referred to as **Phone A** and **Phone B**; record models, Android/OEM versions and carriers only in a private field report if approved by the user.
- Two data-capable USB cables. Phone tethering must be permitted by the user's plan/terms; stop if there is a carrier restriction or concern about mobile-data charges.
- Confirm both phones can enable **USB tethering** before starting. Do not change phone firmware, developer settings, Windows drivers or network configuration as part of this test.
- Standard Windows user only; do not run an elevated shell. Run on a machine state with no Wintun/MultiLink adapter and no active VPN/tunnel if possible; record any that exist.
- Run the current M1 build and confirm the automated suite passes:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p multilink-cli -- discover
cargo run -p multilink-cli -- doctor
```

- Stop and record the state if Windows unexpectedly changes routes/DNS/firewall/proxy or asks to install a driver. Do not attempt to "fix" network settings as part of this plan.

**Probe data note:** TCP probes contact the configured target endpoints (default `1.1.1.1:443` and `[2606:4700:4700::1111]:443`) and may use a small amount of tethering data. They do not resolve DNS. Override targets only with literal IPs owned/approved for testing.

---

## 2. Safety and evidence rules

### 2.1 Read-only safety

Allowed commands are `multilink discover`, `multilink doctor`, `multilink probe`, and read-only observation of adapter/route state (for example `multilink discover --json`). Do **not** run `New-NetRoute`, `Set-NetIPInterface`, `Set-DnsClientServerAddress`, `Enable-NetAdapter`, firewall changes, proxy changes, `netsh` writes, or Wintun setup.

Do not run the probe with custom scripts that modify interface options persistently; `multilink probe` sets `IP_UNICAST_IF`/`IPV6_UNICAST_IF` per fresh socket only.

### 2.2 Privacy and redaction

Raw `discover --json`/`probe --json` output contains MAC addresses, private addresses, hostname and adapter details. **Do not commit raw JSON.** Write temporary JSON under `%TEMP%`, extract only redacted fields, then delete the temporary files:

```powershell
$tmp = Join-Path $env:TEMP 'multilink-phone-discover.json'
cargo run -p multilink-cli -- discover --json > $tmp
$d = Get-Content $tmp -Raw | ConvertFrom-Json
# Summarize only: counts, classes, statuses, masked subnets (e.g. x.x.x.0/24),
# default route family/alias/ifIndex/metrics, warning/evidence kinds.
Remove-Item -Force $tmp
```

Never record phone numbers, IMEI/serial numbers, SIM identifiers, account details, SSIDs, MAC addresses, public IPs or packet payloads. Prefer recording subnet **prefix and duplicate yes/no** rather than full private addresses; if an exact private IP is needed for debugging, keep it out of committed files.

---

## 3. Characterization stages

Record the date/time (with timezone), machine state and exact commands for every stage. Keep Phone A and Phone B equipment/carrier details in a private note and reference them as A/B in public records.

### Stage 0 — Baseline without phones

- Run `discover`, `doctor`, `doctor --json` and `probe --json` before connecting anything.
- Record adapter count, up count, tunnel-class count, USB-tether count (expected 0), default routes for IPv4/IPv6, warnings, and `doctor` status for `usb_tether` (expected warning with 0 detected).
- Record which adapter currently carries the default route.

### Stage 1 — Phone A alone

- Connect Phone A by USB and enable USB tethering. Wait for Windows to finish enumerating it; do not install/reconfigure drivers.
- Run `discover --json` and summarize:
  - New adapter alias, description, ifIndex, IPv6 ifIndex, LUID, status, `adapter_type`, class/confidence and `classification.evidence` entries.
  - Whether class is `usb_tether`; inspect `classification.evidence` for `pnp_bus`, `pnp_service`, `pnp_parent_chain` and description/media/if-type/hardware fields; note any mismatch as a classifier finding. If the automatic class is wrong, also try the in-memory override without changing the phone/Windows (for example `discover --override "<ALIAS_OR_IFINDEX>=usb_tether" --json`) and record both results.
  - IPv4 subnet (masked prefix), IPv6 presence/prefix, gateway(s) (masked if needed), DNS count, interface metric, MTU, link speeds and counters.
  - Default-route entries (family, alias/ifIndex, route metric, interface metric) and any warnings.
- Run `doctor --json`; record `usb_tether` summary/status and any warnings.
- Probe the new adapter explicitly (use its alias, ifIndex or LUID):

```powershell
cargo run -p multilink-cli -- probe --interface <ADAPTER_ALIAS_OR_IFINDEX_OR_LUID> --timeout-ms 3000 --json
```

Record family, target, socket option, success/failure, latency and error for IPv4 and IPv6. Probe failure is an observation, not a reason to change system state.

### Stage 2 — Phone B alone

- Disconnect Phone A (record whether the adapter disappears and whether Windows returns to the Stage 0 default route), then connect Phone B and repeat Stage 1.
- Compare A vs B: both should appear as real adapters; record any differences in naming, class evidence, subnet or metrics.

### Stage 3 — Both phones simultaneously

- With Phone A still connected, connect Phone B and enable its USB tethering while A remains tethering. Do not disable Wi-Fi by hand; observe what the phones/Windows do.
- Run `discover --json`, `doctor --json`, and default `probe --json` (which selects eligible up adapters). Also probe each tether adapter explicitly with both families.
- Record:
  - Whether both tether adapters are present and `Up` simultaneously; total adapter/up counts; class evidence for each.
  - Whether their IPv4 `/24` prefixes and/or gateways are identical; whether `discover` emits the duplicate-prefix and/or shared-gateway warnings (the warnings currently require both to classify as `usb_tether` and be `Up`).
  - All default routes for IPv4 and IPv6: which adapters appear, route metrics, interface metrics; whether the original Wi-Fi default route remains.
  - Wi-Fi state/coexistence: did either phone disable Wi-Fi or change Windows' Wi-Fi connection? Record the observation; do not force changes.
  - `doctor` `usb_tether` result (should report 2 detected if both are classified as USB tether) and warnings.
  - Probe outcome per adapter/family, including whether traffic on each adapter succeeds independently.
- If both phones use the same subnet/gateway, explicitly record that fact and whether interface-bound probes still work; do not claim isolation works generally from one trial.

### Stage 4 — Reconnect and recovery

With both phones connected, exercise at least:

1. Unplug Phone A's USB cable, wait for enumeration state to settle, record adapter/default-route state and probe Phone B.
2. Reconnect Phone A, re-enable tethering if needed, record whether the adapter alias/ifIndex/LUID changes, default-route state, warnings and probe results.
3. Repeat for Phone B.
4. If feasible without changing settings, toggle USB tethering off/on once on each phone and record the same fields.

Also record any case where Windows leaves a stale/disconnected adapter or fails to return the baseline network state; that is a finding for M1/M4, not something to repair with privileged commands.

### Stage 5 — Optional Wi-Fi coexistence observation

If at least one phone allows tethering while keeping Wi-Fi on, record whether Windows can see Wi-Fi plus one or two USB tether adapters at the same time, the default-route set and whether probes succeed on each. If the phone disables Wi-Fi while tethering (an OEM/carrier behavior), record that fact and do not attempt to override it.

---

## 4. Evidence to record

Use this template in a private field note first; copy only redacted results into project records after user review.

```markdown
### Two-phone characterization — YYYY-MM-DD HH:MM TZ

- Build/commit:
- Windows version/build:
- User privilege: standard (IsAdmin=False)
- Baseline adapters/up/default routes:
- Phone A: model/Android/OEM/carrier (private note reference), alias/ifIndex/LUID, class+confidence+evidence kinds, IPv4 prefix (masked), IPv6 prefix present?, gateways count/shared?, DNS count, metrics, MTU/link speed/counters, default route entries
- Phone B: (same fields)
- Simultaneous: both present/up? class/evidence, duplicate /24 or gateway? warnings emitted?, default routes per family, Wi-Fi coexistence observation
- Probes: interface/family -> success/failure, latency/error, socket option (for A, B, both, reconnect)
- Reconnect: unplug/replug behavior, alias/ifIndex/LUID reuse or change, default-route recovery, stale adapter notes
- Doctor results: usb_tether status/summary, tunnel warnings, other warnings/failures
- Safety check: standard user, no routes/DNS/firewall/proxy/adapter changes made by MultiLink; temp JSON deleted
- Findings/limitations (classifier mismatch, duplicate subnet/gateway, probe failure, Wi-Fi disabled by OEM)
- What remains unverified:
```

### 4.1 Completion checklist

- [ ] Stage 0 baseline recorded.
- [ ] Phone A alone characterized and probed for both families.
- [ ] Phone B alone characterized and probed for both families.
- [ ] Both phones simultaneously observed; adapter/default-route/shared-subnet/gateway/Wi-Fi-coexistence results recorded.
- [ ] Reconnect/unplug/replug behavior recorded for both phones.
- [ ] Evidence redacted; raw JSON deleted; date, commands and environment recorded.
- [ ] `PROJECT_STATE.md`, `MILESTONES.md`, and any classifier limitation updated from the actual findings.
- [ ] User/reviewer accepted the M1 phone evidence or explicitly accepted the gap in writing.

---

## 5. Interpretation and follow-up

- Observing two tether adapters and successful probes proves only that M1 can **see and address** them; it does **not** prove bandwidth aggregation, failover, duplicate-subnet safety for the tunnel, or carrier support.
- If the phones use duplicate subnets or gateways and probes fail, document the limitation and the exact probe errors. Do not propose changing phone/root settings as an M1 requirement; that is a design/field-test decision for later milestones.
- If either phone is misclassified (for example as Ethernet/other), record the actual evidence fields and whether a manual `--override` fixes the reported class for the current invocation. PnP bus/service evidence and manual override are implemented in the M1 build; this test still must not claim real USB-tether classification or L3 binding is verified until the plan is actually executed.
- After recording results, update:
  - [PROJECT_STATE.md](../PROJECT_STATE.md) — verified phone facts and remaining unknowns.
  - [MILESTONES.md](../MILESTONES.md) — M1 evidence/exit-criteria status.
  - [M1_DISCOVERY.md](M1_DISCOVERY.md) — any behavior or limitation discovered.
- M1 remains **open for formal acceptance** until the phone characterization is completed or explicitly waivered, and the M1 review is recorded. M2 protocol work that does not depend on phones may proceed in parallel, but real multipath/system-wide claims remain unverified.
