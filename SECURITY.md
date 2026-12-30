# SECURITY — MultiLink

**Status:** Milestone 0 approved (G0); living policy
**Last updated:** 2026-12-26
**Applies to:** the MultiLink Windows client, Linux aggregation server, protocol, installer and documentation. Only read-only M1 discovery/probe code and the M2 CPU-only protocol library/simulator (`multilink-proto`, `multilink-sim`) exist as of 2026-12-26; the protocol core is not security-audited, key zeroization on drop is not yet implemented, and no real tunnel, service, server or release exists.

> **No public release exists.** There is no supported version, no security contact, and no bug bounty yet. The reporting address below is a placeholder that **must** be replaced before the first public release.

---

## 1. Scope

This document defines:

- how to report a vulnerability,
- the security design and trust model,
- key management and cryptographic rules,
- the privilege model on Windows and Linux,
- DNS/IPv6 leak policy,
- logging, diagnostics and privacy rules,
- supply-chain and release integrity,
- vulnerability handling and incident response,
- secure development and deployment checklists.

The threat catalog is in [THREAT_MODEL.md](THREAT_MODEL.md). The wire protocol is in [docs/PROTOCOL.md](docs/PROTOCOL.md).

---

## 2. Reporting a vulnerability

**Do not open a public GitHub issue for a security problem.**

Placeholder contact (to be replaced before release):

```text
security@example.invalid
```

Before the first public release, the project must configure:

- a real private security email address or private issue tracker,
- a PGP key or an encrypted reporting channel,
- a response-time expectation,
- a disclosure policy and credit policy.

Please include:

- affected component and version/commit,
- platform and configuration,
- reproduction steps or a proof of concept,
- impact assessment,
- whether the issue is already public,
- a safe way to contact you.

**Do not include** private keys, PSKs, passwords, personal data or third-party traffic in a report. Use synthetic test data.

### 2.1 Coordinated disclosure

Proposed policy:

- Acknowledge receipt within **3 business days**.
- Provide an initial assessment within **10 business days**.
- Coordinate a fix and disclosure date based on severity.
- Default disclosure window: **90 days**, shorter if the issue is actively exploited, longer by mutual agreement for complex fixes.
- Credit the reporter unless they prefer to remain anonymous.
- Do not threaten legal action against good-faith research that respects privacy and does not disrupt others.

This policy is a proposal, not a legal commitment, until a public release and a real contact exist.

---

## 3. Supported versions

| Version | Status | Security support |
|---|---|---|
| Unreleased (`0.x`) | Development | No public support; fixes are best effort |
| `1.0.x` (future) | Planned | Latest patch receives security fixes |
| Older minor versions | Future | Best effort; users are encouraged to upgrade |

There is no long-term-support promise yet. The support matrix will be updated at v1.0.

---

## 4. Security design summary

| Layer | Control |
|---|---|
| Transport | Noise `IKpsk2_25519_ChaChaPoly_BLAKE2s` over UDP; AEAD on every data/control packet |
| Authentication | Client pins the server static public key; server allowlists the client static public key; 32-byte PSK required |
| Replay | 1024-bit sliding window; window updated only after successful AEAD decryption |
| Reordering | Bounded buffer with timeout; no unbounded memory growth |
| Paths | Max 8 per session; path endpoint updates only after authentication |
| Server | Rate limits, session caps, idle timeout, no handshake state until a valid INIT |
| Windows | Wintun signed DLL, pinned SHA-256, LocalSystem service, ACL-restricted named pipe |
| Secrets | DPAPI on Windows; `0600` files on Linux; `zeroize`/`secrecy`; no secrets in logs |
| Leaks | Tunnel DNS policy and IPv6 block/carry policy; tested with packet capture |
| Supply chain | `Cargo.lock`, `cargo-deny`, `cargo-audit`, vendored Wintun, signed releases |
| Privacy | No telemetry; minimal retention; redacted diagnostics; trusted-exit disclosure |

**Non-goals:** anonymity, censorship circumvention, resistance to a global adversary, protection from a compromised server operator, or protection from malware running as SYSTEM.

---

## 5. Trust model

