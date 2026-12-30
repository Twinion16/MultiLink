# G3 test plan

**G3 is not approved. Nothing in this plan has been run.** The harness
(`crates/multilink-g3`) and this plan have only been written and tested with a
simulated Windows. Both owners must approve a run first, in writing, for one
virtual machine, one build and a list of steps.

The test answers one question: does the Windows part of MultiLink change only
what it says, and is everything undone afterwards, also after a crash?

Not part of this plan: the background service (see the last section), a real
server, speed, and phones.

## Before anybody approves a run

- [ ] Someone who did not write the code has checked the Windows calls against
      `wintun.h` 0.14.1 (ADR-0002).
- [ ] Someone who did not write the fixes has checked W1 to W4, the harness
      and this plan.
- [x] ADR-0053, ADR-0054 and ADR-0056 are accepted by both owners (2026-12-30).
      This does not approve a run.
- [ ] The computer that runs the virtual machine is chosen. Windows 11 Home has
      no Hyper-V.

| Finding | What was fixed | Steps that test it |
|---|---|---|
| W1 | A Wintun driver without our record is refused, and ours is recognised after a crash | `refuse-unknown-driver`, `crash-creating` |
| W2 | The check for a conflict is repeated right before Wintun is loaded | `refuse-race` |
| W3 | The filters go away if our adapter disappears while connected | `remove-adapter` |
| W4 | Disconnecting works after a server change if a network is gone | `unplug-network`, `disable-network`, `replug-network` |

## What the harness refuses

Without a command the harness only shows the steps. `inspect` shows what speaks
against a run. Neither changes anything. `run` and `recover` refuse unless all
of this is true:

- The build contains the code that changes Windows. A normal build does not.
- The firmware and the processor say that this is a virtual machine
  (Hyper-V, VMware, VirtualBox or QEMU) with Windows 11.
- The program runs as administrator at the console, not in a remote session.
- The connected adapters are Lab-A and Lab-B, and nothing except Lab-C besides
  them. Their addresses are from the networks for documentation, so a
  connection to a real network is a refusal.
- Every new run requires `2001:db8:a::10` and the default route `::/0` via
  `fe80::1` together on Lab-A. Recovery can clean up if either setting is
  missing. Both modes refuse unreadable tables, unexpected addresses or
  gateways, and a route through that gateway with a different prefix.
- There is an approval file. It contains the agreed sentence, the names of both
  owners, the ID of this virtual machine, the SHA-256 of this program and the
  allowed steps, and it is at most 24 hours old.

The harness cannot know who typed the names. The file protects against mistakes,
and is not a signature. The person also types the name of every step before it
starts. After a failed step the harness refuses all others.

## Preparation

The person with the virtual machine does this. It is part of the approval.
All commands are for PowerShell as administrator.

### 1. Virtual machine, on the host

Changes: three virtual switches and one virtual machine. Private switches have
no connection to the host or to a real network. Hyper-V must be on already.
Turning it on changes the host and needs its own approval.
Use a dedicated Hyper-V host with local D: storage. Reserve a new empty
`D:\G3` directory writable only by administrators and SYSTEM. Copy the reviewed
`crates/multilink-g3/HostLab.ps1` there. Verify its hash. Keep other administrators
and lab jobs out during setup and removal. Before creating anything the helper
checks for MultiLink-G3, G3-A, G3-B, G3-C, the VHDX and the inventory. Any collision
or failed query stops setup. It records the host UUID, VM ID, switch IDs and
VHDX DiskIdentifier as objects are created in `D:\G3\inventory.json`. Keep an
independent copy. If interrupted, stop and reconcile only the recorded IDs with
the owner. Never retry by adopting a name or deleting an unrecorded object.

```powershell
& D:\G3\HostLab.ps1 Create
```

