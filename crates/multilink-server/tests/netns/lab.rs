//! Three connected network namespaces.
//!
//! ```text
//! client --link0 (10.10.1.0/24)-- server --wan0 (10.20.0.0/24)-- internet
//!        \-link1 (10.10.2.0/24)-/  10.99.0.1
//! ```

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use multilink_proto::handshake::StaticKeypair;
use multilink_proto::{Psk, generate_static_keypair};
use multilink_server::keys::{encode_key, write_secret};
use nix::sched::{CloneFlags, setns};
use serde_json::Value;

pub const SERVER_OUTER: Ipv4Addr = Ipv4Addr::new(10, 99, 0, 1);
pub const SERVER_INNER: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);
pub const CLIENT_INNER: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 2);
pub const INTERNET: Ipv4Addr = Ipv4Addr::new(10, 20, 0, 2);
pub const WAN_ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 20, 0, 1);

#[derive(Clone, Copy)]
pub struct LinkSpeed {
    mbps: u32,
    delay_ms: u32,
    loss_percent: u32,
}

impl LinkSpeed {
    pub fn new(mbps: u32, delay_ms: u32) -> Self {
        Self {
            mbps,
            delay_ms,
            loss_percent: 0,
        }
    }

    pub fn loss_percent(mut self, loss_percent: u32) -> Self {
        self.loss_percent = loss_percent;
        self
    }

    pub fn bps(self) -> u64 {
        u64::from(self.mbps) * 1_000_000
    }

    pub fn rtt_us(self) -> u64 {
        u64::from(self.delay_ms) * 2_000
    }

    fn netem(self) -> String {
        // Room for 50 ms of full-size packets, like a small router.
        let limit = (self.mbps * 50 * 1_000 / 8 / 1_500).max(20);
        // The limit also counts packets that are only being delayed.
        let limit = limit + self.mbps * self.delay_ms * 1_000 / 8 / 1_500;
        format!(
            "netem rate {}mbit delay {}ms loss {}% limit {limit}",
            self.mbps, self.delay_ms, self.loss_percent
        )
    }
}

pub struct Lab {
    prefix: String,
    folder: PathBuf,
    pub speeds: [LinkSpeed; 2],
    pub client_key: StaticKeypair,
    pub server_key: StaticKeypair,
    pub psk: Psk,
}

pub struct Transfer {
    pub mbps: f64,
    pub longest_pause: Duration,
    /// Address of the sender, as the receiver sees it.
    pub seen_from: Ipv4Addr,
}

