# M3 local test report

**Date:** 2026-12-30
**Evidence label:** **local**. Client, server and "the internet" are three network namespaces on one laptop, and both links are emulated with `tc netem`. Nothing here is a measurement of real or independent internet connections. Those need approval gate G4 (M5).

## Setup

- WSL2 distro `multilink-dev` (Debian 13), kernel 6.18.58.1, Rust 1.100.0, nftables 1.1.3, iproute2 6.15.0
- The real `multilink-server` program with its TUN device, and `scripts/linux/server-network.sh` for forwarding and NAT
- A test client with its own TUN device and one UDP socket per link, using `UdpClient` from `multilink-engine`
- Each link gets a rate, a delay per direction, and a queue of about 50 ms
- Every transfer is one TCP connection (cubic), and every received byte is compared

```sh
cargo test --release -p multilink-server --test netns -- --ignored --nocapture
```

The tests need root. They change only their own namespaces and remove them afterwards.

## Exit criteria

| Criterion | Result |
|---|---|
| Server creates its TUN device and forwards with NAT | Pass. The internet side sees only the server's address |
| Client logs in and registers several paths | Pass, two paths |
| One TCP connection arrives in order through both links | Pass, no wrong byte |
| Cutting one link: failover, session survives | Pass. Longest pause in the transfer 0.9 to 2.9 s, including TCP's own retransmission time |
| Client reconnects after a server restart (target 5 s) | Pass. 0.1 to 0.2 s after a normal stop, 4.0 s after a kill |
| Logs contain no keys, PSKs or payloads | Pass (`tests/service.rs`) |
| No Windows system changes | None made |

Also tested: a link with a smaller MTU, clients reaching the internet but not the server itself (ping excepted), the network script undoing its own changes, and the rules of the tunnel device.

## Speed

One TCP connection over a 50 Mbps link (10 ms) and a 20 Mbps link (20 ms). The faster link alone can carry at most 45.6 Mbps of TCP payload, because each full packet has 1,348 bytes of payload in 1,478 bytes on the link.

| | Before the fixes below | Now, four runs |
|---|---|---|
| Upload | about 0.5 Mbps | 50.6 to 60.1 Mbps |
| Download | about 0.5 Mbps | 48.1 to 57.9 Mbps |
| First download of a session | | 36.1 to 40.9 Mbps |

- The first download is slower because the server starts at 10 Mbps per link and learns the real speed once per second.
- With 1% loss on both links (30 Mbps, 5 and 40 ms) one connection reaches 1.4 to 2.6 Mbps. TCP cubic slows down at every loss, so this is roughly what it can do at this delay. MultiLink does not repeat lost packets.
- Speeds vary between runs and need an optimised build. Debug builds, or other transfers at the same time, are clearly slower.

## Bugs that these tests found

All three were invisible in the simulator, which sends at a fixed rate. A TCP connection reacts to loss and delay. The first two now have a simulated test that failed before the fix.

1. **The slower path lost its packets (ADR-0049).** The receiver waited 5 ms for a missing packet, but the slower path was 10 ms behind. About 20% of the packets came too late, and TCP never got faster.
2. **A link's speed estimate stayed too high (ADR-0050).** TCP slows down to what a full link delivers, so the engine did not notice the overload. The slow link then held back the fast one. The opposite also happened: a delay jump during light traffic reduced the estimate from 20 to 2.6 Mbps.
3. **The Linux socket buffer was too small.** The default holds about 90 full packets, 20 ms at 50 Mbps. The server now asks for 4 MB.

## Privileges

Checked by hand: the server runs as user 65534 with `CAP_NET_ADMIN` as its only capability. Without that capability it does not start. The network interface disappears when the server stops.

## Known limits

- An IPv4 packet that is too big for a client's smaller path is dropped without the ICMP message "fragmentation needed". The network script limits the TCP segment size, so TCP is not affected. Large UDP packets can be.
- `apply` switches on IPv4 forwarding for the whole machine. Its rules restrict only traffic from and to the tunnel.
- Not tested: real networks, several clients at the same time, long runs, more than two links and containers. The systemd units came later and have their own test (`tests/netns/systemd.rs`).