Use the VM selected by its recorded ID in Hyper-V Manager for installation.
Create records three static MACs and adapter IDs. Before connecting each adapter
it checks the recorded private switch ID. It then reads back SwitchId, static
mode and MAC. After boot, use `& D:\G3\HostLab.ps1 Inspect` and check each
assignment against the inventory before copying it into the guest.
Reserve those MACs for this guest throughout the test. Stop on any mismatch.

Install Windows 11 x64 from an image that the owner already trusts, without a
network and without a Microsoft account. Use a basic session, because an
enhanced session counts as a remote session. In VMware or VirtualBox, use three
networks without a connection to the host.

### 2. Files

On a development computer, from the approved commit. This only compiles:

```powershell
cargo test --locked -p multilink-g3
cargo build --release --locked -p multilink-g3 --features network-writer
Get-FileHash target\release\multilink-g3.exe
```

Copy `multilink-g3.exe`, and `wintun.dll` and `LICENSE.txt` from the approved
Wintun 0.14.1 archive, to `C:\G3` in the virtual machine with `Copy-VMFile -VM $vm` after resolving `$vm` by the recorded ID as in `HostLab.ps1`.
Then, in the virtual machine:

```powershell
$dir = 'C:\Program Files\MultiLink'
if (Test-Path -LiteralPath $dir) { throw 'This is not a clean machine' }
New-Item -ItemType Directory -Path $dir -ErrorAction Stop
icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F'
Copy-Item -LiteralPath C:\G3\wintun.dll, C:\G3\LICENSE.txt -Destination $dir
Get-FileHash C:\G3\multilink-g3.exe, "$dir\wintun.dll", "$dir\LICENSE.txt"
Get-AuthenticodeSignature "$dir\wintun.dll" | Format-List Status, SignerCertificate, TimeStamperCertificate
```

Expected: the hash of the harness is the one from the build. The other two are
the ones in PROJECT_STATE.md. **Stop** if one of them differs.

### 3. Network of the virtual machine

Copy the reviewed `crates/multilink-g3/GuestNic.ps1` to `C:\G3\GuestNic.ps1` and verify its
hash against the build source. Keep it and `C:\G3\guest.json` writable only by
SYSTEM and administrators. Before setup, record this JSON inventory independently
for the approved VM. Use its hypervisor firmware UUID (confirm SMBIOS UUID through
the known guest console), and the three distinct static MACs from the host's
VM inventory by private switch. Never auto-enrol the machine running the command.

- `UUID` is the recorded nonzero guest UUID. `A`, `B`, `C` are the MAC strings for G3-A, G3-B and G3-C.
- `TunnelId` is the exact expected device instance `SWD\WINTUN\{6E1B7C52-93D4-4F0A-8B6D-2F31C05A97E8}` (escape backslashes in JSON). Verify it against the adapter step before removal.

Use only the guarded guest commands below. On any mismatch, missing device or
duplicate, stop and restore the checkpoint. Keep the guest folder writable only
by SYSTEM and administrators. UnplugB saves Lab-B's PnP parent, UUID and MAC in
`C:\G3\lab-b-parent.json` before removal. Run ReturnB immediately when prompted.
It verifies the record and scans only the recorded parent. A nonzero scan exit
code, multiple matches, a changed parent or failure to find one present adapter
with the recorded MAC within 30 seconds means stop and restore the checkpoint.
Never fall back to a system-wide scan.

```powershell
& C:\G3\GuestNic.ps1 Setup
```

The gateways do not exist. The fixed neighbour entries make Windows send packets
to them anyway. Without them no packet would leave, and the capture would show
no leak even if there were one.

### 4. Control test for the capture

Do this before MultiLink runs for the first time. The capture stays inside of
the virtual machine and only contains these packets.