impl Lab {
    pub fn new(name: &str, speeds: [LinkSpeed; 2]) -> Self {
        let prefix = format!("mltest-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(&prefix);
        fs::create_dir_all(&folder).unwrap();
        let lab = Self {
            prefix,
            folder,
            speeds,
            client_key: generate_static_keypair().unwrap(),
            server_key: generate_static_keypair().unwrap(),
            psk: Psk::generate().unwrap(),
        };
        let (client, server, internet) = (
            lab.space("client"),
            lab.space("server"),
            lab.space("internet"),
        );
        for space in [&client, &server, &internet] {
            run(&format!("ip netns add {space}"));
            run(&format!("ip -n {space} link set lo up"));
        }
        run(&format!(
            "ip -n {server} address add {SERVER_OUTER}/32 dev lo"
        ));
        for (link, speed) in speeds.into_iter().enumerate() {
            let net = format!("10.10.{}", link + 1);
            run(&format!(
                "ip link add link{link} netns {client} type veth peer name link{link} netns {server}"
            ));
            for (space, host) in [(&client, 2), (&server, 1)] {
                run(&format!(
                    "ip -n {space} address add {net}.{host}/24 dev link{link}"
                ));
                run(&format!("ip -n {space} link set link{link} up"));
                run(&format!(
                    "tc -n {space} qdisc add dev link{link} root {}",
                    speed.netem()
                ));
            }
            // Each link has its own way to the server's one address.
            let table = 100 + link;
            run(&format!(
                "ip -n {client} rule add from {net}.2 table {table}"
            ));
            run(&format!(
                "ip -n {client} route add default via {net}.1 table {table}"
            ));
        }
        run(&format!(
            "ip link add wan0 netns {server} type veth peer name wan0 netns {internet}"
        ));
        for (space, address) in [(&server, WAN_ADDRESS), (&internet, INTERNET)] {
            run(&format!("ip -n {space} address add {address}/24 dev wan0"));
            run(&format!("ip -n {space} link set wan0 up"));
        }
        // Enough for the direct route test: the internet could answer clients.
        run(&format!(
            "ip -n {internet} route add 10.77.0.0/24 via {WAN_ADDRESS}"
        ));
        run(&format!(
            "ip netns exec {server} sh -c 'echo 0 > /proc/sys/net/ipv4/ip_forward'"
        ));
        lab.network_script(&["apply", "--wan", "wan0", "--yes"]);
        lab.write_config();
        lab
    }

    fn write_config(&self) {
        write_secret(
            &self.folder.join("server.key"),
            self.server_key.private.as_bytes(),
        )
        .unwrap();
        write_secret(&self.folder.join("psk.key"), self.psk.as_bytes()).unwrap();
        let config = include_str!("../../server.example.toml")
            .replace("0.0.0.0:51820", &format!("{SERVER_OUTER}:51820"))
            .replace("\"laptop\"", "\"test\"")
            .replace(
                "REPLACE_WITH_CLIENT_PUBLIC_KEY",
                &encode_key(self.client_key.public.as_bytes()),
            );
        fs::write(self.folder.join("server.toml"), config).unwrap();
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    pub fn space(&self, role: &str) -> String {
        format!("{}-{role}", self.prefix)
    }

    /// Run code in a namespace, on a thread of its own.
    pub fn spawn_in<T: Send + 'static>(
        &self,
        role: &str,
        code: impl FnOnce() -> T + Send + 'static,
    ) -> JoinHandle<T> {
        let path = format!("/run/netns/{}", self.space(role));
        std::thread::spawn(move || {
            setns(File::open(path).unwrap(), CloneFlags::CLONE_NEWNET).unwrap();
            code()
        })
    }

    pub fn network_script(&self, arguments: &[&str]) {
        let script = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/linux/server-network.sh"
        );
        let output = Command::new("ip")
            .args(["netns", "exec", &self.space("server"), "sh", script])
            .args(arguments)
            .env("MULTILINK_STATE_DIR", &self.folder)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    pub fn start_server(&self) -> Server {
        let log = File::options()
            .create(true)
            .append(true)
            .open(self.folder.join("server.log"))
            .unwrap();
        let child = Command::new("ip")
            .args(["netns", "exec", &self.space("server")])
            .arg(env!("CARGO_BIN_EXE_multilink-server"))
            .arg("run")
            .arg(self.folder.join("server.toml"))
            .stderr(log)
            .spawn()
            .unwrap();
        let server = Server(child);
        let limit = Instant::now() + Duration::from_secs(5);
        while !self.server_has_interface() {
            assert!(Instant::now() < limit, "{}", self.server_log());
            std::thread::sleep(Duration::from_millis(10));
        }
        server
    }

    pub fn server_log(&self) -> String {
        fs::read_to_string(self.folder.join("server.log")).unwrap_or_default()
    }

    pub fn server_has_interface(&self) -> bool {
        succeeds(&format!(
            "ip -n {} link show multilink0",
            self.space("server")
        ))
    }

    /// The status file, after giving the server time to write a new one.
    pub fn status(&self) -> Value {
        std::thread::sleep(Duration::from_millis(1_100));
        serde_json::from_slice(&fs::read(self.folder.join("status.json")).unwrap()).unwrap()
    }

    pub fn block_link(&self, link: usize, blocked: bool) {
        let netem = if blocked {
            "netem loss 100%".to_owned()
        } else {
            self.speeds[link].netem()
        };
        for role in ["client", "server"] {
            run(&format!(
                "tc -n {} qdisc replace dev link{link} root {netem}",
                self.space(role)
            ));
        }
    }

    pub fn set_link_mtu(&self, link: usize, mtu: u16) {
        for role in ["client", "server"] {
            run(&format!(
                "ip -n {} link set link{link} mtu {mtu}",
                self.space(role)
            ));
        }
    }

    /// Send bytes over one TCP connection and compare every byte.
    fn transfer(&self, to_internet: bool, len: usize, limit: Duration) -> JoinHandle<Transfer> {
        let (ready, address) = std::sync::mpsc::channel();
        let internet = self.spawn_in("internet", move || {
            let listener = TcpListener::bind((INTERNET, 0)).unwrap();
            ready.send(listener.local_addr().unwrap()).unwrap();
            let (stream, peer) = listener.accept().unwrap();
            stream.set_read_timeout(Some(limit)).unwrap();
            let received = move_bytes(stream, !to_internet, len, limit);
            (received, peer)
        });
        let address: SocketAddr = address.recv().unwrap();
        let client = self.spawn_in("client", move || {
            let stream = TcpStream::connect_timeout(&address, Duration::from_secs(10)).unwrap();
            stream.set_read_timeout(Some(limit)).unwrap();
            move_bytes(stream, to_internet, len, limit)
        });
        std::thread::spawn(move || {
            let sent_or_received = client.join().unwrap();
            let (at_internet, peer) = internet.join().unwrap();
            let received = if to_internet {
                at_internet
            } else {
                sent_or_received
            };
            let IpAddr::V4(seen_from) = peer.ip() else {
                panic!("not IPv4");
            };
            Transfer {
                mbps: len as f64 * 8.0 / received.0.as_micros() as f64,
                longest_pause: received.1,
                seen_from,
            }
        })
    }

    pub fn start_transfer_down(&self, len: usize, limit: Duration) -> JoinHandle<Transfer> {
        self.transfer(false, len, limit)
    }

    pub fn transfer_down(&self, len: usize, limit: Duration) -> Transfer {
        self.transfer(false, len, limit).join().unwrap()
    }

    pub fn transfer_up(&self, len: usize, limit: Duration) -> Transfer {
        self.transfer(true, len, limit).join().unwrap()
    }

    pub fn server_receive_buffer(&self) -> usize {
        let sockets = run(&format!(
            "ip netns exec {} ss -Huanm sport = :51820",
            self.space("server")
        ));
        let (_, size) = sockets.split_once(",rb").unwrap();
        size.split(',').next().unwrap().parse().unwrap()
    }

    pub fn client_can_ping(&self, address: Ipv4Addr) -> bool {
        succeeds(&format!(
            "ip netns exec {} ping -c 2 -W 2 {address}",
            self.space("client")
        ))
    }

    pub fn client_can_open_server_port(&self) -> bool {
        let (_listener, port) = self
            .spawn_in("server", || {
                let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
                let port = listener.local_addr().unwrap().port();
                (listener, port)
            })
            .join()
            .unwrap();
        self.can_open("client", SocketAddr::from((SERVER_INNER, port)))
    }

    pub fn internet_can_reach_client(&self) -> bool {
        let (_listener, port) = self
            .spawn_in("client", || {
                let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
                let port = listener.local_addr().unwrap().port();
                (listener, port)
            })
            .join()
            .unwrap();
        self.can_open("internet", SocketAddr::from((CLIENT_INNER, port)))
    }

    fn can_open(&self, role: &str, address: SocketAddr) -> bool {
        self.spawn_in(role, move || {
            TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_ok()
        })
        .join()
        .unwrap()
    }

    pub fn forwarding(&self) -> String {
        self.server_output("cat /proc/sys/net/ipv4/ip_forward")
    }

    pub fn nft_tables(&self) -> String {
        self.server_output("nft list tables")
    }

    fn server_output(&self, command: &str) -> String {
        run(&format!("ip netns exec {} {command}", self.space("server")))
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("server log:\n{}", self.server_log());
        }
        for role in ["client", "server", "internet"] {
            succeeds(&format!("ip netns delete {}", self.space(role)));
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

pub struct Server(Child);

impl Server {
    /// Ask the server to stop and check that it ends without an error.
    pub fn stop(&mut self) {
        run(&format!("kill -TERM {}", self.0.id()));
        assert!(self.0.wait().unwrap().success());
    }

    pub fn kill(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn pattern(position: usize) -> u8 {
    (position.wrapping_mul(31) ^ (position >> 8)) as u8
}

/// Returns the duration and the longest time without progress.
fn move_bytes(
    mut stream: TcpStream,
    send: bool,
    len: usize,
    limit: Duration,
) -> (Duration, Duration) {
    let started = Instant::now();
    if send {
        let data: Vec<u8> = (0..len).map(pattern).collect();
        stream.write_all(&data).unwrap();
        // Wait until the other side has read everything.
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let _ = stream.read(&mut [0]);
        return (started.elapsed(), Duration::ZERO);
    }
    let mut buffer = vec![0; 65_536];
    let (mut position, mut longest_pause) = (0, Duration::ZERO);
    let mut last = Instant::now();
    while position < len {
        assert!(
            started.elapsed() < limit,
            "only {position} of {len} bytes in time"
        );
        let count = match stream.read(&mut buffer) {
            Ok(0) => panic!("connection closed after {position} bytes"),
            Ok(count) => count,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => panic!("{error} after {position} bytes"),
        };
        longest_pause = longest_pause.max(last.elapsed());
        last = Instant::now();
        for (offset, &byte) in buffer[..count].iter().enumerate() {
            assert_eq!(byte, pattern(position + offset), "wrong byte");
        }
        position += count;
    }
    (started.elapsed(), longest_pause)
}

fn command(line: &str) -> Command {
    let mut command = Command::new("sh");
    command.args(["-c", line]).stdin(Stdio::null());
    command
}

pub fn run(line: &str) -> String {
    let output = command(line).output().unwrap();
    assert!(output.status.success(), "{line}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

pub fn succeeds(line: &str) -> bool {
    command(line).output().unwrap().status.success()
}
