# G4 test plan

**G4 is not approved. Nothing in this plan has been run.** No server has been rented, and the commands have not been tried with real phones. Both owners must approve in writing first: the costs, the public server, and which stage may run.

The test answers one question: does MultiLink combine two real phone connections, and does it survive when one of them fails? The answer counts only for the phones, networks and day of the test.

Not part of this plan: other users, a permanent server, the desktop app.

## Two stages

| | Stage A: connection | Stage B: real traffic |
|---|---|---|
| What runs on Windows | `multilinkd simulate`. No adapter, no driver, no administrator, no change in Windows | The real client with the Wintun adapter |
| What it shows | Login, both paths, delay, loss, failover of a path, return after a restart | Speed, pauses in real transfers, DNS, long runs |
| What it cannot show | Speed. No user traffic flows | |
| Needs | G4 | G4, a passed G3 **and** a separate approval for the real laptop. G3 covers only one virtual machine |

**Recommendation:** approve stage A first. It is cheap, changes nothing on the laptop, and finds problems with phone networks early. Stage B is blocked for now, see the next table.

## Must be done first

| | Why | Needed for |
|---|---|---|
| [ ] **Fix the speed collapse.** If the RTT of a single link jumps by 0.4 to 0.8 s, its speed estimate collapses. 0.07 of 1 Mbps arrive (simulated, `TEST_STRATEGY.md`, "Quick probes") | Mobile links do this often. Without the fix the test would measure this known bug and not MultiLink. The fix is a task of its own | Two-phone test, both stages |
| [ ] Decide ADR-0044, ADR-0046 and ADR-0048 | See "Decisions" | A |
| [ ] Someone who did not write the code has checked address validation (ADR-0045) and the deployment files | First time on the public internet | A |
| [ ] Both phones work by USB at the same time, `docs/M1_PHONE_TEST_PLAN.md` | Never tested. Two phones can use the same private network | A |
| [ ] `docs/LINUX_SERVER_GUIDE.md` followed by somebody who did not write it | Milestone M5 asks for it. This happens in step 2 | A |
| [ ] G3 has passed, and W1 to W4 are closed | Stage B loads Wintun and changes routes, DNS and filters | B |
| [ ] A reviewed way to run the real client on the laptop, and to undo everything | Nothing installs the service today, and it has never run | B |

## Decisions for both owners

Each needs a yes or no from both. The recommendations come from the author of this plan and are not decisions.

| # | Decision | Recommendation | Reason |
|---|---|---|---|
| 1 | **ADR-0044**: a speed estimate for each path, separate from the measured delivery rate | **Accept, together with its change in ADR-0050, after the speed collapse is fixed** | It is in use and carried all local results. Going back would bring back B1. The collapse shows that its rules are not finished, so look at it again with the data of this test |
| 2 | **ADR-0046**: one session for each client key | **Accept** | It closes real gaps: a copied login could fill the server. The cost is that every device needs its own key, which is good practice anyway |
| 3 | **ADR-0048**: packets wait at most 200 ms, and the replay window covers 4,096 packets | **Accept, together with its change in ADR-0049** | Two phones can easily be 100 ms apart. The test shows whether 200 ms is enough: see B2 and "Data to record" |
| 4 | A copied `PATH_HELLO` can block a new path for 5 s (B4b, ADR-0045) | **Accept for this test only** | It can disturb, but not read or redirect anything. Decide again before others use a server |
| 5 | Approve G4 for stage A, stage B or both | **Stage A only** | Stage B is not possible yet |
| 6 | Who rents the server, pays and deletes it | **One named owner** | Two people assume that the other one deletes it |
| 7 | Provider and place | **Any provider with billing by the hour, its own firewall and a location near you.** Debian 13, 2 processors, 2 to 4 GB of memory, IPv4 | Distance adds delay to everything. The network of the server has to be faster than both phones together |
| 8 | Highest total cost | **10 euros** | See "Costs" |
| 9 | How long the server exists | **At most 7 days, and switched off when nobody tests** | Less exposure |
| 10 | Mobile data | **4 GB for each phone, or stop** | Check the contract: tethering must be allowed |
| 11 | What is published | **Only the report with rounded numbers.** Raw data stays with the person who tested, for 90 days | The repository is public |

