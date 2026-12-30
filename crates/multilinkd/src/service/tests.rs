use std::sync::Condvar;
use std::sync::atomic::{AtomicUsize, Ordering};

use multilink_client::config::Config;
use multilink_client::networks::{Link, Networks};
use multilink_proto::{PrivateKey, Psk};
use multilink_windows::FakeDevice;
use serde_json::Value;

use super::*;

/// What the simulated connection does next.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// Still connecting, for example waiting for the driver.
    Wait,
    /// The client runs until it is stopped.
    Run,
    Fail,
    Panic,
}

struct Shared {
    draft: Mutex<Result<Draft, Refusal>>,
    step: Mutex<Step>,
    changed: Condvar,
    recovery: Mutex<Result<(), Refusal>>,
    runs: AtomicUsize,
    /// Connections that have not been undone yet.
    active: AtomicUsize,
}

struct Fake(Arc<Shared>);

struct Active<'a>(&'a AtomicUsize);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct NoNetworks;

impl Networks for NoNetworks {
    fn links(&mut self) -> std::io::Result<Vec<Option<Link>>> {
        Ok(vec![None, None])
    }
}

impl Platform for Fake {
    fn is_simulated(&self) -> bool {
        true
    }

    fn recover(&self) -> Result<(), Refusal> {
        self.0.recovery.lock().unwrap().clone()
    }

    fn draft(&self) -> Result<Draft, Refusal> {
        self.0.draft.lock().unwrap().clone()
    }

    fn run(&self, draft: &Draft, control: &Control) -> Result<(), Refusal> {
        assert_eq!(Ok(draft), self.0.draft.lock().unwrap().as_ref());
        self.0.runs.fetch_add(1, Ordering::SeqCst);
        assert_eq!(self.0.active.fetch_add(1, Ordering::SeqCst), 0);
        let _active = Active(&self.0.active);
        let mut step = self.0.step.lock().unwrap();
        while *step == Step::Wait {
            if control.is_stopped() {
                return Ok(());
            }
            let wait = Duration::from_millis(5);
            step = self.0.changed.wait_timeout(step, wait).unwrap().0;
        }
        let next = *step;
        drop(step);
        match next {
            Step::Wait => unreachable!(),
            Step::Fail => return Err(internal("it did not work")),
            Step::Panic => panic!("a bug"),
            Step::Run => {}
        }
        let text = include_str!("../../../multilink-client/client.example.toml")
            .replace("REPLACE_WITH_SERVER_PUBLIC_KEY", &"11".repeat(32));
        let settings = Config::parse(&text)
            .unwrap()
            .with_keys(PrivateKey::from_bytes([3; 32]), Psk::from_bytes([4; 32]))
            .unwrap();
        let device = FakeDevice::new(1_400).unwrap().0;
        let shutdown = multilink_engine::WaitableDevice::shutdown_handle(&device);
        let client =
            multilink_client::Client::new(settings, NoNetworks, device, std::io::sink(), 0);
        control.attach(client.status_handle(), shutdown).unwrap();
        multilink_client::run(client).map_err(|error| internal(error.to_string()))
    }
}

#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Test {
    service: Service,
    fake: Arc<Shared>,
    output: Output,
    now: Instant,
}

fn draft(network: &str) -> Draft {
    Draft {
        networks: vec![network.to_owned()],
        changes: vec!["add a route".to_owned()],
        warnings: vec!["no IPv6".to_owned()],
        basis: "SECRET".to_owned(),
    }
}

impl Test {
    fn new(step: Step) -> Self {
        Self::after_recovery(step, Ok(()))
    }

    fn after_recovery(step: Step, recovery: Result<(), Refusal>) -> Self {
        let fake = Arc::new(Shared {
            draft: Mutex::new(Ok(draft("Phone 1"))),
            step: Mutex::new(step),
            changed: Condvar::new(),
            recovery: Mutex::new(recovery),
            runs: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
        });
        let output = Output::default();
        let service = Service::start(Fake(Arc::clone(&fake)), Log::new(output.clone()));
        Self {
            service,
            fake,
            output,
            now: Instant::now(),
        }
    }

    fn send(&self, request: Request) -> Response {
        self.service.handle_at(Caller::User, Ok(request), self.now)
    }

    fn refused(&self, request: Request) -> Refusal {
        match self.send(request) {
            Response::Refused(refusal) => refusal,
            other => panic!("not refused: {other:?}"),
        }
    }

