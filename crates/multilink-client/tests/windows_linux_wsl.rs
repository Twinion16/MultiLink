//! Real cross-platform integration tests: Windows client <-> Kali WSL2 Linux server.
//!
//! Requires:
//! - Windows 11 host with WSL2 `kali-linux` distro and `/dev/net/tun`
//! - `MULTILINK_LINUX_SERVER_ELF` pointing to a prebuilt Linux `multilink-server` binary
//!   (built via `.github/workflows/linux-server-binary.yml`, no WSL toolchain needed).
//!
//! Run manually with:
//! `cargo test -p multilink-client --test windows_linux_wsl -- --ignored --nocapture`

#[cfg(windows)]
mod windows_wsl {
    use std::collections::BTreeMap;
    use std::fs;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use multilink_client::Client;
    use multilink_client::adapters::Adapters;
    use multilink_client::config::Settings;
    use multilink_client::keys::{Secret, write_secret};
    use multilink_client::status::State;
    use multilink_core::discovery::adapter_addresses;
    use multilink_engine::clock::Clock;
    use multilink_engine::{
        ClientConfig, ClientEngine, ClientPathConfig, ConnectionState, UdpClient,
    };
    use multilink_proto::key_text::{decode_key, encode_key};
    use multilink_proto::{
        DEFAULT_INNER_MTU, HealthState, InitiatorConfig, Psk, PublicKey, generate_static_keypair,
    };
    use multilink_windows::FakeDevice;

