//! Virtual-clock link model connecting a real client and server engine.
//! Every result produced with it is simulated.
#![allow(dead_code)]

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::net::SocketAddr;

use multilink_engine::{
    ClientConfig, ClientEngine, ClientEvent, ClientOutput, ClientPathConfig, ConnectionState,
    InnerAddressing, ServerConfig, ServerEngine, ServerEvent, ServerOutput,
};
use multilink_proto::{InitiatorConfig, Psk, ResponderConfig, generate_static_keypair};

pub const SECOND: u64 = 1_000_000;
const STEP_US: u64 = 500;
const START_US: u64 = 1_000 * SECOND;
const UDP_IPV4_OVERHEAD: u64 = 28;

/// Symmetric link. `bps == 0` means unlimited bandwidth.
#[derive(Clone)]
pub struct Link {
    pub up: bool,
    /// Lose everything in one direction: client to server, server to client.
    pub blocked: [bool; 2],
    pub port: u16,
    pub loss_ppm: u32,
    /// Datagrams offered to the link: client to server, server to client.
    pub offered: [u64; 2],
    /// Largest datagram offered in each direction.
    pub largest: [usize; 2],
    pub bps: u64,
    pub delay_us: u64,
    /// Optional one-way extra delay drawn deterministically per datagram.
    pub jitter_us: u64,
    max_queue_us: u64,
    /// Nothing arrives before this time: a radio stall that ends in a burst.
    pub hold_until: u64,
    pub busy_until: [u64; 2],
}

impl Link {
    pub fn new(mbps: u64, delay_ms: u64) -> Self {
        Self {
            up: true,
            blocked: [false; 2],
            port: 0,
            loss_ppm: 0,
            offered: [0; 2],
            largest: [0; 2],
            bps: mbps * 1_000_000,
            delay_us: delay_ms * 1_000,
            jitter_us: 0,
            max_queue_us: 100_000,
            hold_until: 0,
            busy_until: [0; 2],
        }
    }

    pub fn loss_ppm(mut self, loss_ppm: u32) -> Self {
        self.loss_ppm = loss_ppm;
        self
    }

    /// Adds a deterministic 0..=`jitter_us` one-way delay to each datagram.
    pub fn jitter_us(mut self, jitter_us: u64) -> Self {
        self.jitter_us = jitter_us;
        self
    }

    /// Longest time a datagram may wait in the queue of a limited link.
    pub fn queue_ms(mut self, queue_ms: u64) -> Self {
        self.max_queue_us = queue_ms * 1_000;
        self
    }

    fn arrival(&mut self, direction: usize, len: usize, now: u64, random: u64) -> Option<u64> {
        if !self.up || self.blocked[direction] || random % 1_000_000 < u64::from(self.loss_ppm) {
            return None;
        }
        // High bits are independent of the low bits used by the loss draw.
        let jitter_extra = if self.jitter_us == 0 {
            0
        } else {
            (random / 1_000_000) % (self.jitter_us + 1)
        };
        if self.bps == 0 {
            return Some((now + self.delay_us + jitter_extra).max(self.hold_until));
        }
        let start = self.busy_until[direction].max(now);
        if start - now > self.max_queue_us {
            return None;
        }
        let bits = (len as u64 + UDP_IPV4_OVERHEAD) * 8;
        self.busy_until[direction] = start + bits * SECOND / self.bps;
        Some((self.busy_until[direction] + self.delay_us + jitter_extra).max(self.hold_until))
    }
}

type InFlight = Reverse<(u64, u64, bool, u8, u16, Vec<u8>)>;

pub struct Net {
    pub client: ClientEngine,
    pub server: ServerEngine,
    pub links: Vec<Link>,
    pub now: u64,
    pub server_rx: Vec<(u64, usize)>,
    pub client_rx: Vec<(u64, usize)>,
    /// Time from sending to delivery of every upload packet.
    pub upload_delay: Vec<u64>,
    pub client_events: Vec<ClientEvent>,
    pub server_events: Vec<ServerEvent>,
    in_flight: BinaryHeap<InFlight>,
    order: u64,
    pub random: u64,
}

pub fn path(path_id: u8, mbps: u64, rtt_ms: u64) -> ClientPathConfig {
    ClientPathConfig::new(path_id, mbps * 1_000_000, rtt_ms * 1_000)
}

pub fn configs(paths: Vec<ClientPathConfig>) -> (ClientConfig, ServerConfig) {
    let client = generate_static_keypair().unwrap();
    let server = generate_static_keypair().unwrap();
    let psk = Psk::from_bytes([7; 32]);
    (
        ClientConfig::new(
            InitiatorConfig::new(&client, server.public, psk.clone()),
            "client",
            paths,
        ),
        ServerConfig::new(
            ResponderConfig::new(&server, vec![client.public], psk),
            InnerAddressing::Unchecked,
            "server",
        ),
    )
}