    fn status(&self) -> Status {
        match self.send(Request::Status {}) {
            Response::Status(status) => status,
            other => panic!("{other:?}"),
        }
    }

    fn plan(&self) -> String {
        match self.send(Request::Plan {}) {
            Response::Plan(plan) => plan.plan_id,
            other => panic!("{other:?}"),
        }
    }

    fn connect(&self) {
        let response = self.send(confirm(&self.plan()));
        assert!(matches!(response, Response::Status(_)), "{response:?}");
    }

    fn wait_for(&self, state: State) -> Status {
        for _ in 0..1_000 {
            let status = self.status();
            if status.state == state {
                return status;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("not {state:?}: {:?}", self.status());
    }

    fn set_step(&self, step: Step) {
        *self.fake.step.lock().unwrap() = step;
        self.fake.changed.notify_all();
    }

    fn active(&self) -> usize {
        self.fake.active.load(Ordering::SeqCst)
    }

    fn runs(&self) -> usize {
        self.fake.runs.load(Ordering::SeqCst)
    }
}

fn confirm(plan_id: &str) -> Request {
    Request::Connect {
        plan_id: plan_id.to_owned(),
        confirmed: true,
    }
}

#[test]
fn connecting_needs_a_plan_and_disconnecting_undoes_it() {
    let mut test = Test::new(Step::Run);
    assert_eq!(test.status().state, State::Disconnected);
    for _ in 0..3 {
        test.connect();
        let status = test.wait_for(State::WaitingForNetwork);
        assert_eq!(status.tunnel.unwrap().mtu, 1_400);
        assert!(status.simulated && status.last_error.is_none());
        let refusal = test.refused(Request::Plan {});
        assert!(refusal.message.contains("connected already"));

        let response = test.send(Request::Disconnect {});
        assert!(matches!(response, Response::Status(_)));
        let status = test.wait_for(State::Disconnected);
        assert_eq!((status.tunnel, status.last_error), (None, None));
        assert_eq!(test.active(), 0);
        test.now += REQUEST_WINDOW;
    }
    assert_eq!(test.runs(), 3);
}

#[test]
fn a_plan_shows_the_changes_but_not_its_basis() {
    let test = Test::new(Step::Run);
    let Response::Plan(plan) = test.send(Request::Plan {}) else {
        panic!();
    };
    assert_eq!(plan.networks, ["Phone 1"]);
    assert_eq!(plan.changes, ["add a route"]);
    assert_eq!(plan.warnings, ["no IPv6"]);
    assert!(plan.simulated);
    assert_eq!(plan.plan_id.len(), 32);
    assert!(!format!("{plan:?}").contains("SECRET"));
    assert_eq!(test.runs(), 0);
    assert_ne!(test.plan(), plan.plan_id);
}

#[test]
fn a_plan_works_once_and_only_with_its_own_number() {
    let mut test = Test::new(Step::Fail);
    let first = test.plan();
    let second = test.plan();
    // A new plan replaces the earlier one, and guessing does not end it.
    for wrong in ["", "0", first.as_str(), &second[1..]] {
        test.now += REQUEST_WINDOW;
        assert!(test.refused(confirm(wrong)).retryable);
    }
    let unconfirmed = Request::Connect {
        plan_id: second.clone(),
        confirmed: false,
    };
    let refusal = test.refused(unconfirmed);
    assert_eq!(refusal.code, ErrorCode::ValidationError);
    assert_eq!(test.runs(), 0);

    test.now += REQUEST_WINDOW;
    let response = test.send(confirm(&second));
    assert!(matches!(response, Response::Status(_)));
    test.wait_for(State::Disconnected);
    assert_eq!(test.runs(), 1);
    test.refused(confirm(&second));
    assert_eq!(test.runs(), 1);
}

#[test]
fn an_old_plan_is_refused() {
    let mut test = Test::new(Step::Fail);
    let plan = test.plan();
    test.now += PLAN_LIFETIME + Duration::from_secs(1);
    test.refused(confirm(&plan));
    let plan = test.plan();
    test.now += PLAN_LIFETIME;
    assert!(matches!(test.send(confirm(&plan)), Response::Status(_)));
}

#[test]
fn a_failure_is_shown_until_the_next_attempt() {
    let test = Test::new(Step::Fail);
    test.connect();
    let status = test.wait_for(State::Disconnected);
    assert_eq!(status.last_error.unwrap().message, "it did not work");

    test.set_step(Step::Wait);
    test.connect();
    let status = test.status();
    assert_eq!(status.state, State::Connecting);
    assert_eq!(status.last_error, None);
}

#[test]
fn a_bug_ends_the_connection_and_not_the_service() {
    let test = Test::new(Step::Panic);
    test.connect();
    let status = test.wait_for(State::Disconnected);
    assert_eq!(status.last_error.unwrap().code, ErrorCode::InternalError);
    assert_eq!(test.active(), 0);
    test.set_step(Step::Run);
    test.connect();
    test.wait_for(State::WaitingForNetwork);
}

#[test]
fn disconnecting_works_at_any_time() {
    let test = Test::new(Step::Wait);
    // Without a connection it does nothing.
    assert!(matches!(
        test.send(Request::Disconnect {}),
        Response::Status(_)
    ));
    test.connect();
    assert_eq!(test.status().state, State::Connecting);
    let Response::Status(status) = test.send(Request::Disconnect {}) else {
        panic!();
    };
    assert!([State::Disconnecting, State::Disconnected].contains(&status.state));
    test.wait_for(State::Disconnected);
    assert_eq!(test.active(), 0);
}

#[test]
fn a_client_that_starts_after_the_stop_request_ends_at_once() {
    let control = Control::default();
    control.stop().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let shutdown = ShutdownHandle::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let test = Test::new(Step::Run);
    test.connect();
    test.wait_for(State::WaitingForNetwork);
    let running = test.service.0.core().connection.clone().unwrap();
    let status = running.lock().client.as_ref().unwrap().0.clone();
    control.attach(status, shutdown).unwrap();
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert!(control.is_stopped());
}

#[test]
fn stopping_the_service_waits_until_everything_is_undone() {
    for step in [Step::Wait, Step::Run] {
        let test = Test::new(step);
        test.connect();
        if step == Step::Run {
            test.wait_for(State::WaitingForNetwork);
        }
        test.service.close();
        assert_eq!(test.active(), 0);
        assert_eq!(test.status().state, State::Disconnected);
        assert!(test.refused(Request::Plan {}).message.contains("stopping"));
        // Again, when it is dropped.
        test.service.close();
    }
}

#[test]
fn commands_that_read_the_network_are_limited() {
    let mut test = Test::new(Step::Fail);
    for _ in 0..MAX_REQUESTS {
        test.plan();
    }
    let refusal = test.refused(Request::Plan {});
    assert!(refusal.retryable && refusal.message.contains("too many"));
    test.refused(confirm("x"));
    // These always work.
    test.status();
    assert!(matches!(
        test.send(Request::Disconnect {}),
        Response::Status(_)
    ));
    test.now += REQUEST_WINDOW;
    test.plan();
}

#[test]
fn a_failed_recovery_is_shown_and_does_not_stop_the_service() {
    let test = Test::after_recovery(Step::Run, Err(internal("leftovers")));
    let status = test.status();
    assert_eq!(status.last_error.unwrap().message, "leftovers");
    test.connect();
    assert_eq!(test.wait_for(State::WaitingForNetwork).last_error, None);
}

#[test]
fn a_plan_that_cannot_be_made_is_an_error() {
    let test = Test::new(Step::Run);
    let why = Refusal::new(ErrorCode::ConfigError, "no server");
    *test.fake.draft.lock().unwrap() = Err(why.clone());
    assert_eq!(test.refused(Request::Plan {}), why);
}

#[test]
fn the_log_says_who_did_what_and_no_secret() {
    let test = Test::new(Step::Fail);
    let plan = test.plan();
    let connect = Ok(confirm(&plan));
    test.service.handle(Caller::Administrator, connect);
    test.wait_for(State::Disconnected);
    let unreadable = Refusal::new(ErrorCode::ValidationError, "not readable");
    let response = test.service.handle(Caller::User, Err(unreadable.clone()));
    assert_eq!(response, Response::Refused(unreadable));
    drop(test.service);

    let log = String::from_utf8(test.output.0.lock().unwrap().clone()).unwrap();
    let lines: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let find = |command: &str| {
        let line = lines.iter().find(|line| line["command"] == command);
        let line = line.unwrap();
        (line["event"].clone(), line["caller"].clone())
    };
    assert_eq!(find("plan"), ("command_accepted".into(), "user".into()));
    let expected = ("command_accepted".into(), "administrator".into());
    assert_eq!(find("connect"), expected);
    assert_eq!(
        find("unreadable"),
        ("command_refused".into(), "user".into())
    );
    assert!(lines.iter().all(|line| line["command"] != "status"));
    assert!(!log.contains("SECRET") && !log.contains(&plan));
}