1. The **server is a trusted exit**. It decrypts traffic and forwards it, like a VPN gateway. It can see destinations, ports, timing and payloads.
2. The **network is untrusted**. Packets can be read, dropped, reordered, duplicated or injected.
3. The **client host** is trusted for its own traffic, but applications are untrusted input sources.
4. The **local administrator/SYSTEM** is trusted. DPAPI machine secrets are accessible to administrators; this is a deliberate trade-off for a service that starts at boot.
5. The **build pipeline** is trusted only after signature/hash verification. Dependencies are reviewed and pinned.
6. The **VPS provider** is honest-but-curious at best. Disk encryption and minimal retention reduce exposure, but a provider with hypervisor access can observe the VM.

The user must see this trust model before connecting. MultiLink must never claim to be anonymous.

---

## 6. Key management

### 6.1 Key types

| Key | Size | Where it lives | Protection |
|---|---:|---|---|
| Server static private key | 32 bytes (X25519) | Server `/etc/multilink/server.key` | `0600`, owned by service user, disk encryption |
| Server static public key | 32 bytes | Client config (pinned) | Integrity-protected config |
| Client static private key | 32 bytes (X25519) | Windows `%ProgramData%\MultiLink\secrets\client.key.dpapi` | DPAPI machine scope + ACL |
| Client static public key | 32 bytes | Server allowlist | `0600` config, access-controlled |
| PSK | 32 bytes | Client and server secret files | DPAPI / `0600`; distributed out of band |
| Session keys | Derived by Noise | Memory only | `zeroize` on drop; never logged |

### 6.2 Generation

Planned commands (not implemented):

```text
multilink-server keygen --out /etc/multilink/server.key
multilink keygen --out "%ProgramData%\MultiLink\secrets\client.key"
multilink pskgen --out "%ProgramData%\MultiLink\secrets\psk.bin"
```

Rules:

- Use the OS CSPRNG. Do not derive keys from passwords or machine names.
- Do not pass secrets as command-line arguments; they appear in process listings and shell history.
- Prefer a file or stdin with restrictive permissions.
- Print only public keys and fingerprints to the terminal.
- Never reuse a key across deployments.
- The PSK must be independent of the static keys.

### 6.3 Storage

**Windows:**

