# Environment Setup Approval Plans

**Status:** Plan A approved and carried out on 2026-12-30, with Debian 13 (`multilink-dev`) on drive E: instead of Kali; see the update in [PROJECT_STATE.md](../PROJECT_STATE.md). Plan B: **not executed**, waiting for approval.
**Scope:** local development environment only (WSL2 Kali toolchain/networking tools; Rust nightly + `cargo-fuzz`). No Windows network/system changes, no Wintun/routes/DNS/firewall/service changes, no VPS/public exposure.

Per `AGENTS.md` §6, these environment changes pause at the approval boundary. Platform-independent work continues while waiting.

---

## Plan A — WSL2 Kali Linux toolchain and local networking tools

### Why

M3 requires compiling/running `multilink-proto`, `multilink-engine` and the future `multilink-server` on Linux inside WSL2, plus local TUN/nftables/`tc netem` integration tests. Current verified state: Kali is stopped, has **no Rust toolchain**, TUN capability was verified earlier (`/dev/net/tun` + transient `mltest0` add/delete). See `PROJECT_STATE.md` §6.

### What changes

Inside the existing `kali-linux` WSL2 distro only (no new distro, no Windows settings):

1. Start Kali and verify baseline (read-only): `uname -srm`, `/dev/net/tun`, disk free, `command -v rustc/cargo/nft/ip/iperf3`.
2. Install Linux build and local networking tools via apt:
   `build-essential pkg-config libssl-dev nftables iproute2 tcpdump iperf3 curl git ca-certificates`
3. Install Rust **1.100.0** (matching Windows `rust-toolchain.toml`) via reviewed `rustup-init.sh` download into `/tmp`, with `--profile minimal --default-toolchain 1.100.0` and `rustfmt` + `clippy` components. The script will be downloaded with HTTPS, checksum/size recorded, and inspected before execution (`sh /tmp/rustup-init.sh ...`); the user approves this exact step.
4. Stop Kali when work is finished (`wsl --shutdown` only if Docker is confirmed stopped; otherwise exit the shell).

### Exact command draft (from Windows PowerShell)

```powershell
# 1. Read-only pre-check
wsl -d kali-linux -- bash -lc "uname -srm; test -c /dev/net/tun && echo TUN_OK; df -h /; command -v rustc || true; command -v cargo || true; command -v nft || true; command -v iperf3 || true"

# 2. Install packages (network download; VM disk only)
wsl -d kali-linux -- bash -lc "apt-get update && apt-get install -y --no-install-recommends build-essential pkg-config libssl-dev nftables iproute2 tcpdump iperf3 curl git ca-certificates"

# 3. Install pinned Rust (review script first; record SHA-256)
wsl -d kali-linux -- bash -lc "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh && sha256sum /tmp/rustup-init.sh && wc -c /tmp/rustup-init.sh"
# After reviewing /tmp/rustup-init.sh:
wsl -d kali-linux -- bash -lc "sh /tmp/rustup-init.sh -y --profile minimal --default-toolchain 1.100.0 --component rustfmt --component clippy"
wsl -d kali-linux -- bash -lc ". \"$HOME/.cargo/env\" && rustc -V && cargo -V && rustfmt -V && cargo clippy -V"

# 4. Verification (non-privileged build/test; no TUN/NAT changes yet)
wsl -d kali-linux -- bash -lc "cd /mnt/c/Users/Laptop/Projects/MultiLink && . \"$HOME/.cargo/env\" && cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test -p multilink-proto -p multilink-engine -p multilink-sim && cargo test --workspace"
```

If `/mnt/c` path mapping or CRLF scripts cause problems, verify the Windows path is mounted and record any workaround. If `multilink-core`'s Windows-specific M1 code does not compile on Linux, record the failure and limit this run to portable crates while fixing `cfg` boundaries in a separate backend increment (do not modify Windows system state to work around it).

### Privileges and risks

- **Privileges:** WSL2/Kali root inside the existing VM for apt; Rustup in `/root/.cargo`/`.rustup` (user scope inside VM). **No Windows administrator/UAC.**
- **Risks:** apt package/network download and VM disk/RAM use (~1–3 GB possibly during builds); CPU contention with Windows builds on 2-core/4-thread/7.8 GB laptop (do not run Docker/VS builds concurrently); apt/keyring changes inside Kali; rustup script supply-chain risk mitigated by review/checksum.
- **No:** Windows routes/DNS/firewall/Wintun/adapters/services, no public listeners, no VPS, no Docker start, no Windows admin changes.

### Rollback

