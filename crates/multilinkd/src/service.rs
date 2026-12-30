//! What the service does with a command, and the thread of its connection.
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use multilink_client::status::{self as client, StatusHandle};
use multilink_control::messages::{self, Path, Tunnel};
use multilink_control::{Caller, ErrorCode, Refusal, Request, Response, State, Status};
use multilink_engine::ShutdownHandle;
use serde_json::json;

use crate::log::Log;

/// How long a plan can be confirmed.
const PLAN_LIFETIME: Duration = Duration::from_secs(300);
/// Commands that read or change the network, per caller of any kind.
const MAX_REQUESTS: usize = 10;
const REQUEST_WINDOW: Duration = Duration::from_secs(10);

/// What connecting would do now, for the user to confirm. Two are equal if
/// nothing has changed in between.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub networks: Vec<String>,
    pub changes: Vec<String>,
    pub warnings: Vec<String>,
    /// Everything else that this plan depends on. Never shown.
    pub basis: String,
}

/// The part that knows about networks. Tests and the simulation replace it.
pub trait Platform: Send + Sync + 'static {
    fn is_simulated(&self) -> bool;

    /// Undo what an earlier run left behind.
    fn recover(&self) -> Result<(), Refusal>;

    /// Changes nothing, except that it undoes leftovers like `recover`.
    fn draft(&self) -> Result<Draft, Refusal>;

    /// Connect if `draft` is still true, and return at the end of the
    /// connection, with everything undone.
    fn run(&self, draft: &Draft, control: &Control) -> Result<(), Refusal>;
}

/// Connects a running connection with the service.
#[derive(Default)]
pub struct Control(Mutex<Running>);

#[derive(Default)]
struct Running {
    stopped: bool,
    client: Option<(StatusHandle, ShutdownHandle)>,
}

impl Control {
    fn lock(&self) -> MutexGuard<'_, Running> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Somebody wants to disconnect. Check this between slow steps.
    pub fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    /// The client is about to run. If it should not run any more, it stops
    /// at once.
    pub fn attach(&self, status: StatusHandle, shutdown: ShutdownHandle) -> std::io::Result<()> {
        let mut running = self.lock();
        let result = match running.stopped {
            true => shutdown.request_shutdown(),
            false => Ok(()),
        };
        running.client = Some((status, shutdown));
        result
    }

    pub(crate) fn stop(&self) -> std::io::Result<()> {
        let mut running = self.lock();
        running.stopped = true;
        match &running.client {
            Some((_, shutdown)) => shutdown.request_shutdown(),
            None => Ok(()),
        }
    }
}

struct Offer {
    id: String,
    draft: Draft,
    made: Instant,
}

#[derive(Default)]
struct Core {
    offer: Option<Offer>,
    requests: VecDeque<Instant>,
    /// The connection from the moment it was confirmed until it is undone.
    connection: Option<Arc<Control>>,
    worker: Option<JoinHandle<()>>,
    last_error: Option<Refusal>,
    closed: bool,
}

struct Inner {
    platform: Box<dyn Platform>,
    core: Mutex<Core>,
    log: Log,
}

/// Answers the commands. Dropping it disconnects and waits until everything
/// is undone.
pub struct Service(Arc<Inner>);

impl Service {
    /// Undoes first what an earlier run left behind. If that is not possible
    /// yet, the next connection tries it again.
    pub fn start(platform: impl Platform, log: Log) -> Self {
        let simulated = platform.is_simulated();
        log.event("info", "service_started", json!({ "simulated": simulated }));
        let mut core = Core::default();
        if let Err(refusal) = platform.recover() {
            let details = json!({ "reason": refusal.message });
            log.event("error", "recovery_failed", details);
            core.last_error = Some(refusal);
        }
        Self(Arc::new(Inner {
            platform: Box::new(platform),
            core: Mutex::new(core),
            log,
        }))
    }

    pub fn handle(&self, caller: Caller, request: Result<Request, Refusal>) -> Response {
        self.handle_at(caller, request, Instant::now())
    }

    fn handle_at(
        &self,
        caller: Caller,
        request: Result<Request, Refusal>,
        now: Instant,
    ) -> Response {
        let name = match &request {
            Ok(Request::Status {}) => "status",
            Ok(Request::Plan {}) => "plan",
            Ok(Request::Connect { .. }) => "connect",
            Ok(Request::Disconnect {}) => "disconnect",
            Err(_) => "unreadable",
        };
        let result = request.and_then(|request| match request {
            Request::Status {} => Ok(Response::Status(self.0.status())),
            Request::Plan {} => self.0.plan(now).map(Response::Plan),
            Request::Connect { plan_id, confirmed } => {
                self.connect(&plan_id, confirmed, now)?;
                Ok(Response::Status(self.0.status()))
            }
            Request::Disconnect {} => {
                self.0.disconnect()?;
                Ok(Response::Status(self.0.status()))
            }
        });
        let caller = match caller {
            Caller::Administrator => "administrator",
            Caller::User => "user",
        };
        let mut details = json!({ "command": name, "caller": caller });
        match &result {
            // Programs ask for the status all the time.
            Ok(Response::Status(_)) if name == "status" => {}
            Ok(_) => self.0.log.event("info", "command_accepted", details),
            Err(refusal) => {
                details["reason"] = json!(refusal.message);
                self.0.log.event("warning", "command_refused", details);
            }
        }
        result.unwrap_or_else(Response::Refused)
    }