- Client private key and PSK are encrypted with DPAPI **machine scope**, because the service runs as LocalSystem and must start without a user logged in.
- The encrypted blob lives in `%ProgramData%\MultiLink\secrets\` with an ACL granting only SYSTEM and Administrators.
- The service never sends private keys or the PSK over IPC. It can return the public key and fingerprint.
- `multilink-client` writes these files so that only SYSTEM, Administrators and the creating account can open them. It does not check the ACL when it reads a file, and the installer still has to protect the folder.
- A local administrator can decrypt machine-scope DPAPI. This is documented; it is not a bug.

**Linux:**

- `/etc/multilink/server.key` and `/etc/multilink/psk.bin` are `0600`, owned by the service user.
- Use full-disk encryption if the provider supports it.
- Avoid putting secrets in environment variables, shell history, container image layers, or world-readable config.
- Consider `mlock` for key pages; this is best effort, not a guarantee.

### 6.4 Rotation and revocation

| Event | Action |
|---|---|
| Routine rotation | Generate a new keypair; add the new public key to peers; overlap; remove the old key. |
| Client key compromise | Remove the client public key from the allowlist; terminate its sessions; issue a new key. |
| Server key compromise | Generate a new server keypair; update every client's pinned key; treat past sessions as potentially impersonated. |
| PSK compromise | Generate a new PSK; update every client and the server; restart sessions. v1 has no online PSK ID, so this is a coordinated update. |
| Lost device | Revoke the client key; rotate the PSK if the device had it. |

**v1 limitation:** there is no online revocation protocol and no PSK identifier. Revocation is a server-side allowlist change plus a config update. A future version should add key IDs and a rotation handshake.

### 6.5 Logging and crash dumps

- Never log private keys, PSKs, session keys, raw handshake messages, or full packet payloads.
- Redact secrets before formatting errors. Use `secrecy`/`zeroize` types.
- Disable automatic full-memory crash dumps for the service, or treat them as secrets. Windows Error Reporting may capture memory; document the policy and let the user opt in.
- Diagnostic bundles are user-initiated and reviewed for secrets.

---

## 7. Cryptography

### 7.1 Primitives

| Function | Algorithm |
|---|---|
| Handshake | Noise `IKpsk2_25519_ChaChaPoly_BLAKE2s` |
| Key exchange | X25519 |
| AEAD | ChaCha20-Poly1305 |
| Hash | BLAKE2s |
| RNG | OS CSPRNG |
| Secret wiping | `zeroize` |
| Constant-time compare | `subtle` |

### 7.2 Rules

1. **No custom crypto.** Use `snow` and standard primitives. Do not invent a KDF, a nonce scheme, or a handshake.
2. **No plaintext fallback.** A failed handshake or AEAD tag drops the packet. There is no "encryption off" mode.
3. **No downgrade negotiation.** v1 has one protocol version and one cipher suite. Unknown versions are dropped.
4. **Unique nonces.** The sender uses the Noise transport nonce once per encryption. Redundant mode encrypts once and clones the datagram; it never encrypts two different plaintexts under the same nonce.
5. **Replay protection is separate.** A valid AEAD tag does not imply a fresh packet. The replay window is checked and committed only after decryption.
6. **Out-of-order decrypt.** The receiver sets the Noise receiving nonce to the packet's `seq` before decryption. This is required for multipath.
7. **Session lifetime.** v1 re-establishes the session before the nonce counter approaches its limit. It does not rekey in place. A future version should add Noise rekeying with key phases.
8. **Forward secrecy.** Ephemeral X25519 keys provide forward secrecy for session keys. Static key compromise does not decrypt past sessions, but it allows impersonation of future sessions if the peer is not re-pinned.
9. **No traffic padding.** Packet sizes and timing leak information. This is documented; v1 does not claim traffic-analysis resistance.

### 7.3 Randomness

- Use the OS CSPRNG for static keys, ephemeral keys, PSKs, session IDs, nonces and handshake client nonces.
- Do not use time, process IDs, MAC addresses or user input as randomness.
- Test that the RNG is seeded before any key generation.

---

## 8. Privilege and process model

### 8.1 Windows

| Component | Runs as | Privileges | Can do |
|---|---|---|---|
| `multilink discover` | Standard user | None | Read adapters/routes/DNS; probe reachability |
| `multilinkd` | LocalSystem | Administrator-equivalent | Create Wintun, change routes/DNS/firewall, hold keys, run tunnel |
| `multilink` CLI | Standard user | None | IPC commands, status, logs, diagnostics |
| Desktop UI | Standard user | None | Same as CLI |
| Installer | Administrator | Elevation | Install service, DLL, binaries; register/unregister |

Rules:

- The UI never requests elevation for normal operation. If an operation needs privilege, it asks the service.
- The service exposes a **narrow** IPC API. It does not accept arbitrary file paths, shell commands, DLL paths or raw packets from the UI.
- Administrators and the Windows user who installed MultiLink (matched by SID) can use the named pipe. This user may only connect, disconnect and see the status (ADR-0055). The service creates the pipe with a security descriptor; it does not rely on default DACLs.
- The service validates every message length, enum and string. It rejects unknown commands.
- The service has no command that changes keys, the server, DNS or security settings. They are files that only administrators can change.
- The service logs control-plane actions (plan, connect, disconnect, refused commands) without secrets.
- The service does not run a shell, `cmd.exe`, PowerShell or `netsh` with user-controlled arguments. Use APIs.

### 8.2 Linux server

- Run as a dedicated user, not root, with `CAP_NET_ADMIN` and `CAP_NET_BIND_SERVICE` if possible.
- `multilink-server` needs only `CAP_NET_ADMIN` (tunnel device and receive buffer). Checked on 2026-12-30 with an unprivileged user. `CAP_NET_BIND_SERVICE` is needed only for ports below 1024.
- Key files must be readable by their owner only; the server refuses others.
- NAT rules are applied by a setup script with explicit confirmation, not silently by the daemon.
- systemd hardening: `NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome`, `PrivateTmp`, `RestrictAddressFamilies`, `MemoryDenyWriteExecute`, capability bounding set.
- SSH: key-only, no root login, firewall-restricted, updated.
- Metrics bind to `127.0.0.1` by default.
- Container: no `--privileged`; use `--cap-add=NET_ADMIN --device /dev/net/tun`; read-only root where possible.

### 8.3 Installer and uninstaller

- The installer requires administrator approval and shows what it will install.
- It places the Wintun DLL in a protected application directory, not a user-writable path.
- It registers the service with a recovery policy and a clear display name.
- The uninstaller stops the service, removes the adapter, routes, DNS settings and firewall rules it owns, and preserves user config only with consent.
- The uninstaller must not delete unrelated network configuration.

---

## 9. Windows security controls

### 9.1 DLL loading

- Load `wintun.dll` from an absolute path in a protected directory.
- Verify Authenticode **and** a pinned SHA-256 before loading in release builds.
- Do not load from the current working directory, `PATH`, or a user-writable directory.
- Keep the expected hash in the binary and in `third_party/wintun/SHA256SUMS`.
- Fail closed if verification fails; show an actionable error. The one exception is missing or expired revocation data, which gives a logged warning (ADR-0002).

### 9.2 Named pipe IPC

- Create the pipe with an explicit security descriptor.
- Use `PIPE_REJECT_REMOTE_CLIENTS`.
- Use a first-instance flag to prevent pipe squatting.
- Limit message size (for example, 1 MiB) and reject truncated/oversized frames.
- Use a length-prefixed JSON envelope with a protocol version.
- Authenticate the caller's SID if needed; do not trust a client-supplied username.
- Rate-limit commands and audit failures.

### 9.3 Routes and DNS

- Record the original state before changing anything.
- Use `CreateIpForwardEntry2`/`DeleteIpForwardEntry2`; do not parse localized `route.exe` output.
- Add `/1` routes and `/32` host routes to the server.
- On disconnect, remove only MultiLink-owned entries in reverse order.
- On startup, reconcile stale entries from a previous crash.
- Use `SetInterfaceDnsSettings`; restore the previous DNS settings on disconnect.
- Flush the DNS cache after changes.
- Never disable the user's physical adapters.

### 9.4 Firewall

- Firewall rules are added only with explicit consent and recorded by ID.
- Rules must be narrowly scoped (program, direction, protocol, port, interface).
- On disconnect/uninstall, remove only MultiLink-owned rules.
- Do not silently block all traffic as a "kill switch" in v1 unless the user explicitly enables it.

### 9.5 Service security

- Register the service with a restrictive SCM DACL; only administrators can modify it.
- Use a recovery policy that restarts on failure but does not loop infinitely.
- Do not run the service from a user-writable directory.
- Do not expose a debug/test backdoor in release builds.
- Separate development and production service names.

---

## 10. Server hardening

### 10.1 Network

```text
Default deny inbound.
Allow UDP 51820 from anywhere (the tunnel).
Allow SSH only from administrator addresses.
Allow no inbound to the tunnel subnet.
Allow established/related traffic.
Masquerade only 10.77.0.0/24 on the egress interface.
Clamp TCP MSS to the tunnel MTU.
```

- Use nftables, not legacy iptables.
- Do not expose metrics, the status socket, or the config API publicly.
- Disable IPv6 forwarding unless IPv6 is intentionally supported.
- Rate-limit ICMP and new connections at the provider/firewall if available.

### 10.2 Host

- Keep the OS and kernel updated.
- Use key-only SSH; disable password authentication and root login.
- Use a host firewall and, optionally, fail2ban for SSH.
- Run the service as a dedicated user with the minimum capabilities.
- Enable disk encryption if the provider supports it.
- Protect the key files with `0600` and a restrictive umask.
- Avoid swap or encrypt it; keys can end up in swap.
- Monitor disk, CPU, memory, sessions and handshake failures.
- Back up config and keys encrypted, offline.

### 10.3 Container

- Do not use `--privileged`.
- Use `--cap-add=NET_ADMIN --device /dev/net/tun`.
- Use a read-only root filesystem and a tmpfs for runtime state.
- Pin the image digest.
- Do not bake secrets into the image.
- Publish only UDP 51820; metrics remain internal.

---

## 11. DNS and IPv6 leak policy

### 11.1 DNS

Options:

| Mode | Behavior | Leak risk |
|---|---|---|
| `tunnel` (default) | Wintun DNS points to the DNS server of the client configuration, reached through the tunnel (ADR-0052); temporary filters block port 53 on all other adapters (ADR-0054) | Low once a capture at G3 confirms it |
| `system` | Leave DNS unchanged; document the leak | High |
| `block` | Block DNS on physical interfaces while connected; fail closed | Low, but breaks resolution if the DNS server is down |

Planned v1 behavior:

- Default to `tunnel`.
- Show a clear warning if the user selects `system`.
- Block IPv4 to port 53 on every adapter except ours and loopback, with temporary Windows filters (written, never run). Encrypted DNS of an application is not covered. A server on port 53 cannot be used in this mode.
- Never fall back to another DNS server while connected. The configured address is checked when the configuration is loaded (implemented in `multilink-client`).
- The server has no DNS proxy. The configured DNS server sees the queries.
- Test with a local authoritative resolver and packet capture; do not rely on a third-party "DNS leak test" website alone.

### 11.2 IPv6

Options:

| Mode | Behavior | Leak risk |
|---|---|---|
| `off` (v1 default) | Do not assign IPv6 to Wintun; block outgoing IPv6 with consent, using temporary filters (ADR-0054) | Low, but IPv6-only apps fail |
| `tunnel` (future) | Carry IPv6 inside the tunnel | Low if implemented and tested |
| `system` | Leave IPv6 unchanged | High; documented as unsupported |

Rules:

- An IPv4-only tunnel with unblocked IPv6 is a leak.
- Do not claim "no leaks" until a packet-capture test proves it.
- Blocking IPv6 can break applications; the user must consent and see the trade-off.
- A future version should carry IPv6 and avoid blocking.
- Connections that other computers open to this one over IPv6 are not blocked.

**No protection after a crash:** the filters disappear when the MultiLink process ends, for whatever reason, and there is no kill switch (ADR-0027). Traffic then uses the normal connections: IPv6 and DNS are not blocked, and the internet provider can see the traffic. The app must tell the user when the connection is lost.

### 11.3 Other leaks

- **WebRTC / STUN:** applications may reveal local/public IPs; MultiLink does not control application behavior. Document.
- **Hard-coded DNS/DoH:** applications may bypass system DNS. Document.
- **Captive portals:** may block the tunnel; fail closed and show a clear error.
- **Split tunneling:** not in v1; if added later, document the leak surface.

---

## 12. Logging, diagnostics and privacy

### 12.1 Log rules

- Structured logs (`tracing`) with levels: error, warn, info, debug, trace.
- Default production level: info.
- Never log: private keys, PSKs, session keys, raw handshake messages, full packet payloads, DNS query contents, credentials, tokens.
- Privacy mode: truncate or hash client IPs, omit full private IPs, omit interface names if they identify the user.
- Redact before formatting; do not rely on a post-hoc regex.
- Rotate logs; default retention 7 days (configurable).
- Protect log files with ACLs/`0600`.

### 12.2 Diagnostic bundles

A bundle may include:

- version and build hash,
- OS and driver versions,
- redacted config,
- adapter/route/DNS snapshot,
- recent logs,
- per-path metrics,
- Wintun hash/signature status,
- server handshake result (no keys).

It must not include:

- private keys, PSKs, session keys,
- packet payloads,
- full DNS query history,
- credentials or tokens,
- unrelated user files.

The user reviews the bundle before sharing. The UI shows exactly what will be included.

### 12.3 Telemetry

- No telemetry, analytics, crash reporting or phone-home in v1.
- If telemetry is added later, it must be opt-in, documented, and independently inspectable.

---

## 13. Supply chain and release integrity

### 13.1 Dependencies

- `Cargo.lock` committed; builds use `--locked`.
- `cargo-deny` enforces licenses, banned crates and trusted sources.
- `cargo-audit` checks RustSec advisories in CI.
- No dependency may download a binary at build time.
- New dependencies require a review of license, maintenance, unsafe code and necessity.
- Prefer crates with a security policy and a history of timely fixes.

### 13.2 Wintun

- Vendor the official signed DLL unmodified.
- Record version, SHA-256 and Authenticode signer.
- Include the prebuilt-binary license.
- Verify the hash/signature before loading in release builds.
- Do not reverse engineer, modify or redistribute the DLL standalone.

### 13.3 Release artifacts

- Build with `--locked` from a clean checkout.
- Publish `SHA256SUMS` and a signed release tag.
- Code signing for MultiLink binaries is **pending budget**. Until then, releases are explicitly labeled unsigned and users are warned about SmartScreen.
- Keep the release signing key offline; use a hardware token if possible.
- Reproducible builds are best effort; document any non-determinism.

### 13.4 CI security

- Do not expose secrets to pull requests from forks.
- Use least-privilege CI tokens.
- Pin third-party actions by commit SHA.
- Review workflow changes.
- Do not run privileged Windows network tests in CI.

---

## 14. Vulnerability management

### 14.1 Severity and response targets (proposed)

| Severity | Examples | Fix target |
|---|---|---|
| Critical | Remote code execution, key exfiltration, unauthenticated server compromise | 7 days |
| High | Authentication bypass, plaintext leak, privilege escalation | 30 days |
| Medium | DoS with moderate effort, metadata leak, local information disclosure | 90 days |
| Low | Hardening gap, minor information leak | Next release |

These targets are aspirations until a maintainer team and release process exist.

### 14.2 Process

1. Triage and reproduce privately.
2. Assess affected versions and severity.
3. Develop and test a fix.
4. Rotate keys/PSKs if compromise is possible.
5. Release a patch and advisory.
6. Credit the reporter (with consent).
7. Postmortem and update the threat model/tests.

### 14.3 Incident response

- **Contain:** disable the affected service/endpoint, block abusive sources, revoke keys.
- **Assess:** determine what was exposed and for how long.
- **Eradicate:** patch the root cause.
- **Recover:** rotate keys, redeploy, verify.
- **Notify:** inform affected users with actionable guidance.
- **Learn:** postmortem, new tests, threat model update.

Do not delete logs before preserving evidence, but do not retain secrets longer than necessary.

---

## 15. Secure development practices

### 15.1 Code

- `#![deny(unsafe_code)]` in protocol/core crates.
- Unsafe code is isolated in platform crates, with a safety comment and a test.
- No `unwrap`/`expect` on untrusted input; return typed errors.
- Validate all lengths, enums and addresses before indexing.
- Use `checked_*` arithmetic for sequence numbers and buffer sizes.
- Avoid logging secrets; use secret wrapper types.
- Fail closed on crypto/authentication errors.