```powershell
# Inside Kali: remove Rust user installation (if needed)
wsl -d kali-linux -- bash -lc "rustup self uninstall -y"
# Remove only packages added above (optional; apt history/rollback plan)
wsl -d kali-linux -- bash -lc "apt-get remove -y build-essential pkg-config libssl-dev nftables iproute2 tcpdump iperf3 curl git ca-certificates && apt-get autoremove -y"
# Stop the VM when done (check Docker daemon is stopped first)
wsl --shutdown
```

Do **not** `wsl --unregister kali-linux` (destroys existing Kali data) without a separate explicit backup/approval.

### Verification/evidence to record

Record in `PROJECT_STATE.md`/`TEST_STRATEGY.md`: date, apt package versions, Rust `rustc -V`/`cargo -V`, `cargo fmt/clippy/test` output, `cargo test --workspace` result, WSL kernel, TUN check. Label integration results **local / shared-uplink**, never field/internet aggregation. No TUN/NAT rule changes are included in this plan; M3-T1/T3 TUN/nftables setup will need a separate plan inside Kali before execution.

---

## Plan B — Rust nightly + `cargo-fuzz` fuzz tooling

### Why

M2 exit criterion includes a fuzz-smoke run for packet, handshake, control and configuration parsers (`TEST_STRATEGY.md` §6: `FUZZ-PKT-001`, `FUZZ-HS-001`, `FUZZ-CTRL-001`, `FUZZ-CFG-001`). `cargo-fuzz` requires a nightly toolchain; it is not installed.

### What changes

1. Install a pinned nightly Rust toolchain in user scope (`%USERPROFILE%\.rustup`) and `cargo-fuzz` **0.13.2** (`MIT OR Apache-2.0`) in `%USERPROFILE%\.cargo\bin` via `cargo install cargo-fuzz --locked`.
2. Add a `fuzz/` cargo-fuzz crate (not part of the main runtime workspace graph for normal builds; keep separate from `cargo test --workspace` unless explicitly decided) with targets `packet_parser`, `handshake_parser`, `control_parser`, `config_parser` driven by `arbitrary` / raw bytes. Dependencies likely `libfuzzer-sys` 0.4.13 (`(MIT OR Apache-2.0) AND NCSA`) and `arbitrary` 1.5.0 (`MIT OR Apache-2.0`).
3. **Dependency/license policy:** NCSA is not currently on the allowlist. Before adding fuzz dependencies, review the NCSA text, add it to `deny.toml`/license script allowlist if approved, update `THIRD_PARTY_NOTICES.md`, and ensure regular workspace license checks still pass. Alternatively keep fuzz targets outside workspace license inventory only if explicitly documented; do not silently bypass the license audit.
4. Run short smoke budgets (e.g., 60 s per target) and record exit status/corpus; no network/admin required by targets. Fuzz crates must never require network access or elevated privileges.

### Exact command draft (from Windows PowerShell, after approval)

```powershell
rustup toolchain install nightly --profile minimal
rustup run nightly rustc -V
cargo install cargo-fuzz --version 0.13.2 --locked
# In repo root after adding fuzz crate/harnesses:
cargo +nightly fuzz run packet_parser -- -max_total_time=60
cargo +nightly fuzz run handshake_parser -- -max_total_time=60
cargo +nightly fuzz run control_parser -- -max_total_time=60
cargo +nightly fuzz run config_parser -- -max_total_time=60
```

Exact nightly date/version will be recorded; pin/adjust only if a compatibility issue is observed (no silent toolchain switch).

### Privileges and risks

- **Privileges:** user-scope rustup/cargo install only; **no admin, no network service changes**.
- **Risks:** nightly and cargo-fuzz downloads (~hundreds of MB), sanitizer/libFuzzer compile time/RAM on 2-core/8 GB laptop, potential false-positive/UB findings, corpus growth (must stay git-ignored/small), NCSA license approval needed for `libfuzzer-sys`.
- **Rollback:** `cargo uninstall cargo-fuzz`, `rustup toolchain uninstall nightly`, remove `fuzz/target`/corpus artifacts; revert `fuzz/` and allowlist/notices changes if not kept.

### Verification/evidence to record

Record nightly version, cargo-fuzz version, exact commands, run duration, result (crashes/clean), corpus location/size, and commit in `PROJECT_STATE.md`/`TEST_STRATEGY.md` §0.x; update §6 status. Do not claim fuzz completeness from a single smoke run.

---

## Approval request

Please approve or decline **Plan B**. Until approved, no nightly/cargo-fuzz install, and no fuzz/network service changes will be executed. Platform-independent M3 implementation continues in the meantime.