    fn connect(&self, plan_id: &str, confirmed: bool, now: Instant) -> Result<(), Refusal> {
        if !confirmed {
            return Err(invalid("connecting needs a confirmed plan"));
        }
        let mut core = self.0.core();
        core.admit(now)?;
        let offer = core
            .offer
            .take_if(|offer| offer.id == plan_id)
            .ok_or_else(outdated)?;
        if now.saturating_duration_since(offer.made) > PLAN_LIFETIME {
            return Err(outdated());
        }
        let control = Arc::new(Control::default());
        let (inner, draft) = (Arc::clone(&self.0), offer.draft);
        let thread = std::thread::Builder::new().name("multilink-connection".into());
        // The new thread waits for the lock before it changes anything here.
        let worker = thread
            .spawn({
                let control = Arc::clone(&control);
                move || inner.run(&draft, &control)
            })
            .map_err(|error| internal(format!("cannot start a thread: {error}")))?;
        core.last_error = None;
        core.connection = Some(control);
        // The earlier thread has finished its work already.
        core.worker = Some(worker);
        Ok(())
    }

    /// Disconnect, wait until everything is undone and refuse new
    /// connections.
    pub fn close(&self) {
        let worker = {
            let mut core = self.0.core();
            core.closed = true;
            core.offer = None;
            core.worker.take()
        };
        let _ = self.0.disconnect();
        if let Some(worker) = worker {
            let _ = worker.join();
            self.0.log.event("info", "service_stopped", json!({}));
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(windows)]
impl multilink_control::pipe::Handler for Service {
    fn handle(&self, caller: Caller, request: Result<Request, Refusal>) -> Response {
        Service::handle(self, caller, request)
    }
}

impl Core {
    /// Refuse if a connection cannot begin now, or if somebody asks too often.
    fn admit(&mut self, now: Instant) -> Result<(), Refusal> {
        if self.closed {
            return Err(invalid("the service is stopping").retryable());
        }
        if self.connection.is_some() {
            return Err(invalid("MultiLink is connected already. Disconnect first"));
        }
        let is_old = |then: &Instant| now.saturating_duration_since(*then) >= REQUEST_WINDOW;
        while self.requests.front().is_some_and(is_old) {
            self.requests.pop_front();
        }
        if self.requests.len() >= MAX_REQUESTS {
            return Err(invalid("too many commands, try again in a few seconds").retryable());
        }
        self.requests.push_back(now);
        Ok(())
    }
}

impl Inner {
    fn core(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn plan(&self, now: Instant) -> Result<messages::Plan, Refusal> {
        self.core().admit(now)?;
        // Without the lock, because reading the networks takes a moment.
        let draft = self.platform.draft()?;
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| internal("Windows gave no random number"))?;
        let id: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let plan = messages::Plan {
            plan_id: id.clone(),
            simulated: self.platform.is_simulated(),
            networks: draft.networks.clone(),
            changes: draft.changes.clone(),
            warnings: draft.warnings.clone(),
        };
        self.core().offer = Some(Offer {
            id,
            draft,
            made: now,
        });
        Ok(plan)
    }

    fn disconnect(&self) -> Result<(), Refusal> {
        let control = self.core().connection.clone();
        match control {
            Some(control) => control
                .stop()
                .map_err(|error| internal(format!("cannot stop the connection: {error}"))),
            None => Ok(()),
        }
    }

    /// The thread of one connection.
    fn run(&self, draft: &Draft, control: &Control) {
        self.log.event("info", "connecting", json!({}));
        // Unwinding undoes the network changes as well.
        let result = catch_unwind(AssertUnwindSafe(|| self.platform.run(draft, control)))
            .unwrap_or_else(|_| Err(internal("the connection ended with a bug in MultiLink")));
        match &result {
            Ok(()) => self.log.event("info", "disconnected", json!({})),
            Err(refusal) => {
                let details = json!({ "reason": refusal.message });
                self.log.event("error", "connection_failed", details);
            }
        }
        let mut core = self.core();
        core.connection = None;
        core.last_error = result.err();
    }

    fn status(&self) -> Status {
        let core = self.core();
        let mut status = Status {
            state: State::Disconnected,
            simulated: self.platform.is_simulated(),
            tunnel: None,
            last_error: core.last_error.clone(),
        };
        if let Some(control) = &core.connection {
            let running = control.lock();
            let latest = running.client.as_ref().map(|(status, _)| status.latest());
            status.state = match &latest {
                _ if running.stopped => State::Disconnecting,
                None => State::Connecting,
                Some(latest) => state(latest.state),
            };
            status.tunnel = latest.map(tunnel);
        }
        status
    }
}

fn state(state: client::State) -> State {
    match state {
        client::State::WaitingForNetwork => State::WaitingForNetwork,
        client::State::Connecting => State::Connecting,
        client::State::Connected => State::Connected,
        client::State::Reconnecting => State::Reconnecting,
        client::State::Stopped => State::Disconnecting,
    }
}

fn tunnel(status: client::Status) -> Tunnel {
    let paths = status.paths.into_iter().map(|path| Path {
        name: path.name,
        backup: path.backup,
        interface: path.interface,
        health: path.health.map(str::to_owned),
        rtt_us: path.rtt_us,
        loss_ppm: path.loss_ppm,
        sent_bytes: path.sent_bytes,
    });
    Tunnel {
        server: status.server,
        address: status.tunnel.address,
        dns: status.tunnel.dns,
        mtu: status.tunnel.mtu,
        sent_bytes: status.traffic.sent_bytes,
        received_bytes: status.traffic.received_bytes,
        paths: paths.collect(),
        last_problem: status.last_problem,
    }
}

fn invalid(why: impl Into<String>) -> Refusal {
    Refusal::new(ErrorCode::ValidationError, why)
}

pub(crate) fn internal(why: impl Into<String>) -> Refusal {
    Refusal::new(ErrorCode::InternalError, why)
}

/// For a plan that is unknown, used, too old or no longer true.
pub(crate) fn outdated() -> Refusal {
    invalid("this plan is no longer valid. Look at a new one and confirm it").retryable()
}