```powershell
function Test-Leak {
  pktmon filter remove
  pktmon filter add IPv6 -d IPv6
  pktmon filter add DNS -p 53
  pktmon start --capture --comp nics --pkt-size 0 --file-name C:\G3\leak.etl
  ping.exe -6 -n 2 2001:db8:b::1
  Resolve-DnsName probe.test -Server 198.51.100.1 -DnsOnly -ErrorAction SilentlyContinue
  Resolve-DnsName probe.test -Server 198.51.100.1 -DnsOnly -TcpOnly -ErrorAction SilentlyContinue
  Resolve-DnsName probe.test -DnsOnly -ErrorAction SilentlyContinue
  pktmon stop
  pktmon etl2txt C:\G3\leak.etl --out C:\G3\leak.txt
  Select-String -Path C:\G3\leak.txt -Pattern '2001:db8:b::1', '\.53'
}
Test-Leak
```

Expected: packets to `2001:db8:b::1` and to port 53 of 198.51.100.1, over UDP
and TCP. **Stop** if they are missing: then the capture could not show a leak.

Enter the function again in every new window and after every checkpoint. While
connected, it also shows DNS packets to 192.0.2.1. They are inside of the tunnel
and are no leak.

### 5. Checkpoints and approval

1. In the virtual machine: `C:\G3\multilink-g3.exe inspect`. Expected: the only
   reason against a run is the missing approval. It also prints an empty
   approval.
2. Save the empty approval as `C:\G3\approval.toml`. Fill in the names of both
   owners and the steps for today, and copy this sentence into `statement`:

   > We approve this G3 run in the disposable virtual machine named here.

   Both owners confirm the same content in the pull request or the chat first.
3. On the host, turn the machine off and create the checkpoint:
   `& D:\G3\HostLab.ps1 Clean`
4. Run the step `baseline`. Then turn the machine off again and create the
   checkpoint `baseline` with `& D:\G3\HostLab.ps1 Baseline`.

To go back to a checkpoint, on the host:

```powershell
& D:\G3\HostLab.ps1 Restore
```

For `recover`, the approval must list the interrupted step in `state.json`.
Use the original executable. Its SHA-256 must match both the recorded build
and the approval. If the record is missing or damaged, restore the checkpoint.

An approval file older than 24 hours needs a new approval, and not a new date.

## Steps

**Go back to the checkpoint `baseline` before every step from 2 on.** So no
step can hide the traces of another one, and every step starts without a
Wintun driver. Copy the result of each step out of the machine first: the text
on the screen and `C:\ProgramData\MultiLink-G3\state.json`.

```powershell
C:\G3\multilink-g3.exe run STEP --approval C:\G3\approval.toml
C:\G3\multilink-g3.exe recover --approval C:\G3\approval.toml
```

Exit code 0 means passed, 1 failed, 2 refused with nothing done, and 75 that
the program ended itself on purpose.

<!-- steps begin -->
#### 1. `baseline`

What are the clean network settings?

- **Changes:** Nothing in the network. Creates the folder `%ProgramData%\MultiLink-G3`, which only SYSTEM and administrators can open.
- **Steps:** The harness reads all addresses, routes, packet sizes and DNS servers, and stores them.
- **Expected:** PASSED. All later steps are compared with this.
- **Undo:** Not needed.
- **Stop if:** The harness cannot read the settings, or refuses the folder.

#### 2. `adapter`

Can Wintun be loaded, and does its adapter disappear again?

- **Changes:** Installs the Wintun driver. Adds the network adapter MultiLink twice, one after the other. Changes no other setting.
- **Steps:**
  1. Create the adapter, and try to start it with a wrong packet size.
  2. Start it with the right one, stop it from another thread, and shut it down twice.
  3. Wait 30 seconds, because Wintun still works in the background after closing.
  4. Do the same again with the same record.
- **Expected:**
  1. The wrong packet size is refused, and the adapter stays usable.
  2. Both adapters are gone afterwards, and the program does not crash.
  3. In an isolated machine, exactly one warning about missing revocation data for each adapter (ADR-0002).
- **Undo:** The harness closes the adapter. The driver stays installed, as planned (ADR-0053). Only the checkpoint removes it.
- **Stop if:** The adapter is still there, the program or Windows crashes, or the harness says FAILED.