    const SERVER_TUN_IP: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);
    const CLIENT_TUN_IP: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
    const SERVER_PORT: u16 = 51820;

    struct WinTempFolder(PathBuf);

    impl WinTempFolder {
        fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "ml-cross-{tag}-{}-{:?}",
                std::process::id(),
                thread::current().id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create windows temp dir");
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for WinTempFolder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn wsl_output(script: &str) -> String {
        let out = Command::new("wsl.exe")
            .args(["-d", "kali-linux", "-e", "sh", "-c", script])
            .output()
            .expect("invoke wsl.exe");
        assert!(
            out.status.success(),
            "wsl command failed ({script}): stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf8 stdout")
    }

    fn wsl_succeeds(script: &str) -> bool {
        let Ok(mut probe) = Command::new("wsl.exe")
            .args(["-d", "kali-linux", "-e", "sh", "-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match probe.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = probe.kill();
                    return false;
                }
            }
        }
    }

    fn linux_elf_path() -> PathBuf {
        let raw = std::env::var_os("MULTILINK_LINUX_SERVER_ELF").expect(
            "set MULTILINK_LINUX_SERVER_ELF to the downloaded GitHub Actions multilink-server Linux binary",
        );
        let path = PathBuf::from(raw);
        assert!(
            path.is_file(),
            "MULTILINK_LINUX_SERVER_ELF does not exist: {}",
            path.display()
        );
        path
    }

    fn find_windows_wsl_interface() -> (u32, Ipv4Addr) {
        // UDP connect performs a route lookup without sending a packet.
        let destination = kali_eth0_ip();
        let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("bind route probe");
        probe
            .connect((destination, SERVER_PORT))
            .expect("resolve route to Kali");
        let IpAddr::V4(source) = probe.local_addr().expect("Windows route source").ip() else {
            panic!("expected IPv4 route to Kali");
        };
        let adapters = adapter_addresses().expect("enumerate Windows adapters");
        let mut candidates = adapters
            .iter()
            .filter(|a| a.up && a.name.contains("WSL") && a.ipv4.contains(&source));
        let adapter = candidates
            .next()
            .expect("route to Kali does not use a named WSL adapter");
        assert!(candidates.next().is_none(), "ambiguous WSL source address");
        (adapter.if_index, source)
    }

    fn kali_eth0_ip() -> Ipv4Addr {
        let text = wsl_output(
            "python3 -c \"import subprocess; print(subprocess.check_output(['ip','-4','-br','addr','show','eth0']).decode().split()[2].split('/')[0])\"",
        );
        text.trim().parse().expect("parse Kali eth0 IPv4")
    }

    struct KaliServer {
        linux_dir: String,
        tun_name: String,
        listen_addr: SocketAddr,
        server_pub_hex: String,
        psk_bytes: [u8; 32],
        child: Option<Child>,
    }

    impl KaliServer {
        fn start(
            win_elf: &Path,
            tun_name: &str,
            client_name: &str,
            client_pub_hex: &str,
            port: u16,
        ) -> Self {
            let win_elf_wsl = wsl_output(&format!(
                "wslpath -u '{}'",
                win_elf.display().to_string().replace('\'', "'\\''")
            ))
            .trim()
            .to_owned();
            let linux_dir = wsl_output("mktemp -d /tmp/ml-cross.XXXXXXXXXX")
                .trim()
                .to_owned();
            let win_elf_wsl = win_elf_wsl.replace('\'', "'\\''");
            wsl_output(&format!(
                "cp '{win_elf_wsl}' '{linux_dir}/multilink-server' && chmod 0755 '{linux_dir}/multilink-server'"
            ));
            let server_pub_hex = wsl_output(&format!(
                "'{linux_dir}/multilink-server' new-key '{linux_dir}/server.key'"
            ))
            .trim()
            .to_owned();
            let psk_out = wsl_output(&format!(
                "'{linux_dir}/multilink-server' new-psk '{linux_dir}/psk.key'"
            ));
            assert!(psk_out.is_empty(), "new-psk must not print secret");
            let psk_hex = wsl_output(&format!("cat '{linux_dir}/psk.key'"));
            let psk_bytes = *decode_key(&psk_hex).expect("decode generated psk");

            let kali_ip = kali_eth0_ip();
            let listen_addr = SocketAddr::new(kali_ip.into(), port);
            let server_toml = format!(
                "version = 1\nlisten = \"{listen_addr}\"\nprivate_key_file = \"{linux_dir}/server.key\"\npsk_file = \"{linux_dir}/psk.key\"\nstatus_file = \"{linux_dir}/status.json\"\n\n[tunnel]\ninterface = \"{tun_name}\"\naddress = \"{SERVER_TUN_IP}/24\"\nmtu = {DEFAULT_INNER_MTU}\n\n[[client]]\nname = \"{client_name}\"\npublic_key = \"{client_pub_hex}\"\naddress = \"{CLIENT_TUN_IP}\"\n"
            );
            let write_cmd = format!("cat <<'EOF' > '{linux_dir}/server.toml'\n{server_toml}EOF\n");
            wsl_output(&write_cmd);
            let check_out = wsl_output(&format!(
                "'{linux_dir}/multilink-server' check '{linux_dir}/server.toml'"
            ));
            assert!(
                check_out.contains("configuration is valid"),
                "unexpected check output: {check_out}"
            );

            let mut srv = Self {
                linux_dir,
                listen_addr,
                server_pub_hex,
                psk_bytes,
                tun_name: tun_name.to_owned(),
                child: None,
            };
            srv.spawn_daemon(tun_name);
            srv
        }

        fn spawn_daemon(&mut self, tun_name: &str) {
            let launch = format!(
                "rm -f '{dir}/server.pid' '{dir}/status.json'; echo $$ > '{dir}/server.pid'; exec '{dir}/multilink-server' run '{dir}/server.toml' >'{dir}/server.log' 2>&1",
                dir = self.linux_dir
            );
            let child = Command::new("wsl.exe")
                .args(["-d", "kali-linux", "-e", "sh", "-c", &launch])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn Kali multilink-server");
            self.child = Some(child);

            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if wsl_succeeds(&format!(
                    "test -e '/sys/class/net/{tun_name}' && test -s '{}/status.json'",
                    self.linux_dir
                )) {
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let log = self.read_log();
            panic!("Kali multilink-server did not bring up TUN {tun_name}: {log}");
        }

        fn stop_signal(&mut self, signal: &str) -> Option<i32> {
            self.shutdown(signal)
                .unwrap_or_else(|e| panic!("Kali server shutdown: {e}"))
        }

        fn shutdown(&mut self, signal: &str) -> Result<Option<i32>, String> {
            let Some(child) = self.child.as_mut() else {
                return Ok(None);
            };
            let dir = &self.linux_dir;
            let tun = &self.tun_name;
            let signal_server = |sig: &str| {
                format!(
                    "pid=$(cat '{dir}/server.pid') && test \"$(readlink /proc/$pid/exe)\" = '{dir}/multilink-server' && kill -{sig} \"$pid\""
                )
            };
            let sent = wsl_succeeds(&signal_server(signal));
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    self.child = None;
                    if !wsl_succeeds(&format!(
                        "pid=$(cat '{dir}/server.pid') && test ! -e '/sys/class/net/{tun}' && test ! -e /proc/$pid"
                    )) {
                        return Err(format!("could not verify removal of server and {tun}"));
                    }
                    if !sent {
                        return Err(format!("failed to signal {signal}"));
                    }
                    return Ok(status.code());
                }
                if Instant::now() >= deadline {
                    let _ = wsl_succeeds(&signal_server("KILL"));
                    let _ = child.kill();
                    return Err(format!("timeout waiting for {signal} on {tun}"));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }

        fn read_status(&self) -> serde_json::Value {
            let text = wsl_output(&format!("cat '{}/status.json'", self.linux_dir));
            serde_json::from_str(&text).expect("parse Linux status.json")
        }

        fn read_log(&self) -> String {
            wsl_output(&format!(
                "cat '{}/server.log' 2>/dev/null || true",
                self.linux_dir
            ))
        }
    }

    impl Drop for KaliServer {
        fn drop(&mut self) {
            if let Err(err) = self.shutdown("TERM") {
                eprintln!("Kali server cleanup failed: {err}");
                return;
            }
            let _ = wsl_succeeds(&format!("rm -rf '{}'", self.linux_dir));
        }
    }

    /// Pass-through Windows UDP relay bound on `win_ip` for deterministic replay capture
    /// and per-path blackhole/recovery checks against the live Kali server.
    #[derive(Default)]
    struct RelayControl {
        blocked_ports: BTreeMap<u16, bool>,
        replay_next_data_from_port: Option<u16>,
        replayed_count: u64,
        forward_counts_by_port: BTreeMap<u16, u64>,
    }

    struct WinRelay {
        front_addr: SocketAddr,
        control: Arc<Mutex<RelayControl>>,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl WinRelay {
        fn start(win_ip: Ipv4Addr, kali_addr: SocketAddr) -> Self {
            let front = UdpSocket::bind((win_ip, 0)).expect("bind Windows relay front");
            front.set_nonblocking(true).expect("front nonblocking");
            let front_addr = front.local_addr().expect("front addr");
            let control = Arc::new(Mutex::new(RelayControl::default()));
            let ctl_bg = Arc::clone(&control);
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);

            let thread = thread::spawn(move || {
                let mut per_client_up: BTreeMap<SocketAddr, UdpSocket> = BTreeMap::new();
                let mut buf = [0u8; 65_536];
                while !stop_bg.load(Ordering::Relaxed) {
                    let mut active = false;
                    while let Ok((len, client_addr)) = front.recv_from(&mut buf) {
                        active = true;
                        let port = client_addr.port();
                        let pkt = buf[..len].to_vec();
                        let upstream = per_client_up.entry(client_addr).or_insert_with(|| {
                            let s = UdpSocket::bind((win_ip, 0)).expect("bind upstream");
                            s.set_nonblocking(true).expect("upstream nonblocking");
                            s
                        });
                        let (blocked, send_duplicate) = {
                            let mut ctl = ctl_bg.lock().unwrap();
                            let mut dup = false;
                            if pkt.len() >= 4
                                && pkt[0] == b'M'
                                && pkt[1] == b'L'
                                && pkt[3] == 4
                                && ctl.replay_next_data_from_port == Some(port)
                            {
                                ctl.replay_next_data_from_port = None;
                                ctl.replayed_count += 1;
                                dup = true;
                            }
                            let blocked = ctl.blocked_ports.get(&port).copied().unwrap_or(false);
                            if !blocked {
                                *ctl.forward_counts_by_port.entry(port).or_insert(0) += 1;
                            }
                            (blocked, dup)
                        };
                        if !blocked {
                            let _ = upstream.send_to(&pkt, kali_addr);
                            if send_duplicate {
                                let _ = upstream.send_to(&pkt, kali_addr);
                            }
                        }
                    }

                    for (&client_addr, upstream) in &per_client_up {
                        while let Ok((len, _)) = upstream.recv_from(&mut buf) {
                            active = true;
                            let blocked = ctl_bg
                                .lock()
                                .unwrap()
                                .blocked_ports
                                .get(&client_addr.port())
                                .copied()
                                .unwrap_or(false);
                            if !blocked {
                                let _ = front.send_to(&buf[..len], client_addr);
                            }
                        }
                    }

                    if !active {
                        thread::sleep(Duration::from_millis(1));
                    }
                }
            });

            Self {
                front_addr,
                control,
                stop,
                thread: Some(thread),
            }
        }

        fn block_port(&self, port: u16, blocked: bool) {
            self.control
                .lock()
                .unwrap()
                .blocked_ports
                .insert(port, blocked);
        }

        fn arm_replay(&self, port: u16) {
            self.control.lock().unwrap().replay_next_data_from_port = Some(port);
        }

        fn replayed_count(&self) -> u64 {
            self.control.lock().unwrap().replayed_count
        }
    }

    impl Drop for WinRelay {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(h) = self.thread.take() {
                let _ = h.join();
            }
        }
    }

    fn inet_checksum(data: &[u8]) -> u16 {
        let mut sum = 0u32;
        let (chunks, rem) = data.as_chunks::<2>();
        for &c in chunks {
            sum += u32::from(u16::from_be_bytes(c));
        }
        if let Some(&byte) = rem.first() {
            sum += u32::from(byte) << 8;
        }
        while sum >> 16 != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }

    fn build_icmp_echo_request(src: Ipv4Addr, dst: Ipv4Addr, ident: u16, seq: u16) -> Vec<u8> {
        let payload = b"multilink-win-kali-echo-payload!";
        let total_len = 20 + 8 + payload.len();
        let mut pkt = vec![0u8; total_len];
        pkt[0] = 0x45;
        pkt[2..4].copy_from_slice(&(total_len as u16).to_be_bytes());
        pkt[4..6].copy_from_slice(&seq.to_be_bytes());
        pkt[8] = 64;
        pkt[9] = 1; // ICMP
        pkt[12..16].copy_from_slice(&src.octets());
        pkt[16..20].copy_from_slice(&dst.octets());
        let ip_csum = inet_checksum(&pkt[..20]);
        pkt[10..12].copy_from_slice(&ip_csum.to_be_bytes());

        pkt[20] = 8; // ICMP Echo Request
        pkt[21] = 0;
        pkt[24..26].copy_from_slice(&ident.to_be_bytes());
        pkt[26..28].copy_from_slice(&seq.to_be_bytes());
        pkt[28..].copy_from_slice(payload);
        let icmp_csum = inet_checksum(&pkt[20..]);
        pkt[22..24].copy_from_slice(&icmp_csum.to_be_bytes());
        pkt
    }

    fn parse_icmp_echo_reply(pkt: &[u8]) -> Option<(Ipv4Addr, Ipv4Addr, u16, u16)> {
        if pkt.len() < 28 || (pkt[0] >> 4) != 4 || pkt[9] != 1 {
            return None;
        }
        let ihl = usize::from(pkt[0] & 0x0f) * 4;
        if ihl < 20 || pkt.len() < ihl + 8 || pkt[ihl] != 0 || pkt[ihl + 1] != 0 {
            return None;
        }
        let src = Ipv4Addr::new(pkt[12], pkt[13], pkt[14], pkt[15]);
        let dst = Ipv4Addr::new(pkt[16], pkt[17], pkt[18], pkt[19]);
        let ident = u16::from_be_bytes([pkt[ihl + 4], pkt[ihl + 5]]);
        let seq = u16::from_be_bytes([pkt[ihl + 6], pkt[ihl + 7]]);
        Some((src, dst, ident, seq))
    }

    #[test]
    #[ignore = "requires local Kali WSL2 and MULTILINK_LINUX_SERVER_ELF"]
    fn windows_multilink_client_with_dpapi_and_unicast_if_communicates_with_kali_tun_server() {
        let win_elf = linux_elf_path();
        let (wsl_if_index, win_wsl_ip) = find_windows_wsl_interface();
        let win_dir = WinTempFolder::new("client-crate");

        let client_keypair = generate_static_keypair().expect("client keypair");
        let client_pub_hex = encode_key(client_keypair.public.as_bytes());

        let mut kali = KaliServer::start(
            &win_elf,
            "mlwin0",
            "windows-client",
            &client_pub_hex,
            SERVER_PORT,
        );

        let client_key_dpapi = win_dir.path("client.key.dpapi");
        let psk_dpapi = win_dir.path("psk.dpapi");
        write_secret(
            &client_key_dpapi,
            Secret::PrivateKey,
            client_keypair.private.as_bytes(),
        )
        .expect("DPAPI write client private key");
        write_secret(&psk_dpapi, Secret::Psk, &kali.psk_bytes).expect("DPAPI write PSK");

        let client_toml = format!(
            "version = 1\nserver = \"{}\"\nserver_public_key = \"{}\"\nprivate_key_file = \"client.key.dpapi\"\npsk_file = \"psk.dpapi\"\nlabel = \"win11-client\"\n\n[tunnel]\naddress = \"{CLIENT_TUN_IP}/24\"\nmtu = {DEFAULT_INNER_MTU}\ndns = \"9.9.9.9\"\n\n[[path]]\nname = \"wsl-switch\"\nadapter = \"{wsl_if_index}\"\n",
            kali.listen_addr, kali.server_pub_hex
        );
        let client_toml_path = win_dir.path("client.toml");
        fs::write(&client_toml_path, client_toml).expect("write client.toml");

        let settings = Settings::load(&client_toml_path).expect("Settings::load with DPAPI");
        let adapters = Adapters::new(&settings.paths);
        let (device, peer) = FakeDevice::new(DEFAULT_INNER_MTU).expect("FakeDevice");
        let mut client_log = Vec::new();
        let clock = Clock::start();
        let mut client = Client::new(settings, adapters, device, &mut client_log, clock.now_us());

        // Wait for Windows Adapters + IP_UNICAST_IF socket -> Noise IKpsk2 -> PATH_ACK -> Ready.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut connected_session = None;
        while Instant::now() < deadline {
            let now = clock.now_us();
            client.turn(now).expect("client turn");
            let st = client.status(now);
            if st.state == State::Connected
                && st.paths.len() == 1
                && st.paths[0].health == Some("ready")
            {
                connected_session = st.session;
                break;
            }
            let wait_us = client
                .next_turn_us(now)
                .saturating_sub(clock.now_us())
                .min(20_000);
            let _ = client.wait(Instant::now() + Duration::from_micros(wait_us));
        }
        let session_hex = connected_session.expect("Windows client did not become Connected/ready");
        let bound = client.local_addresses();
        assert_eq!(bound.len(), 1);
        assert_eq!(bound[&0].ip(), win_wsl_ip);

        // Enqueue real IPv4 ICMP Echo Requests; real Linux kernel mlwin0 replies over encrypted UDP!
        for seq in 1..=6u16 {
            peer.enqueue(build_icmp_echo_request(
                CLIENT_TUN_IP,
                SERVER_TUN_IP,
                0x1234,
                seq,
            ))
            .expect("enqueue ICMP request");
        }

        let mut replies = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(6);
        while replies.len() < 6 && Instant::now() < deadline {
            let now = clock.now_us();
            client.turn(now).expect("client turn forwarding");
            while let Some(pkt) = peer.take_written() {
                if let Some((src, dst, ident, seq)) = parse_icmp_echo_reply(&pkt) {
                    assert_eq!(src, SERVER_TUN_IP);
                    assert_eq!(dst, CLIENT_TUN_IP);
                    assert_eq!(ident, 0x1234);
                    replies.push(seq);
                }
            }
            if replies.len() < 6 {
                let _ = client.wait(Instant::now() + Duration::from_millis(5));
            }
        }
        assert_eq!(
            replies,
            vec![1, 2, 3, 4, 5, 6],
            "expected all 6 real Linux-kernel ICMP Echo Replies back on Windows"
        );

        // Wait up to 1.5s for Kali status.json periodic flush and verify matching session & counters.
        let mut server_status = serde_json::Value::Null;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let now = clock.now_us();
            let _ = client.turn(now);
            let st = kali.read_status();
            if st["sessions"].as_array().is_some_and(|s| {
                !s.is_empty() && s[0]["received_packets"].as_u64().unwrap_or(0) >= 6
            }) {
                server_status = st;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(server_status["sessions"][0]["id"], session_hex);
        assert_eq!(server_status["sessions"][0]["client"], "windows-client");
        assert!(
            server_status["traffic"]["from_clients_packets"]
                .as_u64()
                .unwrap()
                >= 6
        );
        assert!(
            server_status["traffic"]["to_clients_packets"]
                .as_u64()
                .unwrap()
                >= 6
        );

        // Graceful disconnect cleans up session on Kali server.
        client
            .stop("integration-done", clock.now_us())
            .expect("stop client");
        let mut cleaned = false;
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let st = kali.read_status();
            if st["sessions"].as_array().is_some_and(|s| s.is_empty()) {
                cleaned = true;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            cleaned,
            "Kali server did not clear session after SESSION_CLOSE"
        );

        let log_text = String::from_utf8(client_log).expect("utf8 journal");
        assert!(!log_text.contains(&*encode_key(&kali.psk_bytes)));
        assert!(!log_text.contains(&*encode_key(client_keypair.private.as_bytes())));

        let exit_code = kali.stop_signal("TERM");
        println!(
            "WIN_CRATE_TO_KALI_OK: session={session_hex} client_sock={} kali_listen={} server_log_len={} exit={exit_code:?}",
            bound[&0],
            kali.listen_addr,
            kali.read_log().len()
        );
    }

    fn bind_two_wsl_sockets(win_wsl_ip: Ipv4Addr) -> Vec<(u8, UdpSocket)> {
        let mut out = Vec::new();
        for id in 0..2u8 {
            let sock = UdpSocket::bind((win_wsl_ip, 0)).expect("bind Windows WSL UDP socket");
            out.push((id, sock));
        }
        assert_ne!(
            out[0].1.local_addr().unwrap().port(),
            out[1].1.local_addr().unwrap().port()
        );
        out
    }

    fn make_two_path_engine(
        client_key: &multilink_proto::handshake::StaticKeypair,
        server_pub: PublicKey,
        psk: Psk,
        if_index: u32,
        win_wsl_ip: Ipv4Addr,
    ) -> ClientEngine {
        let mapped = win_wsl_ip.to_ipv6_mapped().octets();
        let paths = (0..2u8)
            .map(|id| {
                ClientPathConfig::new(id, 50_000_000, 10_000).with_link(
                    if_index,
                    mapped,
                    DEFAULT_INNER_MTU,
                    format!("win-sock-{id}"),
                )
            })
            .collect();
        let cfg = ClientConfig::new(
            InitiatorConfig::new(client_key, server_pub, psk),
            "win-two-socket",
            paths,
        );
        ClientEngine::new(cfg).expect("ClientEngine")
    }

    #[test]
    #[ignore = "requires local Kali WSL2 and MULTILINK_LINUX_SERVER_ELF"]
    fn windows_two_sockets_replay_failover_recovery_and_server_restart_against_kali() {
        let win_elf = linux_elf_path();
        let (wsl_if_index, win_wsl_ip) = find_windows_wsl_interface();
        let client_keypair = generate_static_keypair().expect("client keypair");
        let client_pub_hex = encode_key(client_keypair.public.as_bytes());

        let mut kali = KaliServer::start(
            &win_elf,
            "mlwin1",
            "windows-two-path",
            &client_pub_hex,
            SERVER_PORT + 1,
        );
        let server_pub = PublicKey::from_bytes(*decode_key(&kali.server_pub_hex).unwrap());
        let psk = Psk::from_bytes(kali.psk_bytes);

        // Phase A: two separately bound Windows UDP sockets via pass-through relay -> Kali server
        // (lets us verify replay injection + single-path blackhole failover/recovery with real sockets).
        let relay = WinRelay::start(win_wsl_ip, kali.listen_addr);
        let clock = Clock::start();
        let mut client = UdpClient::from_sockets(
            make_two_path_engine(
                &client_keypair,
                server_pub,
                psk.clone(),
                wsl_if_index,
                win_wsl_ip,
            ),
            relay.front_addr,
            bind_two_wsl_sockets(win_wsl_ip),
        )
        .expect("bind two Windows sockets");
        let port1 = client.local_addrs()[&1].port();

        client.start(clock.now_us()).expect("start two-path client");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let now = clock.now_us();
            let _ = client.poll(now);
            let m = client.metrics(now);
            if client.connection_state() == ConnectionState::Connected
                && m.paths.len() == 2
                && m.path_acks_received.len() == 2
                && m.paths.iter().all(|p| p.heartbeat_successes >= 1)
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(client.connection_state(), ConnectionState::Connected);
        let initial_session = client.metrics(clock.now_us()).session_id.expect("session");

        // Arm duplicate replay of one real DATA datagram from socket 0's registered
        // upstream address, then send 10 ICMP Echo Requests across both Windows sockets.
        relay.arm_replay(client.local_addrs()[&0].port());
        let mut replies = Vec::new();
        for seq in 1..=10u16 {
            if let Ok(sent_poll) = client.send_data(
                build_icmp_echo_request(CLIENT_TUN_IP, SERVER_TUN_IP, 0x2222, seq),
                clock.now_us(),
            ) {
                for pkt in sent_poll.delivered {
                    if let Some((SERVER_TUN_IP, CLIENT_TUN_IP, 0x2222, reply_seq)) =
                        parse_icmp_echo_reply(&pkt)
                    {
                        replies.push(reply_seq);
                    }
                }
            }
            if let Ok(poll) = client.poll(clock.now_us()) {
                for pkt in poll.delivered {
                    if let Some((SERVER_TUN_IP, CLIENT_TUN_IP, 0x2222, reply_seq)) =
                        parse_icmp_echo_reply(&pkt)
                    {
                        replies.push(reply_seq);
                    }
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        let deadline = Instant::now() + Duration::from_secs(6);
        while replies.len() < 10 && Instant::now() < deadline {
            let poll = client.poll(clock.now_us()).expect("poll replies");
            for pkt in poll.delivered {
                if let Some((SERVER_TUN_IP, CLIENT_TUN_IP, 0x2222, seq)) =
                    parse_icmp_echo_reply(&pkt)
                {
                    replies.push(seq);
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        replies.sort_unstable();
        assert_eq!(replies, (1..=10).collect::<Vec<_>>());

        let m_both = client.metrics(clock.now_us());
        assert!(
            m_both.paths.iter().all(|p| p.scheduled_packets > 0),
            "expected both Windows UDP sockets to carry scheduled packets: {:?}",
            m_both.paths
        );

        // Confirm Kali server detected the replayed DATA UDP datagram in status.json.
        assert_eq!(
            relay.replayed_count(),
            1,
            "relay must have injected 1 replay"
        );
        let mut replayed_counted = false;
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let _ = client.poll(clock.now_us());
            let st = kali.read_status();
            if st["sessions"]
                .as_array()
                .and_then(|s| s.first())
                .and_then(|s| s["replayed_packets"].as_u64())
                .unwrap_or(0)
                >= 1
            {
                replayed_counted = true;
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert!(
            replayed_counted,
            "Kali server did not record replayed UDP packet"
        );

        // Phase B: Block path 1 UDP socket -> heartbeat timeout triggers Dead, path 0 keeps flowing.
        relay.block_port(port1, true);
        let mut saw_dead = false;
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            let now = clock.now_us();
            let _ = client.poll(now);
            let m = client.metrics(now);
            if m.paths[1].health == HealthState::Dead {
                saw_dead = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(saw_dead, "path 1 did not time out to Dead after blackhole");
        assert_eq!(
            client.metrics(clock.now_us()).session_id,
            Some(initial_session)
        );

        // Send ICMP Echo over remaining path 0 while path 1 is Dead.
        let mut single_reply = false;
        client
            .send_data(
                build_icmp_echo_request(CLIENT_TUN_IP, SERVER_TUN_IP, 0x3333, 99),
                clock.now_us(),
            )
            .expect("send over path 0 while path 1 Dead");
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            let poll = client.poll(clock.now_us()).unwrap();
            if poll.delivered.iter().any(|pkt| {
                parse_icmp_echo_reply(pkt) == Some((SERVER_TUN_IP, CLIENT_TUN_IP, 0x3333, 99))
            }) {
                single_reply = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            single_reply,
            "remaining path 0 did not carry ICMP traffic while path 1 was Dead"
        );
        let p1_sent_while_dead = client.metrics(clock.now_us()).paths[1].scheduled_packets;

        // Unblock path 1 -> Dead path recovers to Ready in the same session!
        relay.block_port(port1, false);
        let mut recovered = false;
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            let now = clock.now_us();
            let _ = client.poll(now);
            let m = client.metrics(now);
            if m.paths[1].health == HealthState::Ready {
                assert_eq!(m.session_id, Some(initial_session));
                recovered = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            recovered,
            "path 1 did not recover to Ready against Kali: {:?}",
            client.metrics(clock.now_us()).paths
        );
        // Send enough bytes (> 1400-byte WDRR quantum) that Path 0 exhausts its remaining
        // deficit credit and WDRR advances rounds onto recovered Path 1, checking replies too.
        let mut recovered_replies = 0usize;
        for seq in 200..224u16 {
            let mut big_icmp = build_icmp_echo_request(CLIENT_TUN_IP, SERVER_TUN_IP, 0x4444, seq);
            // Resize payload to 500 bytes and recompute IPv4 + ICMP checksums cleanly.
            let payload_len = 500usize;
            big_icmp.resize(20 + 8 + payload_len, (seq & 0xff) as u8);
            let total_len = big_icmp.len() as u16;
            big_icmp[2..4].copy_from_slice(&total_len.to_be_bytes());
            big_icmp[10..12].copy_from_slice(&[0, 0]);
            let ip_csum = inet_checksum(&big_icmp[..20]);
            big_icmp[10..12].copy_from_slice(&ip_csum.to_be_bytes());
            big_icmp[22..24].copy_from_slice(&[0, 0]);
            let icmp_csum = inet_checksum(&big_icmp[20..]);
            big_icmp[22..24].copy_from_slice(&icmp_csum.to_be_bytes());

            if let Ok(sent_poll) = client.send_data(big_icmp, clock.now_us()) {
                recovered_replies += sent_poll
                    .delivered
                    .iter()
                    .filter(|pkt| parse_icmp_echo_reply(pkt).is_some_and(|r| r.2 == 0x4444))
                    .count();
            }
            if let Ok(poll) = client.poll(clock.now_us()) {
                recovered_replies += poll
                    .delivered
                    .iter()
                    .filter(|pkt| parse_icmp_echo_reply(pkt).is_some_and(|r| r.2 == 0x4444))
                    .count();
            }
            thread::sleep(Duration::from_millis(5));
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while recovered_replies < 24 && Instant::now() < deadline {
            if let Ok(poll) = client.poll(clock.now_us()) {
                recovered_replies += poll
                    .delivered
                    .iter()
                    .filter(|pkt| parse_icmp_echo_reply(pkt).is_some_and(|r| r.2 == 0x4444))
                    .count();
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            recovered_replies, 24,
            "expected all post-recovery ICMP replies"
        );
        assert!(
            client.metrics(clock.now_us()).paths[1].scheduled_packets > p1_sent_while_dead,
            "recovered path 1 did not resume carrying scheduled packets"
        );
        let _ = client.disconnect(clock.now_us());
        drop(client);
        drop(relay);

        // Phase C: Direct two-socket Windows -> Kali server crash/restart & client reconnection (no relay).
        let mut direct_client = UdpClient::from_sockets(
            make_two_path_engine(&client_keypair, server_pub, psk, wsl_if_index, win_wsl_ip),
            kali.listen_addr,
            bind_two_wsl_sockets(win_wsl_ip),
        )
        .expect("bind direct Windows sockets");
        direct_client.start(clock.now_us()).expect("start direct");
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let now = clock.now_us();
            let _ = direct_client.poll(now);
            let m = direct_client.metrics(now);
            if direct_client.connection_state() == ConnectionState::Connected
                && m.paths.len() == 2
                && m.paths.iter().all(|p| p.heartbeat_successes >= 1)
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(direct_client.connection_state(), ConnectionState::Connected);
        let session_before_restart = direct_client
            .metrics(clock.now_us())
            .session_id
            .expect("session before restart");

        // Kill Kali server (first graceful TERM -> SESSION_CLOSE, then abrupt KILL -> heartbeat timeout)
        // and verify client automatically reconnects across both restart modes.
        let mut session_after_graceful = None;
        let mut session_after_crash = None;
        for (signal, ping_seq) in [("TERM", 1u16), ("KILL", 2u16)] {
            let prev_session = direct_client
                .metrics(clock.now_us())
                .session_id
                .expect("active session before restart");
            let _ = kali.stop_signal(signal);
            if signal == "TERM" {
                let mut saw_disconnected = false;
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    let _ = direct_client.poll(clock.now_us());
                    if direct_client.connection_state() != ConnectionState::Connected {
                        saw_disconnected = true;
                        break;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                assert!(saw_disconnected, "client stayed Connected after TERM");
            }

            kali.spawn_daemon("mlwin1");
            let mut reconnected = None;
            let deadline = Instant::now() + Duration::from_secs(12);
            while Instant::now() < deadline {
                let now = clock.now_us();
                let _ = direct_client.poll(now);
                let m = direct_client.metrics(now);
                if direct_client.connection_state() == ConnectionState::Connected
                    && m.session_id.is_some_and(|s| s != prev_session)
                    && m.paths.len() == 2
                    && m.paths.iter().all(|p| p.health == HealthState::Ready)
                {
                    reconnected = m.session_id;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            let new_sid = reconnected.unwrap_or_else(|| {
                panic!("Windows client did not reconnect after Kali {signal} restart")
            });
            if signal == "TERM" {
                session_after_graceful = Some(new_sid);
            } else {
                session_after_crash = Some(new_sid);
            }

            direct_client
                .send_data(
                    build_icmp_echo_request(CLIENT_TUN_IP, SERVER_TUN_IP, 0x5555, ping_seq),
                    clock.now_us(),
                )
                .unwrap();
            let mut post_reply = false;
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                let poll = direct_client.poll(clock.now_us()).unwrap();
                if poll.delivered.iter().any(|pkt| {
                    parse_icmp_echo_reply(pkt)
                        == Some((SERVER_TUN_IP, CLIENT_TUN_IP, 0x5555, ping_seq))
                }) {
                    post_reply = true;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                post_reply,
                "no ICMP reply after {signal} server restart reconnection"
            );
        }

        let _ = direct_client.disconnect(clock.now_us());
        let exit_code = kali.stop_signal("TERM");
        println!(
            "WIN_TWO_SOCKET_KALI_OK: initial_session={initial_session:#x} before_restart={session_before_restart:#x} after_term={:#x} after_kill={:#x} p0_pkts={} p1_pkts={} exit={exit_code:?}",
            session_after_graceful.unwrap(),
            session_after_crash.unwrap(),
            m_both.paths[0].scheduled_packets,
            m_both.paths[1].scheduled_packets,
        );
    }
}
