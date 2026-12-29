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
| #1 | Backend engine | Draft; receives BE-1 to BE-6 |
| #2 | Desktop UI | Draft; receives PR #3 |
| #3 | UI polish | Draft; receives UI-1 to UI-4 |
| #4 | This file | Draft |
| #5 | BE-1 speed estimate | Draft; merges into #1 |
| #6 | UI-1 desktop CI | Draft; merges into #3 |
| #7 | BE-2 path setup | Draft; stacked on #5 |
| #8 | BE-3 path lifecycle | Draft; stacked on #7 |
| #9 | BE-4 sessions | Draft; stacked on #8 |

## Backend bugs

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| B1 | Critical | After a link fails, the other link stays at its old speed | BE-1 (PR #5) | Fixed, not merged (simulated) |
| B2 | High | Client keeps sending on a path the server refused | BE-2 (PR #7) | Fixed, not merged (simulated) |
| B3 | High | PATH_CLOSE does not close the path | BE-3 (PR #8) | Fixed, not merged (simulated) |
| B4 | High | A late PATH_HELLO moves a path back to an old address | BE-3 (PR #8) | Fixed, not merged (simulated) |
| B4b | High | A relayed PATH_HELLO can redirect a path | Needs a decision on ADR-0045 before any public server | Open |
| B5 | High | No return routing or source-address check | BE-5 | Open |
| B6 | Medium | Per-path MTU is stored but not used | BE-5 | Open |
| B7 | High | Session limits can be defeated | BE-4 (PR #9) | Fixed, not merged (simulated) |
| B9 | High | An oversized packet silently ends the client's session | BE-4 (PR #9) | Fixed, not merged (local test) |
| B8 | Medium | Statistics are credited to the wrong path | BE-3 (PR #8) | Fixed, not merged (simulated) |

## Desktop bugs

| ID | Severity | Problem | Fixed in | Status |
|---|---|---|---|---|
| U1 | High | Switching to Demo hides a tunnel that is still up | UI-2 | Open |
| U2 | High | Retry connects without a new confirmation | UI-2 | Open |
| U3 | High | Cancel does not stop a connection in progress | UI-2 | Open |
| U4 | High | Old data is shown as live | UI-2 | Open |
| U5 | Medium | An incomplete snapshot blanks the app | UI-3 | Open |
| U6 | Medium | An older snapshot can replace a newer one | UI-2 | Open |
| U7 | Medium | Saving settings can undo a path priority | UI-3 | Open |
| U8 | Medium | Data cap is applied on every keystroke | UI-3 | Open |
| U9 | Medium | Connect is enabled in the wrong states | UI-2 | Open |
| U10 | Low | Unsaved or invalid settings are not caught | UI-3 | Open |
| CI | High | GitHub checks do not test the desktop app | UI-1 (PR #6) | In review, not merged |

## Log

### 2026-12-30

- BE-2 finished in PR #7 (simulated): refused paths carry no data, lost hellos are repeated, a changed address keeps the session, and downloads are no longer capped at 10 Mbps.
- BE-3 finished in PR #8 (simulated): paths can be closed and reopened, late messages cannot move a path, and redundant mode keeps sending copies.
- BE-4 finished in PR #9 (simulated): one session per client key, and one failing session no longer affects others. Every device now needs its own key.
- Next: BE-5 (addresses and MTU) and UI-2 (connection safety).

### 2026-12-29

- Independent review of PR #1 and PR #2 finished. All reported UI test results were reproduced.
- Fix plan agreed: small PRs on top of PR #1 and PR #3.
- BE-1 finished in PR #5 (simulated): the surviving link now carries at least 1.9 of 2 Mbps, up from 0.79. Known cost: about 6% less throughput in the 5% random loss scenario.