### 15.2 Review

- Every PR that touches crypto, protocol, privileges, routes/DNS or IPC requires a second reviewer.
- Security-sensitive changes include a threat-model note and tests.
- No "temporary" debug backdoors in release builds.
- Review dependency additions for license, maintenance and unsafe code.

### 15.3 Testing

- Unit and property tests for parsers, replay, reorder and scheduler.
- Fuzzing for packet/handshake/config parsers.
- Integration tests for client/server, NAT and failover.
- Windows tests for Wintun, routes, DNS, crash recovery and IPC ACLs.
- Leak tests for DNS and IPv6.
- Load tests for handshake floods and session exhaustion.
- Release checklist includes `cargo-deny`, `cargo-audit`, secret scanning and a manual review.

### 15.4 Secret hygiene

- No secrets in the repository, tests, fixtures, screenshots or logs.
- Use synthetic keys for tests.
- Run secret scanning in CI.
- Rotate any secret accidentally committed; deleting the commit is not enough.

---

## 16. Deployment checklist

### 16.1 Server

- [ ] OS updated; automatic security updates enabled or a patch cadence documented.
- [ ] SSH key-only; password/root login disabled; firewall restricted.
- [ ] UDP 51820 open; everything else denied.
- [ ] nftables forwarding/masquerade reviewed; no inbound to tunnel.
- [ ] Server key and PSK generated with CSPRNG; `0600`; disk encryption.
- [ ] systemd unit hardened; capability set minimal.
- [ ] Metrics bound to localhost; logs redacted; retention set.
- [ ] Client public keys allowlisted; test client works.
- [ ] Reboot test: service returns, client reconnects.
- [ ] Monitoring/alerting for sessions, handshakes, CPU, disk.

