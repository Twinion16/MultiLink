//! A small Linux client: the real client engine, two sockets, one TUN device.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use multilink_engine::{
    ClientConfig, ClientEngine, ClientPathConfig, ClientUdpPoll, ConnectionState, PacketDevice,
    UdpClient,
};
use multilink_proto::{HealthState, InitiatorConfig};
use multilink_server::clock::Clock;
use multilink_server::config::Tunnel;
use multilink_server::linux::tun::Tun;
use nix::poll::{PollFd, PollFlags, ppoll};
use nix::sys::time::TimeSpec;

use crate::lab::{CLIENT_INNER, Lab, SERVER_OUTER, run, unix_ms};

const VIEW_INTERVAL_US: u64 = 20_000;

/// What the tests can see of the running client.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub session: Option<u64>,
    pub mtu: Option<u16>,
    pub usable_paths: usize,
    /// Packets that this session sent over each link.
    pub sent: Vec<u64>,
}

pub struct Client {
    view: Arc<Mutex<View>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    pub fn connect(lab: &Lab) -> Self {
        Self::connect_with_mtu(lab, [1_400, 1_400])
    }

    /// Connect with the largest inner packet that fits each link.
    pub fn connect_with_mtu(lab: &Lab, mtu: [u16; 2]) -> Self {
        let identity =
            InitiatorConfig::new(&lab.client_key, lab.server_key.public, lab.psk.clone());
        let paths = (0..2u8)
            .map(|id| {
                let speed = lab.speeds[usize::from(id)];
                let mut path = ClientPathConfig::new(id, speed.bps(), speed.rtt_us());
                path.mtu = mtu[usize::from(id)];
                path
            })
            .collect();
        let config = ClientConfig::new(identity, "netns", paths);
        let view = Arc::new(Mutex::new(View::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = (view.clone(), stop.clone());
        let thread = lab.spawn_in("client", move || drive(config, &shared.0, &shared.1));
        let client = Self {
            view,
            stop,
            thread: Some(thread),
        };
        client.wait_for("a connection", Duration::from_secs(5), |view| {
            view.usable_paths == 2
        });
        // The heartbeat has to confirm the paths on the other side as well.
        std::thread::sleep(Duration::from_millis(100));
        client
    }

    pub fn view(&self) -> View {
        self.view.lock().unwrap().clone()
    }

    pub fn session(&self) -> Option<u64> {
        self.view().session
    }

    pub fn wait_for(&self, what: &str, limit: Duration, done: impl Fn(&View) -> bool) {
        let limit = Instant::now() + limit;
        while !done(&self.view()) {
            assert!(Instant::now() < limit, "no {what}: {:?}", self.view());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn drive(config: ClientConfig, view: &Mutex<View>, stop: &AtomicBool) {
    let mut tun = Tun::create(&Tunnel {
        interface: "tunnel0".to_owned(),
        address: CLIENT_INNER,
        prefix_len: 24,
        mtu: 1_400,
    })
    .unwrap();
    run("ip route add 10.20.0.0/24 dev tunnel0");
    let sockets: Vec<_> = (1..=2)
        .map(|link| UdpSocket::bind((Ipv4Addr::new(10, 10, link, 2), 0)).unwrap())
        .collect();
    let engine = ClientEngine::new(config).unwrap();
    let server = SocketAddr::from((SERVER_OUTER, 51820));
    let mut client = UdpClient::from_sockets(engine, server, (0..).zip(sockets).collect()).unwrap();
    let clock = Clock::start();
    let mut device_mtu = 1_400;
    let mut next_view_us = 0;
    let mut last_health: Vec<(u8, HealthState)> = Vec::new();
    client.start(clock.now_us()).unwrap();
    while !stop.load(Ordering::Relaxed) {
        let now = clock.now_us();
        let deliver = |poll: ClientUdpPoll, tun: &mut Tun| {
            for packet in poll.delivered {
                tun.write_packet(&packet).unwrap();
            }
        };
        deliver(client.poll(now).unwrap(), &mut tun);
        for _ in 0..256 {
            let Ok(packet) = tun.read_packet() else {
                break;
            };
            // Without a session, or while the MTU changes, packets are lost.
            if let Ok(poll) = client.send_data(packet, now) {
                deliver(poll, &mut tun);
            }
        }
        if now >= next_view_us {
            next_view_us = now + VIEW_INTERVAL_US;
            let metrics = client.metrics(now);
            let health: Vec<(u8, HealthState)> = metrics
                .paths
                .iter()
                .map(|path| (path.path_id, path.health))
                .collect();
            if health != last_health && !last_health.is_empty() {
                for (path_id, state) in &health {
                    match last_health.iter().find(|(id, _)| id == path_id) {
                        Some((_, old)) if old == state => {}
                        Some((_, old)) => println!(
                            "DIAG client_health unix_ms={} path={path_id} from={old:?} to={state:?}",
                            unix_ms()
                        ),
                        None => println!(
                            "DIAG client_health unix_ms={} path={path_id} from=none to={state:?}",
                            unix_ms()
                        ),
                    }
                }
                for (path_id, old) in &last_health {
                    if !health.iter().any(|(id, _)| id == path_id) {
                        println!(
                            "DIAG client_health unix_ms={} path={path_id} from={old:?} to=gone",
                            unix_ms()
                        );
                    }
                }
            }
            last_health = health;
            let connected = metrics.state == ConnectionState::Connected;
            let usable = |health| matches!(health, HealthState::Ready | HealthState::Degraded);
            let new = View {
                sent: metrics.paths.iter().map(|p| p.scheduled_packets).collect(),
                session: metrics.session_id.filter(|_| connected),
                mtu: client.mtu(),
                usable_paths: metrics
                    .paths
                    .iter()
                    .filter(|path| connected && usable(path.health))
                    .count(),
            };
            if let Some(mtu) = new.mtu
                && mtu != device_mtu
            {
                run(&format!("ip link set tunnel0 mtu {mtu}"));
                device_mtu = mtu;
            }
            *view.lock().unwrap() = new;
        }
        let next = client.next_timer_us().unwrap_or(now).min(next_view_us);
        let timeout = Duration::from_micros(next.saturating_sub(clock.now_us()).min(20_000));
        let mut fds: Vec<_> = client
            .sockets()
            .map(|(_, socket)| socket.as_fd())
            .chain([tun.wait_fd().unwrap()])
            .map(|fd| PollFd::new(fd, PollFlags::POLLIN))
            .collect();
        let _ = ppoll(&mut fds, Some(TimeSpec::from(timeout)), None);
    }
    let _ = client.disconnect(clock.now_us());
}
