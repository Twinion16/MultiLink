# MultiLink progress

See [Milestones](#milestones) for the current status and [Next](#next) for the outstanding checks.

Evidence labels: **simulated** (virtual clock), **local** (loopback or mocked), **field** (real separate networks). No field result exists yet.

## M2 exit review

[PR #47](https://github.com/Twinion16/MultiLink/pull/47) passed [eight 60-second smoke runs](https://github.com/Twinion16/MultiLink/actions/runs/53288242394) and added three fixed wire examples and repeatable outage tests for three and four paths. The Windows workspace passed 637 tests. The simulator passed 92 of 92 checks in 12 named scenarios. [Evidence and limits](TEST_STRATEGY.md#6-fuzzing).

The two manual tests on `b1fff75` used Windows and Debian WSL2 on one computer. Both passed with a fake Windows packet device and real Linux TUN. The temporary harness selected `multilink-dev` and used `awk` for address discovery. PR #46 subsequently changed Windows socket reuse. G3 still requires a separate Windows VM run and service review.

## Windows client to Linux server — local Kali WSL2 transport integration (PR #44, merged)

- **GitHub Actions Linux server artifact:** Added [`.github/workflows/linux-server-binary.yml`](.github/workflows/linux-server-binary.yml) (`ubuntu-latest`, Rust 1.100.0, `cargo build --locked --release -p multilink-server`) to produce the Linux x86_64 ELF binary without installing a Rust toolchain inside Kali WSL2 (`ldd` Debian GLIBC 2.42 runs the Ubuntu 24.04 binary directly).
- **Real cross-platform UDP + TUN verification ([`crates/multilink-client/tests/windows_linux_wsl.rs`](crates/multilink-client/tests/windows_linux_wsl.rs)):**
  - **Windows `multilink-client` crate -> Kali `multilink-server`:** Using Windows DPAPI secrets, `Settings::load`, real `Adapters` discovery (`vEthernet (WSL)`), and Win32 `IP_UNICAST_IF` / `SO_RCVBUF` sockets, the Windows client connected over the private Hyper-V WSL switch (`172.21.80.1` -> `172.21.85.57:51820`), completed Noise `IKpsk2` + `PATH_ACK`, sent encrypted IPv4 ICMP Echo Requests into Kali's real `/dev/net/tun` interface (`mlwin0`, `10.77.0.1/24`), received 6/6 Linux-kernel ICMP Echo Replies back on Windows, and cleaned up on `SESSION_CLOSE` (**local**, single PC, `FakeDevice` on Windows).
  - **Two separately bound Windows sockets (`UdpClient::from_sockets`) -> Kali `multilink-server`:** Two distinct local UDP ports on `172.21.80.1` split 10 encrypted ICMP Echo Requests 5/5 across both sockets, verified replay protection (`replayed_packets >= 1` in Kali `status.json`), survived blackholing one UDP port to `Dead` and recovered it back to `Ready` (resuming traffic across both paths after exhausting the remaining WDRR deficit quantum), and automatically reconnected with fresh sessions across both graceful `SIGTERM` and abrupt `SIGKILL` server restarts (**local**, two logical UDP sockets on the same virtual switch; not two independent physical uplinks).
- Checked only by its author; PR #43 merged into main. G3, G4 and G5 are not approved.

## M3 — UDP poll ordering fix and server integration verification (PR #43, merged)

- **Cause:** `UdpClient::poll` and `UdpServer::poll` in `crates/multilink-engine/src/udp.rs` executed `engine.tick(now_us)` before `drain_incoming(now_us, ...)`. When an incoming `PONG` or gap-filling `DATA` packet was already sitting in the OS UDP socket buffer as a heartbeat or reorder deadline elapsed, `tick` ran first — wiping `heartbeat_successes` via a spurious missed heartbeat or skipping a reorder gap and dropping the buffered packet as `Late`.
- **Fix:** Drain nonblocking UDP sockets (`drain_incoming`) before evaluating `engine.tick(now_us)` in both `UdpClient::poll` and `UdpServer::poll`, matching `WaitableDevice` timer-after-activity ordering.
- **Verification:**
  - Added two real-UDP loopback regression tests in `crates/multilink-engine/tests/udp_loopback.rs` (both fail before the fix and pass after).
  - Added four real-UDP loopback acceptance tests in `crates/multilink-server/tests/udp_acceptance.rs` exercising CLI key/PSK generation (`new-key`, `new-psk`, `check`), `Settings::load`, `Service::turn`/`shutdown`, multi-client IPv4 source checks and return routing, AEAD bit-flip tamper rejection, replay rejection, multipath out-of-order reassembly, blackhole failover (`Dead`) and `PING`/`PONG` recovery (`Ready`), NAT rebind, `PATH_CLOSE`, and redacted JSON logging (**local**, in-memory `PacketDevice` on Windows).
  - Exercised `multilink-server.exe` CLI subcommands (`new-key`, `new-psk`, `check`, `run` refusal on Windows). Note: local Kali WSL2 has `ip`/`nft`/`tc`/`tcpdump` and `/dev/net/tun` without `rustc`/`cargo`/`cc`, so live Linux `tests/netns` execution on this change relies on Linux CI (`ubuntu-latest`); previously all 10 `netns` tests passed on `main` (`c3865ca`, GitHub run [53129337974](https://github.com/Twinion16/MultiLink/actions/runs/53129337974)).
- Checked only by its author. G3, G4 and G5 are not approved.

## M4 — the journal can always record a refusal (PR #40, merged)

On Windows the journal sometimes could not replace an intent with a refusal: error 5, access denied. One test failed in 4 to 12 of 100 runs because of it.

- **Cause:** an intent was published through a hard link, and the staging name was then deleted. For about a second Windows sometimes refuses to replace such a file. No program had it open: exclusive opening and deleting still worked. Only the Windows kernel (PID 4) was listed as its user. Which part of the kernel is not known; finding out needs administrator rights.
- **Effect:** the connection stopped with a journal error and was rolled back. After a crash or a failed rollback the disk held only the original intent, the case in which recovery can delete another program's route (ADR-0053, proposed amendment).
- **Fix:** one atomic move that never overwrites. The journal format and the order of steps are unchanged.
- **Local, one PC, temporary folders and simulated network settings:** the test passed 300 of 300 runs. The old build failed 6 of 100 at the same time. A new test replaces 600 intents.
- Checked only by its author. The crash window of ADR-0053 stays. G3 and G4 are not approved.

## M5 — a link keeps its speed when its delay jumps (PR #36, merged)

When the RTT of a link jumped by 0.2 to 0.8 s, only about 0.1 of 1 Mbps arrived. The longer route looked like a queue, and the speed estimate was cut again and again. The scheduler now tells the two apart. The rule is **ADR-0058, proposed: both owners decide.**

- **Simulated, 8 seeds:** one link delivers 0.99 to 1.00 Mbps (median), the worst seed 0.85. The same if both of two links jump. If only one of two links jumps, nothing changes: 0.97 to 1.00 before and after.
- **Not better:** jumps of 1 s and more. **Weak spot:** a link with a 1 s buffer that becomes slow in the same moment can get too much for a while. Numbers: `TEST_STRATEGY.md`, "Delay jumps".
- **Local:** 100 cuts, run [52885654074](https://github.com/Twinion16/MultiLink/actions/runs/52885654074) with this engine on the temporary branch `exp/m5-rtt-jump-sweep`: pause median 0.84 s, p90 1.15 s, maximum 2.09 s, none over 4 s. Before, run [52853979689](https://github.com/Twinion16/MultiLink/actions/runs/52853979689): 0.92 s, 1.56 s, 2.08 s, none over 4 s. So failover did not get worse. The smaller numbers can be chance.
- Checked only by its author. No field test. G3 and G4 are not approved.

## M5 Parts C and D — server deployment and G4 test plan (PR #35, merged)

- systemd units, an install script with update and rollback (`deploy/linux`), and a guide for beginners: [docs/LINUX_SERVER_GUIDE.md](docs/LINUX_SERVER_GUIDE.md). The server runs without root, with `CAP_NET_ADMIN` only, and never without its firewall rules.
- **Local:** a GitHub machine installs the files with its real systemd and runs the server inside a network namespace: start, transfer, crash, update, rollback, stop, uninstall. Not tested on a real server.
- Plan for the two-phone test, with the open decisions of both owners: [docs/G4_TEST_PLAN.md](docs/G4_TEST_PLAN.md). Not run. G4 is not approved.

## M5 Part A — shorter failover pause (PR #34, merged)

After the first missed heartbeat the engine sends two quick probes. A silent path is taken out of use about 0.7 s earlier when another path is usable (ADR-0057, accepted by both owners).

- **Local:** 100 cuts, GitHub run [52853979689](https://github.com/Twinion16/MultiLink/actions/runs/52853979689) of `24580d8` on `exp/m5-fast-probes` (same engine): pause median 0.92 s, maximum 2.08 s, none over 4 s. Before, run [52818275865](https://github.com/Twinion16/MultiLink/actions/runs/52818275865): 0.99 s, 6.85 s, 2 over 4 s. `Dead` timing is unchanged.
- **Simulated:** the review found that the first version raised false alarms for short radio stalls and ignored a late PONG. Both are fixed. The numbers, also the cases that got worse, are in `TEST_STRATEGY.md`.
- The speed collapse after an RTT jump, found here, is fixed in PR #36.
- No field test. G3 and G4 are not approved.

## M5 Part B — ADR-0045 (PR #33, merged)

A login takes the route only after its first validated path. The engine
checks a new IP or port with an encrypted eight-byte token and keeps using
the old address while waiting. Both ends now require PATH_VALIDATION.
A copied HELLO can still block a new path. G4 remains closed.

- **Local:** in-memory and loopback tests cover source, token and expiry checks,
  control ordering, loss and retries, and route ownership across login replacement.
- **Simulated:** SIM-005 and SIM-012 start traffic at 250 ms, after the
  scheduler can validate the path. Both use the original 8 ms reorder delay.
  All 19 simulator tests passed with the existing checks.
- **Local:** the pre-review workspace run passed 596 tests. After review,
  all 101 engine tests passed on Windows. Workspace formatting and Clippy
  with warnings denied passed. The full workspace rerun is left to CI.
- **Local review follow-up:** losing the last registered path now gives the
  client three heartbeat intervals to register another. Repeated moves or
  refusals cannot extend the window. Closing or moving the last registered
  path restored upload after a mock server restart. A timely replacement
  kept the session. With automatic reconnect disabled, expiry led to Idle.
- No public server, device changes or field tests.

## M5 Part A — failover pause sweep (PR #32, merged)

When a link is cut, the server marks its path Suspect only 2-3 s later. Packets sent on that path until then are lost, and TCP waits longer before each retry. Two 100-run offset sweeps in the Linux network namespaces (20 cut offsets from 0 to 950 ms, 5 runs each) measured the application pause on one emulated machine (**local**, not field):

- First sweep, GitHub run [52757754943](https://github.com/Twinion16/MultiLink/actions/runs/52757754943) on `57dd9df`: pause min 0.293 s, median 1.108 s, p90 1.926 s, max 3.916 s.
- Re-run after merging `main`, GitHub run [52818275865](https://github.com/Twinion16/MultiLink/actions/runs/52818275865) on `e9937d8` (all 20 jobs passed): pause min 0.264 s, median 0.961 s, p90 1.890 s, max 6.848 s (p95 2.434 s, mean 1.124 s). Cut-to-Suspect was min 2.000 s, median 2.451 s, p90 2.851 s, max 2.951 s; cut-to-Dead median 3.451 s. Two long pauses (6.85 s at offset 400 run 4; 4.97 s at offset 200 run 1) are TCP retry backoff. In their packet captures TCP data stops for 0.29, 0.64, 1.12, 2.18 and 4.58 s in turn, each wait about twice the one before. The last wait even starts after Suspect, on the healthy link, so the pause can go on after MultiLink has moved the traffic. The earlier 6.53 s CI outlier came from an older run without a capture; the same cause there is very likely, not proven.
- Resending the same ciphertext on the other path does not help: the receiver drops it as late.

Before review, PR #32 removes the temporary sweep workflow, the `failover_offset_sweep` test, its capture/timestamp helpers and its `SWEEP_*` diagnostic output. The netns test files are byte-identical to `origin/main`; the original 4 s pause test is unchanged.

The quick-probe experiment that led to PR #34 stays on the temporary `exp/m5-fast-probes` branch (head `ee91ebd`, based on `e9937d8`): after the first unanswered heartbeat on a usable path it sends two extra probes about 100 ms apart, marks the path Suspect about 100 ms after the last one unless a valid PONG cancels the sequence, and grows that wait with measured RTT and jitter; Dead timing is deliberately unchanged. The experiment itself is not merged. Virtual-clock tests (**simulated**) cover probe spacing, PONG cancellation, timer registration, adaptive waiting and unchanged Dead time. The matching 100-run sweep, GitHub run [52838756937](https://github.com/Twinion16/MultiLink/actions/runs/52838756937) on `ee91ebd` (all 20 jobs passed), measured pause min 0.270 s, median 0.867 s, p90 1.262 s, max 1.798 s (mean 0.845 s); cut-to-Suspect min 1.300 s, median 1.751 s, p90 2.201 s, max 2.260 s, a near-constant 0.70 s earlier than the `e9937d8` baseline (one heartbeat interval minus the ~0.3 s quick decision); cut-to-Dead median 3.489 s, unchanged within run-to-run noise.

A 10-minute-per-scenario virtual loss study (**simulated**; before/after RNG streams are not paired) measured false Suspect transitions per minute. At 20% loss, client/server went from 5.40/3.60 to 1.00/0.60 (Dead transitions over 10 minutes: 26/19 to 4/2); at 5% loss the client went 0.90 to 0 and the server 0.50 to 0.10; at 1% loss and on a 300 ms-RTT link with jitter both versions stayed at zero.

## Milestones

**Status after [PR #48](https://github.com/Twinion16/MultiLink/pull/48).** Two of eight milestones have closed. M0 was approved and [M3 passed locally](docs/M3_LOCAL_TEST_REPORT.md). M2 passed all eight engineering checks on [PR #47](https://github.com/Twinion16/MultiLink/pull/47) and awaits owner review and merge. The remaining five require hardware, live Windows, field or release checks.

| Milestone | Status |
|---|---|
| M0 Research and architecture | Done |
| M1 Discovery tool | Code done; two-phone test pending |
| M2 Protocol core and simulator | Technical exit tests passed. Owner review pending under MILESTONES.md §13. |
| M3 Real networking | Linux server merged; tested locally only |
| M4 Wintun, routes, DNS, service | **Awaiting G3.** Windows UDP and Linux TUN passed locally with a fake Windows packet device. Live Wintun, routes, DNS, filters, crash recovery and service permissions still need a Windows VM. |
| M5 Server and phone field tests | **Prepared for G4.** Deployment files and the field plan are ready. Throughput and recovery on a VPS with two independent phones remain unmeasured. |
| M6 Desktop app | **Partially verified.** Discovery, local settings, service controls, events and diagnostics are wired. Verify live connection controls, metrics and onboarding after G3 and G4. |
| M7 Installer and release | **Pending G5.** Release hardening, installer and uninstall checks, signing and release review remain. |

## Pull requests

| PR | Contents | Status |
|---|---|---|
| #1 | Backend engine | Merged |
| #2 | Desktop UI | Merged |
| #3 | UI polish | Merged |
| #4 | This file | Merged |
| #5 | BE-1 speed estimate | Merged |
| #6 | UI-1 desktop CI | Merged |
| #7 | BE-2 path setup | Merged |
| #8 | BE-3 path lifecycle | Merged |
| #9 | BE-4 sessions | Merged |
| #10 | UI-2 connection safety | Merged |
| #13 | UI-3 data and settings | Merged |
| #14 | UI-4 accessibility and permissions | Merged |
| #11 | BE-5 addresses and MTU | Merged |
| #12 | BE-6 UDP and tuning | Merged |
| #15 | BE-7 client recovery | Merged |
| #16 | UI-5 saved theme | Merged |
| #17 | Project status | Merged |
| #18 | M4 Windows, first part | Merged |
| #23 | M4 Windows client | Merged |
| #19 | M3 Linux server | Merged |
| #20 | M4 one shared device interface | Merged |
| #21 | M4 fixes from the Wintun review | Merged |
| #26 | Cleanup: keys in error messages, returning socket errors | Merged |
| #22 | M4 repeated check before loading Wintun | Merged |
| #24 | M4 journal and reading Windows settings | Merged |
| #25 | M4 changing Windows settings | Merged. The fixes for W3 and W4 still need a check |
| #27 | M4 background service and its commands | Merged |
| #28 | M4 G3 test program and test plan | Merged |
| #29 | M4 fix: a late plan could undo a live connection | Merged |
| #30 | M4 G3 review: guard lab operations and tighten network ownership checks | Merged |
| #31 | M4 G3 lab: require IPv6 settings, guard VM operations and document refusal recovery | Merged |
| #32 | M5 failover pause measurements | Merged |
| #33 | M5 check of a new path address (ADR-0045) | Merged |
| #34 | M5 quick probes for a silent path (ADR-0057) | Merged |
| #35 | M5 server deployment files, server guide and G4 test plan | Merged |
| #36 | M5 a link keeps its speed when its delay jumps (ADR-0058) | Merged |
| #37 | M6 read-only discovery, diagnostics and probes | Merged |
| #38 | M6 service control, events and simulation | Merged |
| #39 | M6 preferences, local analytics and redacted diagnostics export | Merged |
| #40 | M4 Windows journal publication fix | Merged |
| #41 | M2 six protocol smoke targets and CI | Merged |
| #42 | Refresh desktop capabilities when the service changes | Merged |
| #43 | Drain UDP before timers and test server integration | Merged |
| #44 | Windows client to Linux server over WSL2 | Merged |
| #45 | Desktop navigation, charts and screen layout | Merged |
| #46 | Recheck client adapter identity and clear stale desktop metrics | Merged |
| #47 | M2 wire examples, multipath outages and eight 60-second smoke runs | Open. Checks passed, awaiting review |
| #48 | README refresh | Merged |
| #49 | Reduce transport and UDP allocations and simplify diagnostic redaction | Open. See PR checks |

## Backend bugs

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| B1 | Critical | After a link fails, the other link stays at its old speed | BE-1 (PR #5) | Merged (simulated) |
| B2 | High | Client keeps sending on a path the server refused | BE-2 (PR #7) | Merged (simulated) |
| B3 | High | PATH_CLOSE does not close the path | BE-3 (PR #8) | Merged (simulated) |
| B4 | High | A late PATH_HELLO moves a path back to an old address | BE-3 (PR #8) | Merged (simulated) |
| B4b | High | A copied HELLO can stall a new path | ADR-0045 now protects the active address. A first-arriving copy can occupy the candidate for 5 s. Review before any public server. | Review |
| B5 | High | No return routing or source-address check | BE-5 (PR #11) | Merged (local test) |
| B6 | Medium | Per-path MTU is stored but not used | BE-5 (PR #11) | Merged (simulated) |
| B7 | High | Session limits can be defeated | BE-4 (PR #9) | Merged (simulated) |
| B9 | High | An oversized packet silently ends the client's session | BE-4 (PR #9) | Merged (local test) |
| B8 | Medium | Statistics are credited to the wrong path | BE-3 (PR #8) | Merged (simulated) |
| B10 | High | A server with a smaller MTU than the client refuses every path | BE-5 (PR #11) | Merged (simulated) |
| B11 | High | One failed socket or vanished client stops all UDP traffic | BE-6 (PR #12) | Merged (local test) |
| B12 | Medium | Datagrams above the read limit are thrown away | BE-6 (PR #12) | Merged (local test) |
| B13 | Medium | Lagging paths lose packets, and waits add up under loss | BE-6 (PR #12) | Merged (simulated) |
| B14 | High | A forged login reply ends the client's login | BE-7 (PR #15) | Merged (local test) |
| B15 | Low | An internal error during a login leaves the client idle | BE-7 (PR #15) | Merged (local test) |
| B16 | Medium | The next timer ignores packets that wait for link capacity | BE-7 (PR #15) | Merged (simulated) |
| B17 | Critical | One TCP connection over links with different delays gets about 0.5 Mbps | M3 (PR #19) | Merged (local test) |
| B18 | High | A link's speed estimate stays too high under TCP, and collapses when the delay rises during light traffic | M3 (PR #19) | Merged (local test) |
| B19 | Medium | A key pasted into the wrong place of a configuration file is shown in the error message of the client or server | PR #26 | Merged (local test) |
| B20 | Low | After a path has recovered, the same socket error is not logged and the networks are not checked soon | PR #26 | Merged (local test) |

Known limits, not fixed:

- With 20% loss on both links the sender slows down to about 3 of 20 Mbps (simulated).
- The caller must pass wall-clock time to both engines, because logins compare it (limit 120 s).

## Findings of the second Wintun review

Sol reviewed the code at `74cef8b`. Sol did not write the changes of PR #21. (Sol wrote the first version in PR #18, which another reviewer checked.) All 10 declarations match `wintun.h` 0.14.1, and there are no problems with unloading, teardown, released packets or revocation. Two findings must be closed before G3:

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| W1 | Medium (Sol: High) | A matching adapter GUID or driver folder name is accepted as ours without proof | PR #24: only our record in a protected journal proves ownership. It is an intent before creation, so a crash in between is recognised too | Merged (simulated). The review of PR #24 found no blocker. Open until Sol has checked it again |
| W2 | Medium | Another program can add an adapter or driver between the check and the creation | PR #22: the check runs again right before loading and right before creating | Merged (simulated). Nobody recorded an independent check of PR #22 yet, so it is still open for G3 |

## Findings about the code that changes Windows settings

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| W3 | High | If our adapter disappears while connected, cleanup can never remove the filters. IPv6 and DNS stay blocked until the process ends. Found by the review of PR #25 | PR #25: the process remembers its own filters and removes them without the adapter | Merged (simulated), open until someone else checks it |
| W4 | Medium | After a server change, an adapter of the user disappears, for example a phone is unplugged. Cleanup cannot put back the old server route on it and fails every time. A new connection is refused until the adapter is back or the process restarts. The filters are removed, so the normal connections work | PR #25: this route is skipped, but only if Windows confirms that the adapter is missing (ADR-0054) | Merged (simulated), open until someone else checks it |

## Desktop bugs

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| U1 | High | Switching to Demo hides a tunnel that is still up | UI-2 (PR #10) | Merged (mocked test) |
| U2 | High | Retry connects without a new confirmation | UI-2 (PR #10) | Merged (mocked test) |
| U3 | High | Cancel does not stop a connection in progress | UI-2 (PR #10) | Merged (mocked test) |
| U4 | High | Old data is shown as live | UI-2 (PR #10) | Merged (mocked test) |
| U5 | Medium | An incomplete snapshot blanks the app | UI-3 (PR #13) | Merged (mocked test) |
| U6 | Medium | An older snapshot can replace a newer one | UI-2 (PR #10) | Merged (mocked test) |
| U7 | Medium | Saving settings can undo a path priority | UI-3 (PR #13) | Merged (mocked test) |
| U8 | Medium | Data cap is applied on every keystroke | UI-3 (PR #13) | Merged (mocked test) |
| U9 | Medium | Connect is enabled in the wrong states | UI-2 (PR #10) | Merged (mocked test) |
| U10 | Low | Unsaved or invalid settings are not caught | UI-3 (PR #13) | Merged (mocked test) |
| U11 | Low | The saved theme is ignored at startup | UI-5 (PR #16) | Merged (mocked test) |
| CI | High | GitHub checks do not test the desktop app | UI-1 (PR #6) | Merged (mocked test) |

## Next

1. Review [M2 evidence](TEST_STRATEGY.md#6-fuzzing) in [#47](https://github.com/Twinion16/MultiLink/pull/47). Six targets from #41 are on main. The two additional targets and the longer test budget are in #47.
2. Run the [M1 two-phone discovery checks](docs/M1_PHONE_TEST_PLAN.md). Record whether both adapters work at once and whether their gateways or subnets overlap.
3. Follow the [G3 plan](docs/G3_TEST_PLAN.md). Independently review W1–W4, the Windows API calls and the test harness. Choose a disposable VM and obtain both owners’ written approval. Review and test the service separately.
4. Before [G4](docs/G4_TEST_PLAN.md), review address validation (B4b, ADR-0045) and deployment. Confirm ADR-0058 and resolve ADR-0044, ADR-0046 and ADR-0048 and obtain approval for the VPS and phones. The delay-jump fix merged in #36.
5. Verify the desktop app against the live service and compare its counters with the server during the field test.

## Log

### 2027-01-02

- PRs #43 and #44 merged the UDP timer fix and Windows-to-Linux integration tests. Both manual tests passed locally before #46 changed socket reuse. Rerun them on the updated client before relying on that coverage.
- PRs #45 and #46 refined the desktop UI, cleared stale connection state and caught duplicate paths. PR #48 refreshed the README.
- PR #49 reuses UDP buffers, reduces per-packet allocations and simplifies diagnostic redaction. Performance gains still need measurements.

### 2027-01-01

- M6 runtime capability synchronization (`fix/m6-runtime-capability-sync`, after PR #39 merge `2da2708`): reproduced and fixed live `multilink-desktop.exe` bug where starting or restarting `multilinkd` / `multilinkd simulate` after app launch transitioned `connection.lifecycle` from `unavailable` to `disconnected` while leaving `capabilities.features.tunnel_control` stale at `false` (keeping `Connect Unavailable` disabled); updated `AppStateContext.tsx` to refresh capabilities automatically across availability/staleness transitions and keep `Disconnect` enabled when active-session pipe contact becomes stale (`contactLost`), added Playwright E2E regression test in `desktop.spec.ts`, verified all 5 screens and daemon start/stop/restart lifecycle on standalone release `multilink-desktop.exe` + `multilinkd simulate` (`EXIT_VERIFY=0`, `69/69` Vitest, `59/59` E2E, `2/2` bundle smoke, `1/1` host smoke, `0` console/page errors; author-verified only; G3/G4/G5 remain unapproved).
- M6 pre-merge engineering review & hardening (`feat/m6-settings-diagnostics`, PR #39 draft): fixed diagnostic redaction bypasses in `redact.rs` for escaped-quote JSON error strings (`\"token\":\"...\"`, `\"ssid\":\"...\"`), compound free-text secret/identity assignments (`secret_key=`, `passphrase=`, `psk_material=`, `private_key_file=`, `pnp_instance_id=`), URL query/fragment secrets (`?access_token=...#refresh_token=...`), and `/keys/`/`\keys\` subpaths; fixed CM-014 upload-only path direction semantics on `AnalyticsScreen` and `PathContributionBar` (`Upload (egress) only — per-path RX unavailable`, `UL` rate formatting instead of hiding TX behind `—` or dividing path UL by aggregate DL+UL); exposed `Local Preferences` capability pill on `DiagnosticsScreen`; hardened `tauri.conf.json` CSP (`object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'`), cleaned stale `"until wired"` / `"OpenCode"` user-facing messages across `tauri-ipc.ts`/`registry.ts`/`readonly.rs`/`tauri.conf.json`, and fixed non-Windows conditional imports in `lib.rs`. Re-ran Rust checks (`cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, 32/32 `cargo test --locked`), frontend verification (69/69 Vitest, 58/58 Chromium Playwright E2E, 2/2 CSP smoke), live WebView2 `host.spec.ts`, license/packaging checks, and `multilinkd simulate` pipe verification (`cargo-deny` remains absent locally and verified on CI).
- M6 v0.9 completion & hardening (`feat/m6-settings-diagnostics`, PR #39 draft): locked `ConnectionsScreen` per-path mutation controls (`Use path`, `Backup`, `Priority`) whenever `local_preferences_only === true` (even while `multilinkd` / `multilinkd simulate` is active) with explicit `client.toml` / `CM-013` explanation; added explicit stale-telemetry warning notice on `OverviewScreen`; resolved `"system"` theme dynamically via `prefers-color-scheme` and added `"system"` option to `SettingsScreen`; added clipboard Copy confirmation/error fallback and deferred blob URL revoke on diagnostic bundle export; fixed `readonly.rs` `connect_with`/`disconnect_with` to preserve `analytics_window_seconds`; added `ServiceTracker` `reconnect_attempts` tracking, LUID continuity across brief path unplug (`interface: None`), and collision-free chart keys; strengthened `redact.rs` for raw adapter `luid`/`adapter_luid`, `{GUID}` literals, PnP evidence details, SSIDs, personal names, secret subpaths, and deep adversarial inputs; reconciled `apps/desktop/README.md`, `INTEGRATION_TEST_PLAN.md`, `CONTRACT_MISMATCHES.md`, `docs/UI_BACKEND_CONTRACT.md`, and `MILESTONES.md` §9 honestly without claiming M6 complete (G3/G4 remain unapproved and blocked).
- M6 PR 3 (`feat/m6-settings-diagnostics`, PR #39 draft): synchronized branch with `origin/main` (`6962447`, preserving PR #40 `crates/multilink-windows` journal changes intact), applied review decisions D-01 through D-06 (`CM-013`–`CM-015` preserved, `ml_set_path_preference` remains `NOT_IMPLEMENTED`, unavailable telemetry remains `null`, `server_public_key` remains conservatively redacted), and updated stale PR-1/stub wording in `docs/UI_BACKEND_CONTRACT.md`, `apps/desktop/docs/PACKAGING.md`, `apps/desktop/scripts/check-packaging.ps1`, and `apps/desktop/docs/CONTRACT_MISMATCHES.md`. No `crates/**`, root `Cargo.*`, `.github/**`, or Windows system/G3/G4 state changed.
- M6 PR 3 (`feat/m6-settings-diagnostics`, PR #39 draft): review fixes. Diagnostic redaction no longer crashes on multi-byte text, hides user names with spaces and escaped paths, embedded IPv4/IPv6/MAC addresses and quoted key assignments, while preserving versions, timestamps, latency counts, ports and adapter names. `auto_refresh_discovery` now gates background discovery polling (still loads once when empty, manual refresh always works). `minimize_to_tray` stays saved for compatibility; its switch is disabled and labeled "Not available yet" because no tray exists. Local Rust and Playwright checks pass; no Windows network changes, G3 scripts or G4 tests run.

### 2026-12-31

- M6 PR 3 (`feat/m6-settings-diagnostics`, PR #39 targeting `main` after PR #37 & #38 merged): persisted desktop UI preferences (`theme`, `refresh_interval_ms`, `minimize_to_tray`, `auto_refresh_discovery`) atomically to `%APPDATA%\org.multilink.desktop\preferences.json`, marked server/key/policy/MTU/path settings as unavailable in plain language (`NOT_IMPLEMENTED` on mutation) because `multilink-control` omits config commands, added runtime-only `ServiceTracker` analytics collection (`analytics.samples` empty at startup, preserves selected window, handles resets, inserts `null` gap samples on disconnect/outage), wired redacted diagnostic preview export (`redact.rs`) scrubbing private keys, PSKs, tokens, authorization headers, URL credentials, MACs, IPs, sensitive hostnames, usernames, PnP serials, and malformed errors, added Tauri `nav-guard` preventing external URL navigation, and updated contract, mismatch list (including concrete `RequestV2` DTO proposal in `CM-013`–`CM-015`), test plan, desktop README/usability notes, and labeled screenshots. No Windows routes/drivers modified; real connected tunnel & setup timing wait for G3/G4.
- M6 PR 2 (`feat/m6-service-connection`, stacked on PR #37): wired `multilink-control` named pipe (`Status`, `Plan`, `Connect`, `Disconnect`) with pipe-owner verification, timeout/refusal/disconnect error mapping, 1 Hz push snapshots/lifecycle/log events, counter-delta bitrate calculation (reset-safe, per-path download kept `null`), stale handling on service loss, and explicit `--simulation` mode. Tested against a fake transport and real `multilink_control::pipe::Server` (including `Connected` state), plus live `multilink-desktop.exe --simulation` against `multilinkd simulate` with throwaway keys in `%TEMP%`: loopback server (`127.0.0.1`) passes `multilinkd check` and live `Status` polling while `Plan` returns `InvalidConfig` from `multilink-windows::plan` (rejecting loopback), and RFC 5737 `TEST-NET-1` verifies live `Plan` dry-run dialog rendering and cancellation without sending packets. No Windows drivers or system settings modified.
- M6 PR 1 (`feat/m6-read-only-data`): wired `multilink-core` read-only discovery (`ml_discover_adapters`), environment/network checks (`ml_run_doctor`), user-initiated interface-bound TCP probes (`ml_run_probes`), honest capabilities (`ml_get_capabilities`), and read-only adapter snapshots (`ml_get_snapshot`) off the UI thread in `apps/desktop/src-tauri`, while keeping tunnel controls, settings, and diagnostic export unavailable (`SERVICE_UNAVAILABLE` / `BACKEND_NOT_CONNECTED`). No Windows settings or drivers changed; service pipe connection waits for PR 2.
- M5: PR #36 fixes the speed collapse after an RTT jump (simulated). ADR-0058 is proposed. PR #35 is merged.
- M5: PR #35 adds the deployment files, the server guide and the G4 test plan. The plan starts with a stage that needs no Windows driver. The second stage waits for G3.
- PR #32, PR #33 and PR #34 are merged. Both owners accepted ADR-0057. This does not approve G3 or G4.
- M5 Part A: corrected the sweep attribution. The quoted 0.29/1.11/1.93/3.92 s numbers are from run [52757754943](https://github.com/Twinion16/MultiLink/actions/runs/52757754943) on `57dd9df`; the `e9937d8` re-run [52818275865](https://github.com/Twinion16/MultiLink/actions/runs/52818275865) measured 0.264/0.961/1.890/6.848 s (min/median/p90/max) with cut-to-Suspect median 2.451 s, and the long tail (6.85 s, 4.97 s) did recur. The captures show that it is TCP retry backoff. The original 6.53 s run has no capture, so the same cause there is very likely, not proven. PR #32 is cleaned for review: the sweep workflow, test, helpers and `SWEEP_*` output are removed, the netns test files match `main`, and the original 4 s test is unchanged.
- M5 Part A experiment: `exp/m5-fast-probes` (`ee91ebd`, no PR, not merged) adds two RTT/jitter-adaptive quick probes after the first missed heartbeat. Its sweep run [52838756937](https://github.com/Twinion16/MultiLink/actions/runs/52838756937) gave pause 0.270/0.867/1.262/1.798 s and cut-to-Suspect median 1.751 s (0.70 s earlier), with Dead timing unchanged; in the simulated 10-minute loss study, false Suspects at 20% loss fell from 5.40/3.60 to 1.00/0.60 per minute (client/server). Shipping the probes is a recommendation only; nothing was merged and PR #32 contains no engine change.

### 2026-12-30

- PR #29, PR #30 and PR #31 are merged. G3 is still not approved.
- Both owners accepted ADR-0045, ADR-0052, ADR-0053, ADR-0054, ADR-0055 and ADR-0056. This does not approve G3 or installing the service.
- M4: a review of PR #27 found that two overlapping plan requests could undo the network changes of a connection that had just started. PR #29 fixes it (simulated): the check and the recovery are one step, and nobody can open the journal a second time while a connection uses it.
- M4: PR #27 and PR #28 are merged. G3 is still not approved.
- M4: the test program and the written plan for G3 exist (PR #28, simulated). `docs/G3_TEST_PLAN.md` has 15 steps with their changes, expected results, undo and stop rules. They cover W1 to W4, crashes at every change, restarts, a loss of power, and a network that is switched off but not unplugged. The program refuses to run outside of the approved virtual machine (ADR-0056). G3 is not approved, and no step has been run.
- The simulation found a mistake in the test program before any real run: it opened the locked journal folder twice, so no connection would have worked.
- M4: the background service is written (PR #27, simulated). `multilink status`, `connect` and `disconnect` control it over a named pipe. Administrators and the user who installed MultiLink may do this, and this user may do nothing else (decision of both owners, ADR-0055). After a crash the service undoes the leftovers before it connects again. The part for the Windows service manager is compiled, never run, and nothing installs it.
- M4: a phone that comes back gets its route to the server again, also after a failed server change (simulated). This was the open limit of PR #25.
- Found while writing PR #27 and fixed there: leftovers of an earlier run could block every new connection plan, and a wrong LUID in the configuration could make the client use the tunnel itself as a network.
- M4: PR #25 is merged. W3 and W4 stay open until someone other than the author has checked the fixes. W1 stays open until Sol has checked it again.
- M4: W4 is fixed in PR #25 (simulated, plus a read-only test on Windows). Cleanup no longer fails when a phone was unplugged after a server change. The old route is skipped only if Windows confirms that the adapter is missing. Any other error or an unclear answer keeps the intent. W1 stays open until Sol has checked it again.
- PR #26 is merged. PR #25 now contains `main`.
- M4: the review of PR #25 found W3, which is fixed there (simulated). The simulated Windows now forgets the identity of an adapter that is gone, like the real one, also in the crash tests. A rule without conditions passes a null pointer to Windows. W4 was found on the way.
- M4: PR #25 adds the code that changes Windows network settings (simulated; the Windows calls are compiled, never run). It is off by default. A short list says what it may change, and everything else is refused (ADR-0054). Temporary filters block IPv6 and DNS outside the tunnel. They end with our process, so traffic is unprotected after a crash. The owners accepted this (ADR-0009, ADR-0027).
- Found while writing PR #25 and fixed in PR #24: after a crash, the DNS setting of an adapter that is gone would have blocked every later start.
- M4: PR #24 adds the protected journal, one interface for the simulated and the real network settings, and a reader for the real ones (simulated, plus read-only tests on Windows). After a crash only what the journal proves to be ours is used or removed (ADR-0053). The client says so clearly if another program's Wintun driver is in the way. It cannot change Windows settings: that is PR #25.
- M4: PR #22 and PR #23 are merged.
- M4: a second independent review of the Wintun code found two more problems, W1 and W2. PR #22 fixes W2 (order tested without Wintun). A tiny gap remains, because Windows cannot lock other programs out.
- M4: all 8 findings of the Wintun review are addressed in PR #21, but only compiled and tested without Wintun. The owners decided what happens without revocation data: load and log a warning (ADR-0002).
- M4: the server and the Windows code now share one device interface and one set of rule tests (PR #20). The server also counts damaged packets from the device and goes on.
- M4: the Windows client is written in PR #23 (local, with a fake device and loopback UDP). It keeps its session when a network disappears or changes its address, returns after a server restart, pauses packets while the packet size changes and says goodbye when it stops. ADR-0047 and the DNS decision are accepted (ADR-0052). It still cannot connect a real computer.
- Found while writing PR #23 and fixed in PR #26: a key written into a configuration file by mistake was repeated in error messages, for example as the name of a key file (B19).
- ADR-0049, ADR-0050 and ADR-0051 are accepted by both owners.
- The Wintun code of PR #18 was reviewed by someone who did not write it, as ADR-0002 requires. The declarations match the official ones. There are 8 findings, and one of them blocks G3: [review](https://github.com/Twinion16/MultiLink/pull/18#issuecomment-8202952885).
- M3 finished in PR #19 (local): the Linux server carries one TCP connection over two emulated links of 50 and 20 Mbps at 48 to 60 Mbps, more than the faster link alone can. It survives a cut link and a restart. The tests found B17 and B18. Details: [docs/M3_LOCAL_TEST_REPORT.md](docs/M3_LOCAL_TEST_REPORT.md).
- Linux tests now also run on GitHub, including the tunnel tests.
- Everything merged into `main`. The owners decided that the repository stays public until release.
- Full read-through of the combined code before merging. It found B14 to B16 and U11, fixed in PR #15 and PR #16. The reviewer also wrote the fixes, so a second person should still look at them.
- Trial merge repeated with PR #15 and PR #16: no conflicts. 237 Rust, 66 unit, 53 browser and 2 bundle tests pass, and the simulator passes 92 of 92 checks.
- BE-2 finished in PR #7 (simulated): refused paths carry no data, lost hellos are repeated, a changed address keeps the session, and downloads are no longer capped at 10 Mbps.
- BE-3 finished in PR #8 (simulated): paths can be closed and reopened, late messages cannot move a path, and redundant mode keeps sending copies.
- BE-4 finished in PR #9 (simulated): one session per client key, and one failing session no longer affects others. Every device now needs its own key.
- BE-5 finished in PR #11 (simulated): every client key has one inner address, replies find the right client, and packets fit the smallest path.
- BE-6 finished in PR #12 (simulated, local sockets): one socket error no longer stops the rest. Two 50 Mbps paths with a 150 ms difference deliver 80 of 80 Mbps, up from 57.
- All planned backend fixes are written. UI-3 and UI-4 finished in PR #13 and PR #14 (mocked or local).
- Trial merge of main, BE-1 to BE-6, UI-1 to UI-4 and this file: no conflicts. 232 Rust, 66 unit, 52 browser and 2 bundle tests pass.
- Review measurements repeated on the merged code (simulated): 50+20 Mbps links deliver 66.5 of 68 Mbps, up from 50.2. After one of two links is cut, delivery is back to 2 of 2 Mbps in the fourth second.

### 2026-12-29

- Independent review of PR #1 and PR #2 finished. All reported UI test results were reproduced.
- Fix plan agreed: small PRs on top of PR #1 and PR #3.
- BE-1 finished in PR #5 (simulated): the surviving link now carries at least 1.9 of 2 Mbps, up from 0.79. Known cost: about 6% less throughput in the 5% random loss scenario.