### 16.2 Client

- [ ] Installer signature/hash verified.
- [ ] Wintun DLL hash/signature verified.
- [ ] Server public key pinned; PSK installed securely.
- [ ] Dry-run reviewed; routes/DNS changes understood.
- [ ] Connect/disconnect test; default route preserved.
- [ ] Crash/kill test; adapter/routes/DNS cleaned up.
- [ ] DNS/IPv6 leak test with packet capture.
- [ ] Sleep/resume and reboot test.
- [ ] Uninstall test; no stale service/adapter/routes.

### 16.3 User

- [ ] Understands the server can see traffic.
- [ ] Understands carrier tethering terms.
- [ ] Understands DNS/IPv6 policy and trade-offs.
- [ ] Knows how to disconnect and roll back.
- [ ] Knows how to report a security issue privately.

---

## 17. User responsibilities and limitations

MultiLink is a networking tool, not a guarantee of privacy or security.

Users are responsible for:

- trusting the server operator,
- protecting their devices and accounts,
- complying with carrier terms and local law,
- keeping the client and server updated,
- reviewing DNS/IPv6 settings,
- not using the software to attack or surveil others.

MultiLink does **not** provide:

- anonymity or censorship circumvention,
- protection from a compromised server,
- protection from malware running as administrator/SYSTEM,
- a guarantee that a carrier will allow tethering,
- a guarantee of throughput or availability,
- legal advice.