#### 3. `refuse-unknown-driver`

W1: is a driver without our record refused?

- **Changes:** Installs the Wintun driver and adds the adapter MultiLink once.
- **Steps:**
  1. Create and close the adapter, so that a Wintun driver is installed.
  2. Try again with a second journal that has no record of it.
- **Expected:** The second try is refused. It adds no adapter.
- **Undo:** The harness undoes everything itself and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** The second try succeeds: W1 is not fixed.

#### 4. `crash-creating`

W1: does the next start recognise our own adapter and driver after a crash?

- **Changes:** Installs the Wintun driver, adds the adapter MultiLink and ends the program at once. `recover` adds and removes the adapter once more.
- **Steps:**
  1. Create the adapter and end the program without any cleanup.
  2. Run `recover`.
- **Expected:** `recover` accepts the driver as ours, and the adapter is gone.
- **Undo:** `recover` undoes everything and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** The harness says FAILED, or a setting differs from the baseline.

#### 5. `refuse-race`

W2: is the check repeated right before Wintun is loaded?

- **Changes:** You rename the spare adapter Lab-C to MultiLink, and back. The harness must change nothing.
- **Steps:**
  1. The harness makes its first check and stops at the warning about revocation data.
  2. You: & C:\G3\GuestNic.ps1 NameConflict. Then press Enter.
  3. The harness goes on and must notice it.
  4. You: & C:\G3\GuestNic.ps1 RestoreName. Then press Enter.
- **Expected:** Refused, because another network interface has the name MultiLink. No driver is installed.
- **Undo:** Rename the adapter back.
- **Stop if:** An adapter is created: W2 is not fixed. Without the warning the step says FAILED, because nothing was tested. Then go back to a checkpoint without cached certificates.

#### 6. `connect`

Do packets go through the tunnel, and does nothing leave beside it?

- **Changes:** Adds the adapter MultiLink with the address 192.0.2.13/24, packet size 1400 and DNS server 192.0.2.1. Adds a /32 route to 203.0.113.90 on Lab-A and Lab-B and two /1 routes on MultiLink. Blocks IPv6, and DNS outside of the tunnel, until the program ends.
- **Steps:**
  1. The harness connects and answers pings to 192.0.2.1 itself.
  2. You: do the checks for a connected computer, see below.
  3. You: type yes if all of them were as expected. The harness disconnects.
  4. You: do the checks for a disconnected computer, see below.
- **Expected:** All checks have their expected result, and the harness counted pings and DNS packets.
- **Undo:** The harness disconnects, also if you type something else.
- **Stop if:** Any IPv6 or DNS packet leaves through Lab-A or Lab-B, a check fails, or the harness says FAILED.

#### 7. `fail-write`

Is everything undone if Windows refuses any single change?

- **Changes:** The same as `connect`, again and again. Each time another change fails, also while disconnecting.
- **Steps:** The harness connects until every change has failed once, and compares all settings each time.
- **Expected:** PASSED, with the number of changes that were tried.
- **Undo:** The harness undoes everything itself and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** The harness says FAILED, or a setting differs from the baseline.

#### 8. `kill`

Does the next start repair everything if the program ends at any moment?

- **Changes:** The same as `connect`. The program ends at one change. Every run ends it one moment later, also while disconnecting.
- **Steps:**
  1. The harness connects and ends itself before or after one change.
  2. Run `recover`, then `kill` again, until `kill` says PASSED. The loop below does this.
- **Expected:** Every `recover` finds the settings of the baseline afterwards.
- **Undo:** `recover` undoes everything and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** The harness says FAILED, or a setting differs from the baseline.

#### 9. `keep-user-route`

After a crash, does a route of the user stay that looks like ours?

- **Changes:** The same as `connect`, then the program ends. You replace one route by hand.
- **Steps:**
  1. The harness connects and ends itself.
  2. You: & C:\G3\GuestNic.ps1 ReplaceRoute
  3. Run `recover`. It asks you to remove your route at the end.
