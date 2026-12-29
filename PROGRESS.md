# MultiLink progress

One place to see what works, what is broken and what comes next. Update it after every pull request.

Evidence labels: **simulated** (virtual clock), **local** (loopback or mocked), **field** (real separate networks). No field result exists yet.

## Milestones

| Milestone | Status |
|---|---|
| M0 Research and architecture | Done |
| M1 Discovery tool | Code done; two-phone test pending |
| M2 Protocol core and simulator | Code done; fuzz tests pending |
| M3 Real networking | In progress: engine and UDP loopback in PR #1; Linux server not started |
| M4 Wintun, routes, DNS, service | Not started; needs approval gate G3 |
| M5 Server and phone field tests | Not started; needs approval gate G4 |
| M6 Desktop app | In progress: UI in PR #2 and PR #3; not connected to the engine |
| M7 Installer and release | Not started; needs approval gate G5 |

## Pull requests

| PR | Contents | Status |
|---|---|---|
| #1 | Backend engine | Draft; receives BE-1 to BE-7 |
| #2 | Desktop UI | Draft; receives PR #3 |
| #3 | UI polish | Draft; receives UI-1 to UI-5 |
| #4 | This file | Draft |
| #5 | BE-1 speed estimate | Draft; merges into #1 |
| #6 | UI-1 desktop CI | Draft; merges into #3 |
| #7 | BE-2 path setup | Draft; stacked on #5 |
| #8 | BE-3 path lifecycle | Draft; stacked on #7 |
| #9 | BE-4 sessions | Draft; stacked on #8 |
| #10 | UI-2 connection safety | Draft; stacked on #6 |
| #13 | UI-3 data and settings | Draft; stacked on #10 |
| #14 | UI-4 accessibility and permissions | Draft; stacked on #13 |
| #11 | BE-5 addresses and MTU | Draft; stacked on #9 |
| #12 | BE-6 UDP and tuning | Draft; stacked on #11 |
| #15 | BE-7 client recovery | Draft; stacked on #12 |
| #16 | UI-5 saved theme | Draft; stacked on #14 |

## Backend bugs

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| B1 | Critical | After a link fails, the other link stays at its old speed | BE-1 (PR #5) | Fixed, not merged (simulated) |
| B2 | High | Client keeps sending on a path the server refused | BE-2 (PR #7) | Fixed, not merged (simulated) |
| B3 | High | PATH_CLOSE does not close the path | BE-3 (PR #8) | Fixed, not merged (simulated) |
| B4 | High | A late PATH_HELLO moves a path back to an old address | BE-3 (PR #8) | Fixed, not merged (simulated) |
| B4b | High | A relayed PATH_HELLO can redirect a path | Needs a decision on ADR-0045 before any public server | Open |
| B5 | High | No return routing or source-address check | BE-5 (PR #11) | Fixed, not merged (local test) |
| B6 | Medium | Per-path MTU is stored but not used | BE-5 (PR #11) | Fixed, not merged (simulated) |
| B7 | High | Session limits can be defeated | BE-4 (PR #9) | Fixed, not merged (simulated) |
| B9 | High | An oversized packet silently ends the client's session | BE-4 (PR #9) | Fixed, not merged (local test) |
| B8 | Medium | Statistics are credited to the wrong path | BE-3 (PR #8) | Fixed, not merged (simulated) |
| B10 | High | A server with a smaller MTU than the client refuses every path | BE-5 (PR #11) | Fixed, not merged (simulated) |
| B11 | High | One failed socket or vanished client stops all UDP traffic | BE-6 (PR #12) | Fixed, not merged (local test) |
| B12 | Medium | Datagrams above the read limit are thrown away | BE-6 (PR #12) | Fixed, not merged (local test) |
| B13 | Medium | Lagging paths lose packets, and waits add up under loss | BE-6 (PR #12) | Fixed, not merged (simulated) |
| B14 | High | A forged login reply ends the client's login | BE-7 (PR #15) | Fixed, not merged (local test) |
| B15 | Low | An internal error during a login leaves the client idle | BE-7 (PR #15) | Fixed, not merged (local test) |
| B16 | Medium | The next timer ignores packets that wait for link capacity | BE-7 (PR #15) | Fixed, not merged (simulated) |

Known limits, not fixed:

- With 5% loss the typical delay is still about 200 ms (simulated).
- With 20% loss on both links the sender slows down to about 3 of 20 Mbps (simulated).
- The caller must pass wall-clock time to both engines, because logins compare it (limit 120 s).

## Desktop bugs

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| U1 | High | Switching to Demo hides a tunnel that is still up | UI-2 (PR #10) | In review, not merged |
| U2 | High | Retry connects without a new confirmation | UI-2 (PR #10) | In review, not merged |
| U3 | High | Cancel does not stop a connection in progress | UI-2 (PR #10) | In review, not merged |
| U4 | High | Old data is shown as live | UI-2 (PR #10) | In review, not merged |
| U5 | Medium | An incomplete snapshot blanks the app | UI-3 (PR #13) | In review, not merged |
| U6 | Medium | An older snapshot can replace a newer one | UI-2 (PR #10) | In review, not merged |
| U7 | Medium | Saving settings can undo a path priority | UI-3 (PR #13) | In review, not merged |
| U8 | Medium | Data cap is applied on every keystroke | UI-3 (PR #13) | In review, not merged |
| U9 | Medium | Connect is enabled in the wrong states | UI-2 (PR #10) | In review, not merged |
| U10 | Low | Unsaved or invalid settings are not caught | UI-3 (PR #13) | In review, not merged |
| U11 | Low | The saved theme is ignored at startup | UI-5 (PR #16) | In review, not merged |
| CI | High | GitHub checks do not test the desktop app | UI-1 (PR #6) | In review, not merged |

## Log

### 2026-12-30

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