impl Net {
    pub fn new(client: ClientConfig, server: ServerConfig, mut links: Vec<Link>) -> Self {
        for (index, link) in links.iter_mut().enumerate() {
            link.port = 40_000 + index as u16;
        }
        Self {
            client: ClientEngine::new(client).unwrap(),
            server: ServerEngine::new(server).unwrap(),
            links,
            now: START_US,
            server_rx: Vec::new(),
            client_rx: Vec::new(),
            upload_delay: Vec::new(),
            client_events: Vec::new(),
            server_events: Vec::new(),
            in_flight: BinaryHeap::new(),
            order: 0,
            random: 0x9E37_79B9_7F4A_7C15,
        }
    }

    fn random(&mut self) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }

    fn transmit(&mut self, to_server: bool, index: usize, datagram: Vec<u8>) {
        let random = self.random();
        let port = self.links[index].port;
        let direction = usize::from(!to_server);
        self.links[index].offered[direction] += 1;
        let largest = &mut self.links[index].largest[direction];
        *largest = (*largest).max(datagram.len());
        if let Some(at) = self.links[index].arrival(direction, datagram.len(), self.now, random) {
            self.order += 1;
            self.in_flight.push(Reverse((
                at,
                self.order,
                to_server,
                index as u8,
                port,
                datagram,
            )));
        }
    }

    pub fn client_output(&mut self, output: ClientOutput) {
        for data in output.delivered {
            self.client_rx.push((self.now, data.len()));
        }
        self.client_events.extend(output.events);
        for outbound in output.outbound {
            self.transmit(true, usize::from(outbound.path_id), outbound.datagram);
        }
    }

    pub fn server_output(&mut self, output: ServerOutput) {
        for data in output.delivered {
            self.server_rx.push((self.now, data.payload.len()));
            if let Some(sent) = data.payload.first_chunk() {
                self.upload_delay
                    .push(self.now.saturating_sub(u64::from_be_bytes(*sent)));
            }
        }
        self.server_events.extend(output.events);
        for outbound in output.outbound {
            let port = outbound.destination.port();
            if let Some(index) = self.links.iter().position(|link| link.port == port) {
                self.transmit(false, index, outbound.datagram);
            }
        }
    }

    /// A packet that carries its sending time.
    fn stamped(&self, len: usize) -> Vec<u8> {
        let mut packet = vec![0; len.max(8)];
        packet[..8].copy_from_slice(&self.now.to_be_bytes());
        packet
    }

    fn step(&mut self) {
        self.now += STEP_US;
        while self
            .in_flight
            .peek()
            .is_some_and(|entry| entry.0.0 <= self.now)
        {
            let Reverse((_, _, to_server, index, port, datagram)) = self.in_flight.pop().unwrap();
            if to_server {
                let source = SocketAddr::from(([10, 0, 0, 1], port));
                let output = self
                    .server
                    .handle_datagram(source, &datagram, self.now)
                    .unwrap();
                self.server_output(output);
            } else if self.links[usize::from(index)].port == port {
                let output = self
                    .client
                    .handle_datagram(index, &datagram, self.now)
                    .unwrap();
                self.client_output(output);
            }
        }
        let output = self.client.tick(self.now).unwrap();
        self.client_output(output);
        let output = self.server.tick(self.now).unwrap();
        self.server_output(output);
    }

    pub fn run(&mut self, duration_us: u64) {
        let end = self.now + duration_us;
        while self.now < end {
            self.step();
        }
    }

    pub fn connect(&mut self) {
        let output = self.client.start(self.now).unwrap();
        self.client_output(output);
        let deadline = self.now + 5 * SECOND;
        while self.now < deadline && self.client.connection_state() != ConnectionState::Connected {
            self.step();
        }
        assert_eq!(self.client.connection_state(), ConnectionState::Connected);
        self.run(200_000);
    }

    fn send(&mut self, duration_us: u64, kbps: u64, len: usize, upload: bool) -> f64 {
        let started = self.now;
        let end = started + duration_us;
        let gap = len as f64 * 8_000.0 / kbps as f64;
        let mut next = self.now as f64;
        while self.now < end {
            self.step();
            while next <= self.now as f64 {
                next += gap;
                if upload {
                    // Data offered while disconnected is lost, as on a real tunnel.
                    if let Ok(output) = self.client.send_data(self.stamped(len), self.now) {
                        self.client_output(output);
                    }
                } else {
                    let session = self.server.session_ids()[0];
                    let output = self
                        .server
                        .send_data(session, vec![0; len], self.now)
                        .unwrap();
                    self.server_output(output);
                }
            }
        }
        let received = if upload {
            &self.server_rx
        } else {
            &self.client_rx
        };
        let bytes: usize = received
            .iter()
            .filter(|(at, _)| *at > started)
            .map(|(_, len)| len)
            .sum();
        bytes as f64 * 8.0 / duration_us as f64
    }

    /// Constant-rate client to server traffic. Returns delivered Mbps.
    pub fn upload(&mut self, duration_us: u64, kbps: u64, len: usize) -> f64 {
        self.send(duration_us, kbps, len, true)
    }

    /// Constant-rate server to client traffic. Returns delivered Mbps.
    pub fn download(&mut self, duration_us: u64, kbps: u64, len: usize) -> f64 {
        self.send(duration_us, kbps, len, false)
    }
}