## Costs

An estimate from December 2026. Look at the provider's own price page on the day, because prices changed twice in 2026.

| | Estimate |
|---|---|
| Small server, 2 processors, 4 GB, with IPv4. Example: Hetzner CX23, about 5.99 euros a month or 0.01 euros an hour, without tax. The figures are from [comparison](https://costgoat.com/pricing/hetzner) [pages](https://vpsdex.com/en/activity/hetzner-cloud-pricing-2026/), not from Hetzner | 2 to 7 euros |
| Traffic of the server, about 10 GB | Usually included |
| Mobile data, up to 4 GB for each phone | Depends on the contract. Can be the most expensive part |
| Domain, certificates, software | 0 |

With most providers a server that is switched off costs the same as one that runs. **Only deleting it ends the costs.** An address that is kept can cost extra.

## Equipment

- The Windows 11 laptop and two data cables.
- Phone A and phone B, with **different mobile providers** if possible. One phone may use home Wi-Fi instead of mobile data, but then say so in the report. Two phones in the same cell share its capacity and are not really independent.
- One server, set up with the guide.
- Both phones are charging, not hot, and stay in the same place.

## Step 1: before the day

- [ ] All points in "Must be done first" for this stage are done.
- [ ] The commit is fixed, and the client and the server are built from it.
- [ ] Both owners have approved in writing: stage, cost, dates, person.
- [ ] A spending alert is set at the provider.
- [ ] You know how to delete the server on the provider's website.

## Step 2: the server

Follow `docs/LINUX_SERVER_GUIDE.md` from step 1 to 6. Write down every place where the guide was wrong or unclear. Then check from the **laptop**:

```powershell
Test-NetConnection SERVER -Port 22
Test-NetConnection SERVER -Port 80
```

And on the server:

```sh
sudo ss -lntup
```

**Pass:** port 22 answers and port 80 does not. On its public address the server listens only on UDP 51820 and TCP 22. If anything else is open, stop and delete the server.

Now the reboot, which was never tested. Enable the server, then restart the machine:

```sh
sudo systemctl enable multilink-server
sudo reboot
```

**Pass:** two minutes later `systemctl status multilink-network multilink-server` shows both as `active`, without any action.

## Step 3: the phones

1. Turn on airplane mode on phone A, then only mobile data. Turn Wi-Fi off. Do the same on phone B.
2. Connect both phones by USB and turn on USB tethering on each.
3. Turn off the Wi-Fi of the laptop, so that nothing else carries traffic.
4. Run `multilink discover`. It only reads.

**Pass:** both phones appear as separate adapters, each with its own address and gateway. If both have the **same** private network, write that down, stop, and turn tethering off and on again on one of them.

Write the two adapter names into `client.toml` as `Phone A` and `Phone B`. Set `max_upload_mbps` only if you know it.

## Step 4: how fast each phone is alone

MultiLink does not run. `ADDRESS` is the address of the laptop on that phone. Do this five times, first A, then B, then A again:

```powershell
curl.exe --interface ADDRESS -o NUL -w "%{speed_download} %{time_total}`n" "https://speed.cloudflare.com/__down?bytes=50000000"
fsutil file createnew "$env:TEMP\ml-up.bin" 20000000
curl.exe --interface ADDRESS -o NUL -w "%{speed_upload} %{time_total}`n" --data-binary "@$env:TEMP\ml-up.bin" "https://speed.cloudflare.com/__up"
ping -n 20 -S ADDRESS 1.1.1.1
```

Create the file only once. The speeds are in bytes for each second. Multiply by 8 for bits. The address belongs to Cloudflare, which sees the public address of the phone. If it does not work anymore, use another server for both this step and step B1.

**Pass:** 5 results for each phone. If the results of one phone differ by more than a factor of 3, the network is too restless. Try at another time.

## Stage A: connection

In two PowerShell windows, as a **normal user**:

```powershell
.\multilinkd.exe check client.toml
.\multilinkd.exe simulate client.toml
```

```powershell
.\multilink.exe --simulation connect
```

In a third window, record the state twice a second. This keeps only what the report needs, without any address:

```powershell
$log = "$env:TEMP\multilink-g4-stage-a.csv"
"time,state,path,health,rtt_us,loss_ppm,sent_bytes" | Set-Content $log
while ($true) {
  $s = .\multilink.exe --simulation status --json | ConvertFrom-Json
  foreach ($p in $s.tunnel.paths) {
    "$(Get-Date -Format o),$($s.state),$($p.name),$($p.health),$($p.rtt_us),$($p.loss_ppm),$($p.sent_bytes)" | Add-Content $log
  }
  Start-Sleep -Milliseconds 500
}
```

On the server, save the log at the end:

```sh
journalctl -u multilink-server -o cat --since today > server-log.txt
```

| Test | What to do | Pass | Fail |
|---|---|---|---|
| **A1** Login | Connect. Disconnect. 10 times | 10 of 10 connect within 5 s. Both paths become `ready` | Any login fails twice in a row, or a path never becomes `ready` |
| **A2** Quiet run | Leave it alone for 30 minutes | No new session. Each path is `suspect` or `dead` for less than 1% of the time | The session ends, or the program or server stops |
| **A3** Cut a phone | Turn off mobile data on phone A for 30 s. 10 times. Then the same with phone B | The session stays in 20 of 20. Out of use at most 3 s after the cut, typically 2 s. Usable again within 15 s after the phone has a connection | The session ends, or a path does not come back |
| **A4** Unplug a phone | Pull the cable of phone A for 30 s. 5 times. Then turn on tethering again if the phone turned it off | Like A3 | Like A3, or the other path stops too |
| **A5** Restart | `sudo systemctl restart multilink-server`. 5 times | Connected again within 5 s, without any action | Longer than 30 s, or an action was needed |
| **A6** Server loss | `sudo reboot`. Once | Connected again within 10 s after the server answers | An action was needed |
| **A7** New address | Airplane mode on phone A for 10 s, so that its public address changes. Turn tethering on again if it went off. 5 times | Same session. The path is usable again within 15 s | The path stays blocked |

For A3 and A4, note the moment of the cut on the clock of the laptop, because the phone's clock differs. The file has a line every half second, so shorter differences mean nothing.

**Decide after stage A.** Stage B follows only if all tests pass and both owners approve it.

## Stage B: real traffic

Only with a passed G3 and a separate approval for this laptop. Close all other programs that use the network. Record the state as in stage A, with `multilink status --json` and another file name.

| Test | What to do | Pass | Explain in the report | Fail |
|---|---|---|---|---|
| **B1** One connection | The two `curl` commands from step 4 without `--interface`. 5 times, **alternating** with step 4 | Median at least 1.2 times the faster phone | 0.9 to 1.2 times | Below 0.9 times |
| **B2** Several connections | Start 4 downloads at the same time. 3 times | Together at least 1.3 times the faster phone | 0.9 to 1.3 times | Below 0.9 times |
| **B3** Cut during a download | Download 50 MB. Turn off mobile data on phone A after 5 s. 10 times, then 10 times phone B | All 20 finish. Median pause at most 2 s, longest at most 5 s | One pause up to 10 s | A download breaks, or the session ends |
| **B4** Delay under load | `ping 1.1.1.1` during a download | Median at most 200 ms above the quiet value | Up to 1 s | More than 1 s for longer than 10 s |
| **B5** Long run | 30 minutes, a download of 25 MB every minute | No new session. The last 5 are at least 70% as fast as the first 5. Client memory at most 200 MB | Slower, but the phones alone are slower as well | It stops, or memory keeps growing |
| **B6** Counters | Compare the bytes of client, server and both phones | Within 10% | Up to 20% | More |
| **B7** Leaks | Look at `https://www.cloudflare.com/cdn-cgi/trace` and an IPv6 test page | The address is the one of the server. No IPv6 | | The address of a phone is visible |
| **B8** Clean up | Disconnect | Routes, DNS and filters are as before. Compare as in the G3 plan | | Any leftover |

For B3, the local limit was a median of 0.92 s and at most 2.08 s, with emulated links. Real phones will be slower.

An average hides pauses. Always give the number of runs, the median, the smallest and the largest value.

## Stop at once if

- the server listens on something else, or somebody else logs in,
- a key appears in a log or on a shared screen,
- a phone gets hot, or the data limit of 4 GB is reached,
- the costs go over the limit,
- the laptop has no internet after disconnecting. Then restart it, and follow the recovery in the G3 plan.

## Data to record

| | |
|---|---|
| Test | Date, time, commit, place as "city" or "village", stage |
| Laptop | Model, Windows version |
| Phones | Model, Android version, mobile provider, 4G or 5G, bars, indoors or outdoors, charging, hot or not |
| Server | Provider, region, size, Linux version |
| For every run | Command, result, what was different |
| From the client | The CSV files |
| From the server | `missing_packets`, `queue_dropped_packets`, and for every path health, RTT, loss and estimated speed from `status.json`, before and after every test |
| For ADR-0044 | Estimated speed of each path next to its speed from step 4 |
| For ADR-0048 | Difference of the RTT of both paths. More than 200 ms means lost packets |
| Data used | Of each phone, from its own settings |

Most of this shows up in FIELD-001 to FIELD-010 of `TEST_STRATEGY.md`: step 4 is 001, B1 is 002, B2 is 003, B3 is 004, B4 is 005, B5 is 006, B6 is 007, A6 is 008, A4 is 009, and the notes about the phones are 010.

Write the report to `docs/M5_FIELD_REPORT.md`. Also report failed tests, and never repeat a test only until it passes.

## Privacy

- Use the phones of the owners only. Nobody else's traffic goes through the server.
- Do not record packets. The tests do not need it.
- Do not write down phone numbers, IMEI, SIM numbers, account names, names of Wi-Fi networks, MAC addresses, exact places or public addresses.
- `server-log.txt` and `status.json` contain public addresses of the phones. Keep them on one computer, not in the repository or a chat. Remove the addresses before showing them to anybody:

  ```sh
  sed -E 's/([0-9]{1,3}\.){3}[0-9]{1,3}/x.x.x.x/g' server-log.txt > server-log-clean.txt
  ```

- Delete the raw files after 90 days, or earlier if the report is accepted.
- The provider of the server can see that it is used and with whom it talks. This is the same with any VPN.

## Shut everything down

On the same day, or at the latest when the time is over:

1. Laptop: disconnect, end `multilinkd simulate` with Ctrl+C, delete `client.key.dpapi`, `psk.dpapi` and `ml-up.bin`. For stage B also check B8.
2. Phones: turn off USB tethering. Turn Wi-Fi on again.
3. Server: copy the logs that you need, then stop it for good:

   ```sh
   sudo systemctl disable --now multilink-server multilink-network
   sudo rm -r /etc/multilink
   ```

4. Website of the provider: **delete** the server, its disks, snapshots, backups, its IPv4 address and the firewall. "Switch off" is not enough.
5. From the laptop, check that `Test-NetConnection SERVER -Port 22` fails.
6. Look at the bill the next day, and again at the end of the month. It must not grow anymore.
7. Write into `PROGRESS.md`: date, stage, result, and "server deleted".

The keys are worthless now. A later test uses new ones.