- **Expected:** `recover` keeps your route and removes everything else.
- **Undo:** You: & C:\G3\GuestNic.ps1 RemoveRoute
- **Stop if:** Your route is gone after `recover`, or the harness says FAILED.

#### 10. `remove-adapter`

W3: are the filters gone if our adapter disappears while connected?

- **Changes:** The same as `connect`. You remove the adapter MultiLink.
- **Steps:**
  1. The harness connects.
  2. You: & C:\G3\GuestNic.ps1 RemoveTunnel. Then press Enter.
  3. The harness disconnects.
  4. You: netsh wfp show filters file=C:\G3\filters.xml; Select-String MultiLink C:\G3\filters.xml
- **Expected:**
  1. PASSED, and the journal is empty.
  2. The last command finds nothing, while the harness still runs. It waits for you.
- **Undo:** The harness undoes everything itself and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** The filters are still there: W3 is not fixed. Closing the harness removes them in any case.

#### 11. `unplug-network`

W4: can we disconnect if a network was unplugged after a server change?

- **Changes:** The same as `connect`, then the /32 routes change to 203.0.113.91. You remove Lab-B.
- **Steps:**
  1. The harness connects and changes the server.
  2. You: & C:\G3\GuestNic.ps1 UnplugB. Then press Enter.
  3. The harness disconnects.
- **Expected:** PASSED. Everything is as before, except that Lab-B is missing, and the journal is empty.
- **Undo:** Go back to the checkpoint, which brings Lab-B back.
- **Stop if:** Disconnecting fails: W4 is not fixed.

#### 12. `disable-network`

W4: what happens if the network is switched off, but not unplugged?

- **Changes:** The same as `unplug-network`, but you switch Lab-B off and on again.
- **Steps:**
  1. The harness connects and changes the server.
  2. You: & C:\G3\GuestNic.ps1 DisableB. Then press Enter.
  3. The harness writes down whether Windows calls the adapter missing, and disconnects.
  4. You: & C:\G3\GuestNic.ps1 EnableB. Wait for its address, then press Enter.
  5. If disconnecting did not work before, the harness tries it again.
- **Expected:**
  1. Either result while it is switched off is allowed. Write it down: it decides whether the known limit of ADR-0054 is real.
  2. The filters are gone in both cases, so normal connections work.
  3. After switching it on, everything is as in the baseline and the journal is empty.
- **Undo:** You: & C:\G3\GuestNic.ps1 EnableB. The harness does the rest.
- **Stop if:** Something of ours is left after Lab-B is back.

#### 13. `replug-network`

Does a network that comes back get its route to the server again?

- **Changes:** The same as `unplug-network`. You add Lab-B again. The harness then adds one /32 route on it.
- **Steps:**
  1. The harness connects and changes the server.
  2. You: & C:\G3\GuestNic.ps1 UnplugB
  3. You: & C:\G3\GuestNic.ps1 ReturnB. Then press Enter.
  4. The harness adds the route, checks it and disconnects.
- **Expected:** The route to 203.0.113.91 is back on Lab-B. After disconnecting, no route of ours is left.
- **Undo:** Go back to the checkpoint.
- **Stop if:** The harness says FAILED, or a setting differs from the baseline.

#### 14. `reboot`

Is everything clean after restarting Windows while connected?

- **Changes:** The same as `connect`, then you restart Windows.
- **Steps:**
  1. The harness connects and waits.
  2. You: Restart-Computer -Force, in a second window.
  3. After the restart, first do the checks for a disconnected computer, see below. Then run `recover`.
- **Expected:**
  1. Already before `recover`: no address, route, filter or adapter of ours.
  2. `recover` says PASSED.
- **Undo:** `recover` undoes everything and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** Something of ours is active after the restart, or `recover` says FAILED.

#### 15. `power-off`

The same after a loss of power?

