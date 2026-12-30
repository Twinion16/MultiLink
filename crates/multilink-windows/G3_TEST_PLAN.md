# G3 owner review for the Windows packet layer

**G3 is closed.** Before any G3 run, a reviewer independent of the
bindings author must check the FFI/ABI against the official Wintun 0.14.1
`wintun.h` and record the result as required by [ADR-0002](../../DECISIONS.md#adr-0002--wintun-layer-3-adapter).
Both owners accepted direct bindings. The first review found a problem that
blocks G3. Its fix changed the bindings, so the review must be repeated by
someone who did not write the fix.

**Blocked.** The manual adapter harness does not exist yet, and the network
writer (`native::Writer`) has only been compiled. These are future experiments. They require separate review
of the actual harness, executor, checkpoint, and owner-approved commands.
Compilation and synthetic trust decisions are the only current DLL evidence.

**Pending explicit approval.** Use a spare Windows 11 x64 VM with a local
console, a clean powered-off checkpoint and two isolated virtual switches.
Detach production NICs. Expect a possible driver install, temporary loss of
connectivity, disabled outbound IPv6 during the policy test, DNS exposure if
policy fails, and a possible driver crash. No service, startup task or public
endpoint is part of this test. Do not use a remote-only session.

## Safe preparation, standard user

Run these from the worktree root. The example uses documentation addresses.
It prints the simulated snapshot delta and its inverse.

```powershell
cargo run -p multilink-windows --example preview --locked
cargo test -p multilink-windows --locked
cargo build -p multilink-windows --features network-writer --locked
```

Only the last command compiles the optional wrapper and the network writer. The build has no
installer or runtime entrypoint. On Linux use
`cargo +stable test --locked -p multilink-windows` from the workspace root
with a current Linux toolchain. The test sockets use loopback.

## Cache-only trust matrix for a future approved harness

Run this before permitting any adapter call. Start from a clean offline VM
checkpoint with isolated switches and a local console. Use the fixed path
and approved image from the staging plan below. Hold the network disconnected
for every verification. Do not clear the host's certificate cache, disable
revocation, install a test root or allow a network fallback. The expected
results follow the trust policy in ADR-0002. A clean VM can
already have cached material, so establish cache state independently for
the exact execution identity and Windows build. Keep results local.

The harness must expose a verification-only entry with a recording loader
and counters for module loads, adapter calls and network writes. Record the
WinVerifyTrust result, close result, signer type, failing chain index,
revocation result and cache condition. State close must run on failure too.
The expected load, adapter and network write counts in this matrix are zero.

| Checkpoint | Required result |
| --- | --- |
| Clean OS without a trusted root or available intermediate | Deny. Record the actual chain or trust error. |
| Trusted chain with no cached revocation evidence, online-capable but isolated | Allow with exactly one warning. |
| Offline with missing, expired or partial evidence for either the code signer or timestamp authority | Allow with a warning. Record the actual status. Deny if it is anything other than missing or offline data. |
| Missing evidence for one certificate and a revoked other one | Deny. |
| Offline with a revoked certificate in either chain | Deny. Verify with synthetic provider evidence if an approved revoked fixture is unavailable. |
| Offline with a valid timestamp, trusted root, complete cached current evidence and the pinned file | Allow without a warning. |

From the clean checkpoint repeat on each supported VM build. The actual
Windows error can vary with the chain, local policy, timestamp and cache.
Record it rather than assuming a specific HRESULT. Explicitly check that
the cache did not fetch data and the driver inventory matches baseline.
If the timestamp chain is missing or the trust provider cannot supply
details, stop before load.
Record the compatibility failure for the owners. Never retry with weaker
flags. Revert the VM to its clean checkpoint after each case.

See Microsoft's [WinVerifyTrust](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust),
[trust flags](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/ns-wintrust-wintrust_data)
and [CertVerifyRevocation](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-certverifyrevocation).

## Proposed adapter-only experiment after separate approval

1. Record the reviewed commit, VM build, checkpoint, privileges, test
   window and the owner's written approval. Use a clean local VM with no
   existing MultiLink adapter, install folder, Wintun driver or active VPN.
   Abort on any conflict. The configured client must equal its server
   assignment (ADR-0047, proposed). Use only synthetic data.
2. In the VM only, have the owner stage the original signed 0.14.1 amd64
   image and LICENSE.txt from an independently approved official archive
   under C:\G3\media. Re-verify the archive, image and license against
   PROJECT_STATE.md M0. Stop on any mismatch, missing timestamp, untrusted
   chain or writable parent. Never weaken trust policy to get a pass.
   Keep all snapshots and outputs local. Run this read-only preflight.

```powershell
$ErrorActionPreference = 'Stop'
$source = 'C:\G3\media\wintun.dll'
Get-FileHash -Algorithm SHA256 -LiteralPath $source
Get-FileHash -Algorithm SHA256 -LiteralPath C:\G3\media\LICENSE.txt
Get-AuthenticodeSignature -LiteralPath $source | Select-Object Status,SignerCertificate,TimeStamperCertificate
Get-NetAdapter -IncludeHidden | Where-Object Name -eq MultiLink
Get-NetRoute -AddressFamily IPv4 | Select-Object InterfaceIndex,DestinationPrefix,NextHop,RouteMetric
Get-NetIPInterface | Select-Object InterfaceIndex,AddressFamily,NlMtu,InterfaceMetric
Get-DnsClientServerAddress
Get-NetFirewallProfile | Select-Object Name,Enabled
Get-NetFirewallRule -Name MultiLink-G3-VM -ErrorAction SilentlyContinue
pnputil /enum-drivers /class Net
```

3. A future reviewed manual harness must print and journal the intent
   before any driver operation. It must be separate from automated tests.
   G3 must cover that exact harness build. Under a local administrator
   account, stage only the approved files into a fresh ACL-protected path.

```powershell
$dir = 'C:\Program Files\MultiLink'
if (Test-Path -LiteralPath $dir) { throw 'Existing installation' }
New-Item -ItemType Directory -Path $dir -ErrorAction Stop
icacls $dir /inheritance:r /grant:r '*S-1-5-18:(OI)(CI)F' '*S-1-5-32-544:(OI)(CI)F'
if ($LASTEXITCODE -ne 0) { throw 'ACL setup failed' }
Copy-Item -LiteralPath $source -Destination $dir
Copy-Item -LiteralPath C:\G3\media\LICENSE.txt -Destination $dir
Get-FileHash -Algorithm SHA256 -LiteralPath "$dir\wintun.dll"
Get-AuthenticodeSignature -LiteralPath "$dir\wintun.dll"
```

4. The exact Rust entry is `Prepared::create_after_g3_approval(guid,
   journal, warn)` using a new nonzero test GUID, a new `PrivateFolder` for
   the journal, and a `warn` that prints. It stores its intent before it
   loads the image. It first refuses if another interface has the name or
   GUID, or if a Wintun adapter or driver exists without our record. Check each refusal in a separate lab
   run, and that nothing was loaded or changed. It then verifies the
   locked file's length, SHA-256 and WinVerifyTrust status before
   LoadLibraryExW, resolves the documented API, calls WintunCreateAdapter
   with name and type MultiLink and reads WintunGetAdapterLUID. Check that
   the GUID and LUID match the new interface. Confirm a changed byte and
   an untrusted signature each prevent loading in separate lab runs.
   Do not tamper with an installed production image.
5. First exercise only adapter lifetime. Read the actual IPv4 MTU via
   GetIpInterfaceEntry. Call Prepared::start with that value, then wait for
   a shutdown request from another thread. Check two consecutive shutdowns
   and Drop. The expected order is WintunEndSession, WintunCloseAdapter,
   then a check that the interface is gone. The DLL must stay loaded until
   the process ends: Wintun still runs a cleanup routine after the close.
   Keep the process alive for 30 seconds after closing and confirm that it
   does not crash. Verify removal with the preflight commands. Create the adapter
   again in the same checkpoint with the same journal. Record how long after
   the intent the driver folder appeared: ADR-0053 allows 120 s. End the
   process between driver installation and the finished record, and check
   that the next start works. Delete `adapter.record` and check that the next
   start is refused. Check that a wrong MTU returns
   the adapter with its settings intact. Repeat with
   forced process exit and a cold VM reboot. Stop if the adapter survives.
   Revert to the checkpoint between independent experiments.

## Subsequent network experiment requiring a separate reviewed backend

The commands below describe a future isolated experiment and what the writer
is meant to do. There is no privileged apply CLI in this crate. Require a
reviewed `native::Writer`, protected journal,
startup recovery, tested out-of-band rollback and a working local peer
before capturing any traffic. Running individual commands alone bypasses
the journal. Require a fresh topological snapshot, matching action and undo
preview, and explicit IPv6 consent. Use a single instance, pause forwarding,
and record intent before every mutation. Administrator rights are required.

Use two lab NIC aliases Lab-A and Lab-B with gateways 198.51.100.1 and
203.0.113.1. Provide a lab-only server at 203.0.113.90, tunnel resolver
192.0.2.1 and client assignment 192.0.2.13/24. The peer on Lab-B must
actually be reachable via that router. Abort if any address, route, DNS
policy or rule conflicts. Confirm IPv4 DNS is automatic on the fresh
adapter and save the original MTU. Each step needs readback before the next.

```powershell
$t = (Get-NetAdapter -Name MultiLink).ifIndex
$a = (Get-NetAdapter -Name Lab-A).ifIndex
$b = (Get-NetAdapter -Name Lab-B).ifIndex
$old = (Get-NetIPInterface -InterfaceIndex $t -AddressFamily IPv4).NlMtu
New-NetIPAddress -InterfaceIndex $t -IPAddress 192.0.2.13 -PrefixLength 24 -PolicyStore ActiveStore
Get-NetIPAddress -InterfaceIndex $t -IPAddress 192.0.2.13 -AddressState Preferred
Set-NetIPInterface -InterfaceIndex $t -AddressFamily IPv4 -NlMtuBytes 1400 -PolicyStore ActiveStore
New-NetRoute -DestinationPrefix 203.0.113.90/32 -InterfaceIndex $a -NextHop 198.51.100.1 -RouteMetric 1 -PolicyStore ActiveStore
New-NetRoute -DestinationPrefix 203.0.113.90/32 -InterfaceIndex $b -NextHop 203.0.113.1 -RouteMetric 1 -PolicyStore ActiveStore
New-NetFirewallRule -Name MultiLink-G3-VM -DisplayName MultiLink-G3-VM -PolicyStore PersistentStore -Direction Outbound -Action Block -RemoteAddress '::/0'
Get-DnsClientServerAddress -InterfaceIndex $t -AddressFamily IPv4 | Set-DnsClientServerAddress -ServerAddresses 192.0.2.1
New-NetRoute -DestinationPrefix 0.0.0.0/1 -InterfaceIndex $t -NextHop 0.0.0.0 -RouteMetric 1 -PolicyStore ActiveStore
New-NetRoute -DestinationPrefix 128.0.0.0/1 -InterfaceIndex $t -NextHop 0.0.0.0 -RouteMetric 1 -PolicyStore ActiveStore
```

The firewall rule is only a manual substitute. It is persistent: it
survives process exit and reboot until removed. Include this effect in
the separate approval. Verify the rule is effective in ActiveStore
before DNS or capture changes. Abort on conflicting Group Policy.
The writer uses temporary filters instead, see the next section.
New-NetIPAddress can disable DHCP, so require DHCP already disabled on
the fresh virtual interface. Wait for Preferred before proceeding.
Preserve both existing default
routes. Verify each server /32 with the corresponding bound UDP socket,
then start packet I/O with the read-back MTU. During a server change,
install and verify new /32 routes before retiring owned old entries. Pause,
lower the MTU to 1200 with the same Set-NetIPInterface command, read back,
reconcile the client, then resume and check oversized queued packets drop.
Fail each write and rollback and stop the harness between each pair of
steps in separate checkpoint runs. Reconcile twice before reconnecting.
Recreate an identical host route and change a DNS value manually after a
crash. Recovery must preserve both. A backend without ownership evidence
must report a conflict and leave ambiguous entries alone.

### Checks for the network writer

Run these with the harness instead of the commands above, each from the clean
checkpoint. They cover what compiling and simulated tests cannot show.

| Check | Required result |
| --- | --- |
| Read back every value after each write | Equal to the plan. The address is usable at once |
| `Age` of a new route, right away and after 60 s | Created at most 10 s after the intent (ADR-0053) |
| `netsh wfp show filters` while connected | 10 filters named MultiLink, or 6 with `DnsPolicy::System`, in one sublayer |
| Capture on both switches: IPv6 to a public address, DNS to the router over UDP and TCP | Nothing leaves. Also for connections that were open before connecting |
| Capture: neighbour discovery and DHCPv6 | Still work, and IPv6 works again after disconnecting |
| DNS server of the configuration, through our adapter | Answers |
| End the process with Task Manager, and stop the Base Filtering Engine service in a separate run if Windows allows it | The filters are gone. Traffic is unprotected (ADR-0027). The next start recovers |
| Remove our adapter while connected, then disconnect | The filters are gone, IPv6 and DNS work again, and the journal is empty |
| Change the server, remove one of the two user adapters, then disconnect. Repeat with the adapter switched off in Windows, and with the adapter back before disconnecting | Removed: disconnecting works and the journal is empty (ADR-0054). Switched off: record what `GetIfEntry2` and the IPv4 interface table report. Back: no route of ours is left |
| Fail each write and end the process between each pair of steps | The next start removes only our leftovers |
| Same `/32` route or a DNS value set by hand after a crash | Preserved |
| Restart Windows while connected | No address, route or filter of ours is left |
| Registry below `Tcpip\Parameters\Interfaces` after the adapter is closed | Record whether our DNS value stays, and that a new adapter with the same GUID starts with automatic DNS |

### Checks for the service

The service (`multilinkd`, ADR-0055) has only been compiled for Windows. It
needs its own review and approval before anybody registers it, also in a VM.

| Check | Expected |
|---|---|
| Start, stop and shut down through the service manager | Every state is reported in time. Stopping undoes all changes |
| End the process while connected, then start the service again | It undoes the leftovers before it accepts a connection |
| Control it as an administrator, the allowed user, another user, and over the network | Only the first two can. The allowed user cannot read the settings folder |
| Create the pipe or the folder `%ProgramData%\MultiLink` as a normal user before the service starts | The service refuses to start, and `multilink` refuses the wrong pipe |
| Change the server without success, then unplug a phone and plug it in again | The phone gets its `/32` route back and carries packets |
| Remove the `/32` route while a phone carries packets | Notes whether a bound socket needs this route at all |

### Verification and teardown

Use the VM console. Keep inspection results ephemeral. Test captures at
the two isolated virtual switches with synthetic queries only. Verify
IPv4 transfer, bidirectional ring I/O, partially drained ring readiness,
UDP activity during idle waits, IPv6 blocking and actual DNS destinations.
Interface DNS preference alone does not guarantee isolation. Treat evidence
of bypass as a failed leak test.

```powershell
Get-NetRoute -AddressFamily IPv4 -DestinationPrefix 0.0.0.0/0
Get-NetRoute -DestinationPrefix 203.0.113.90/32
Find-NetRoute -RemoteIPAddress 198.51.100.99
Find-NetRoute -RemoteIPAddress 203.0.113.90
Get-NetIPInterface -InterfaceIndex $t -AddressFamily IPv4
Get-DnsClientServerAddress -InterfaceIndex $t
Get-NetFirewallRule -PolicyStore ActiveStore -Name MultiLink-G3-VM
Resolve-DnsName probe.test -Type A -DnsOnly
ping.exe -4 -n 2 192.0.2.1
```

Quiesce forwarding. Undo in reverse only when the exact journal generation,
interface GUID, prefix, gateway, metric and current value still match.
These are the inverse operations for the fresh fixture above. Skip entries
already absent or changed by another owner. If an undo fails, retain its
intent and retry before reconnecting. Never reset a physical interface.

```powershell
Remove-NetRoute -InterfaceIndex $t -DestinationPrefix 128.0.0.0/1 -NextHop 0.0.0.0 -PolicyStore ActiveStore -Confirm:$false
Remove-NetRoute -InterfaceIndex $t -DestinationPrefix 0.0.0.0/1 -NextHop 0.0.0.0 -PolicyStore ActiveStore -Confirm:$false
Get-DnsClientServerAddress -InterfaceIndex $t -AddressFamily IPv4 | Set-DnsClientServerAddress -ResetServerAddresses
Remove-NetFirewallRule -Name MultiLink-G3-VM -PolicyStore PersistentStore
Remove-NetRoute -InterfaceIndex $b -DestinationPrefix 203.0.113.90/32 -NextHop 203.0.113.1 -PolicyStore ActiveStore -Confirm:$false
Remove-NetRoute -InterfaceIndex $a -DestinationPrefix 203.0.113.90/32 -NextHop 198.51.100.1 -PolicyStore ActiveStore -Confirm:$false
Set-NetIPInterface -InterfaceIndex $t -AddressFamily IPv4 -NlMtuBytes $old -PolicyStore ActiveStore
Remove-NetIPAddress -InterfaceIndex $t -IPAddress 192.0.2.13 -PolicyStore ActiveStore -Confirm:$false
```

End the session and close the adapter last. Repeat preflight and compare
with baseline, including drivers, routes, DNS, metrics, IPv6 reachability
and firewall state. No reboot is planned for normal shutdown. Treat a
required reboot, stale driver, or divergence as a failed run. Restore the
clean checkpoint from the hypervisor console after every experiment,
including on loss of connectivity. Never uninstall a shared driver.