---

## 18. Legal and ethical use

- Do not use MultiLink to bypass carrier tethering restrictions, billing or network policy.
- Do not use it to access networks without authorization.
- Do not operate a public relay for anonymous third parties without understanding the abuse and legal risks.
- Respect privacy laws and the rights of users whose traffic traverses your server.
- Cryptography may be subject to export-control rules; check your jurisdiction.
- The project name and logos may be subject to trademark law; do not imply endorsement.

---

## 19. Open security decisions

1. Real security contact, PGP key and disclosure policy.
2. Bug bounty or vulnerability reward program.
3. Code-signing certificate and release-signing process.
4. ~~DNS leak-prevention mechanism.~~ Resolved: temporary WFP filters (ADR-0009, ADR-0054).
5. ~~IPv6 v1 policy: block vs carry.~~ Resolved: block (ADR-0009).
6. ~~Kill switch at v1.~~ Resolved: none in v1 (ADR-0027).
7. Crash-dump policy for the service.
8. Key rotation UX and whether to add key IDs to the protocol.
9. Multi-tenant server isolation design.
10. Independent security audit budget and timing.
11. Whether to add header authentication (AAD) to the clear header.
12. Whether to add a stateless handshake cookie in v1 or v1.1.

---

## 20. References

- [THREAT_MODEL.md](THREAT_MODEL.md)
- [ARCHITECTURE.md](ARCHITECTURE.md)
- [docs/PROTOCOL.md](docs/PROTOCOL.md)
- [TEST_STRATEGY.md](TEST_STRATEGY.md)
- [NETWORKING_RESEARCH.md](NETWORKING_RESEARCH.md)
- Noise Protocol Framework: <https://noiseprotocol.org/noise.html>
- WireGuard paper: <https://www.wireguard.com/papers/wireguard.pdf>
- Microsoft Wintun: <https://www.wintun.net/>
- Microsoft IP Helper: <https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/>
- Microsoft Winsock: <https://learn.microsoft.com/en-us/windows/win32/winsock/>
- OWASP Secrets Management: <https://cheatsheetseries.owasp.org/cheatsheets/Secrets_Management_Cheat_Sheet.html>
- RustSec: <https://rustsec.org/>