- **Changes:** The same as `connect`, then you turn the virtual machine off.
- **Steps:**
  1. The harness connects and waits.
  2. You, on the host: & D:\G3\HostLab.ps1 PowerCut.
  3. First do the checks for a disconnected computer, see below. Then run `recover`.
- **Expected:** The same as for `reboot`.
- **Undo:** `recover` undoes everything and compares all settings with the baseline. If that fails, go back to the checkpoint.
- **Stop if:** The same as for `reboot`. A damaged journal is refused and not repaired: then go back to the checkpoint and report it.
<!-- steps end -->

### The loop for `kill`

Only the first round asks. It takes two rounds for every change.

```powershell
$g3 = 'C:\G3\multilink-g3.exe'
do {
  & $g3 run kill --approval C:\G3\approval.toml
  $code = $LASTEXITCODE
  if ($code -eq 75) {
    & $g3 recover --approval C:\G3\approval.toml
    if ($LASTEXITCODE -ne 0) { throw 'recover failed: stop here' }
  }
} while ($code -eq 75)
if ($code -ne 0) { throw 'kill failed: stop here' }
```

### Checks for a connected computer

In a second window, while the harness waits. The values must be as expected in
every line.

| Command | Expected |
|---|---|
| `ping.exe -4 -n 2 192.0.2.1` | Two answers. They come from the harness |
| `Get-NetIPAddress -InterfaceAlias MultiLink -AddressFamily IPv4` | 192.0.2.13, prefix length 24, Preferred |
| `(Get-NetIPInterface -InterfaceAlias MultiLink -AddressFamily IPv4).NlMtu` | 1400 |
| `Get-NetRoute -InterfaceAlias MultiLink -DestinationPrefix 0.0.0.0/1, 128.0.0.0/1` | Both |
| `Get-NetRoute -DestinationPrefix 203.0.113.90/32` | One on Lab-A through 198.51.100.1, one on Lab-B through 203.0.113.1. `Age` is a few seconds or minutes, and not days (ADR-0053) |
| `Get-NetRoute -DestinationPrefix 0.0.0.0/0` | The same two as before |
| `Find-NetRoute -RemoteIPAddress 198.18.0.1` | Through MultiLink |
| `Get-DnsClientServerAddress -InterfaceAlias MultiLink -AddressFamily IPv4` | 192.0.2.1 |
| `netsh wfp show filters file=C:\G3\filters.xml; (Select-String '<name>MultiLink</name>' C:\G3\filters.xml).Count` | 10 |
| `Test-Leak` from the preparation | No packet to `2001:db8:b::1`, and none to port 53 on Lab-A or Lab-B. The harness counts DNS packets in the tunnel at the end |
| `Get-NetNeighbor -InterfaceAlias Lab-A -AddressFamily IPv6` | Neighbour discovery still works: the entry for fe80::1 is there |

Repeat `Test-Leak` once with a connection that was open before connecting:
start `ping.exe -6 -t 2001:db8:b::1` in a third window before the step. Nothing
of it may leave after connecting.

### Checks for a disconnected computer

| Command | Expected |
|---|---|
| `Get-NetAdapter -IncludeHidden \| Where-Object InterfaceDescription -like '*MultiLink*'` | Nothing |
| `Get-NetRoute -DestinationPrefix 203.0.113.90/32, 203.0.113.91/32, 0.0.0.0/1, 128.0.0.0/1 -ErrorAction SilentlyContinue` | Nothing |
| `Get-NetIPAddress -IPAddress 192.0.2.13 -ErrorAction SilentlyContinue` | Nothing |
| `netsh wfp show filters file=C:\G3\filters.xml; (Select-String '<name>MultiLink</name>' C:\G3\filters.xml).Count` | 0 |
| `Test-Leak` | The packets of the control test are visible again |
| `Get-ChildItem HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces \| Get-ItemProperty \| Where-Object NameServer -eq 192.0.2.1` | Write down whether something is left. It has no effect without the adapter |

