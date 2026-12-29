//! The parts that need Linux: tunnel device, signals and waiting.

pub mod tun;

use std::io;
use std::net::UdpSocket;
use std::os::fd::AsFd;
use std::time::Duration;

use anyhow::{Context, Result};
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, ppoll};
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};
use nix::sys::socket::{setsockopt, sockopt};
use nix::sys::time::TimeSpec;

use crate::clock::Clock;
use crate::config::Settings;
use crate::service::Service;
use tun::Tun;

/// The usual Linux default holds about 90 full packets, 20 ms at 50 Mbps.
const RECEIVE_BUFFER_BYTES: usize = 4 << 20;

/// Run the server until SIGTERM or SIGINT.
pub fn run(settings: Settings) -> Result<()> {
    let mut signals = SigSet::empty();
    signals.add(Signal::SIGTERM);
    signals.add(Signal::SIGINT);
    signals.thread_block()?;
    let signals = SignalFd::with_flags(&signals, SfdFlags::SFD_NONBLOCK | SfdFlags::SFD_CLOEXEC)?;

    let mut socket = UdpSocket::bind(settings.listen)
        .with_context(|| format!("cannot listen on UDP {}", settings.listen))?;
    // CAP_NET_ADMIN, which the tunnel device needs too, lifts the system limit.
    setsockopt(&socket, sockopt::RcvBufForce, &RECEIVE_BUFFER_BYTES)
        .context("cannot enlarge the UDP receive buffer (needs CAP_NET_ADMIN)")?;
    let mut device = Tun::create(&settings.tunnel).with_context(|| {
        format!(
            "cannot create tunnel device '{}' (needs CAP_NET_ADMIN)",
            settings.tunnel.interface
        )
    })?;
    let mut settings = settings;
    loop {
        let clock = Clock::start();
        let mut service = Service::new(settings, socket, device, io::stderr(), clock.now_us())?;
        match serve(&mut service, &clock, &signals) {
            Ok(Stopped::BySignal) => {
                return service.shutdown("signal", clock.now_us());
            }
            Ok(Stopped::ByClock) => {
                service.end_sessions("system time changed", clock.now_us());
                (settings, socket, device) = service.into_parts()?;
            }
            Err(error) => {
                let _ = service.shutdown("error", clock.now_us());
                return Err(error);
            }
        }
    }
}

enum Stopped {
    BySignal,
    ByClock,
}

fn serve(
    service: &mut Service<Tun, io::Stderr>,
    clock: &Clock,
    signals: &SignalFd,
) -> Result<Stopped> {
    loop {
        if clock.is_wrong() {
            return Ok(Stopped::ByClock);
        }
        service.turn(clock.now_us())?;
        let wait_us = service.next_turn_us().saturating_sub(clock.now_us());
        let ready = |fd| PollFd::new(fd, PollFlags::POLLIN);
        let mut fds = [
            ready(signals.as_fd()),
            ready(service.socket().as_fd()),
            ready(service.device().wait_fd()?),
        ];
        let timeout = TimeSpec::from(Duration::from_micros(wait_us));
        match ppoll(&mut fds, Some(timeout), None) {
            Ok(_) | Err(Errno::EINTR) => {}
            Err(error) => return Err(error.into()),
        }
        if signals.read_signal()?.is_some() {
            return Ok(Stopped::BySignal);
        }
    }
}