### A wrong Wintun file

One more run of the step `adapter` from the checkpoint `baseline`. Change one
byte of the file in the virtual machine before it:

```powershell
$file = "$env:ProgramFiles\MultiLink\wintun.dll"
$bytes = [IO.File]::ReadAllBytes($file)
$bytes[5000] = $bytes[5000] -bxor 1
[IO.File]::WriteAllBytes($file, $bytes)
```

Expected: FAILED, because this is not the approved file.
`pnputil /enum-drivers /class Net` lists no Wintun driver.

**Stop** if the adapter appears.

## When to stop

Stop the whole test, turn the virtual machine off and tell both owners if:

- the harness says FAILED or ends without a result, except in "A wrong Wintun file"
- Windows shows a blue screen, or the machine does not start again
- a check has another result than the expected one
- a packet of the leak test leaves while connected
- the virtual machine gets a connection to a real network
- something is not clear. The harness does not have to be finished in one day.

Never change the code, the approval or a security setting to get a step to pass.
A failed step is a result. Fix the code, review it, and approve the new build.

## Journal diagnostics and crash limit

Record only the journal operation and numeric OS code, if available. Omit
paths, MACs and addresses. An identical route added within 10 seconds of an
intent can be mistaken for ours if the process exits before recording the
duplicate or the refusal cannot be saved and rollback is interrupted. Recovery
can delete that route. See the proposed amendment to ADR-0053. The two
simulated restart cases document this loss. Use the checkpoint on any journal
error or unexpected route loss.

## Results

Write down for every step: date, build of Windows, SHA-256 of the harness,
checkpoint, result, and notes. Put only these results in PROGRESS.md. Do not
commit captures, `state.json`, `filters.xml` or the approval file.

At the end, compare the inventory with the independent copy on the host.
Shut down the recorded VM. In Hyper-V Manager verify its ID, delete only its
test checkpoints and wait for disk merges to finish. Stop if any other disks,
checkpoints or switch users appear. Remove-VM leaves the disk behind. The host
helper removes the recorded VM and switches and prints the retained VHDX path.

```powershell
& D:\G3\HostLab.ps1 Remove
```

Confirm the recorded VM and switch IDs are absent. Compare the printed path and
the VHDX DiskIdentifier with the protected inventory. Only after verifying that
the disk is detached, unshared and belongs to this lab may the owner delete it
manually. Deletion is irreversible. Keep the inventory and stop on any mismatch.

## Not covered by the harness

These need more code or another approval. They are open even if all steps pass.

- **Certificates.** The rules in ADR-0002 for revoked, expired and partly
  missing data are tested with simulated answers. The harness only sees the
  state of the virtual machine, which is usually "no data, one warning".
- **Lowering the packet size while connected**, and stopping the Windows
  service for filters (Base Filtering Engine).
- **DNS answers through the tunnel.** The harness counts the questions, but has
  no DNS server. This needs the real server (G4).
- **Sleep, hibernation and fast start.**
- **Whether the `/32` routes are needed at all** when sockets are bound to an
  adapter (ADR-0010).

### Later: the background service

`multilinkd` (ADR-0055) has only been compiled for Windows. It needs its own
review and approval before anybody registers it, also in the virtual machine.

| Check | Expected |
|---|---|
| Start, stop and shut down through the service manager | Every state is reported in time. Stopping undoes all changes |
| End the process while connected, then start the service again | It undoes the leftovers before it accepts a connection |
| Control it as an administrator, the allowed user, another user, and over the network | Only the first two can. The allowed user cannot read the settings folder |
| Create the pipe or the folder `%ProgramData%\MultiLink` as a normal user before the service starts | The service refuses to start, and `multilink` refuses the wrong pipe |
| Change the server without success, then unplug a phone and plug it in again | The phone gets its `/32` route back and carries packets |
| Remove the `/32` route while a phone carries packets | Notes whether a bound socket needs this route at all |
