//! The whole service with a real client, a real journal, and a simulated
//! Windows. Nothing here can change the computer.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use multilink_control::{Caller, Request, Response, State, Status};
use multilink_proto::{PrivateKey, Psk};
use multilink_windows::apply::{Entry, FakeSystem, Origin};
use multilink_windows::plan::Change;
use multilink_windows::{FakeDevice, PrivateFolder};

use super::*;
use crate::service::Service;

const ADAPTER: Interface = 101;
const SERVER: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 10);
const PHONES: [Interface; 2] = [20, 40];

/// The network settings of the simulated computer, which survive a crash.
#[derive(Default)]
struct Computer {
    system: FakeSystem,
    gone: BTreeSet<Interface>,
    refuses: bool,
}

#[derive(Clone, Default)]
struct World(Arc<Mutex<Computer>>);

impl World {
    fn lock(&self) -> MutexGuard<'_, Computer> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn values(&self) -> Snapshot {
        self.lock().system.snapshot().clone()
    }

    fn unplug(&self, interface: Interface) {
        let mut computer = self.lock();
        computer.gone.insert(interface);
        let keys: Vec<Key> = computer.system.snapshot().keys().copied().collect();
        for key in keys.into_iter().filter(|key| key.interface() == interface) {
            computer.system.user_set(key, None);
        }
    }

    fn plug_in(&self, interface: Interface) {
        self.lock().gone.remove(&interface);
    }

    /// Everything as it was when the power went out, but without our adapter.
    fn after_crash(&self) -> Self {
        let computer = self.lock();
        let copy = Self(Arc::new(Mutex::new(Computer {
            system: computer.system.clone(),
            ..Computer::default()
        })));
        copy.unplug(ADAPTER);
        copy
    }
}

impl System for World {
    fn read(&self, key: Key) -> io::Result<Option<Value>> {
        self.lock().system.read(key)
    }
    fn write(&mut self, change: &Change, owner: Option<u64>) -> io::Result<()> {
        let mut computer = self.lock();
        if computer.refuses || computer.gone.contains(&change.key.interface()) {
            return Err(io::ErrorKind::Other.into());
        }
        computer.system.write(change, owner)
    }
    fn origin(&self, key: Key) -> io::Result<Origin> {
        self.lock().system.origin(key)
    }
    fn check(&self, entries: &[Entry]) -> Result<(), Failure> {
        self.lock().system.check(entries)
    }
    fn owner(&self, key: Key, entries: &[Entry]) -> Result<Option<u64>, Failure> {
        self.lock().system.owner(key, entries)
    }
    fn next_owner(&mut self, entries: &[Entry]) -> Option<u64> {
        self.lock().system.next_owner(entries)
    }
    fn adapter_missing(&self, key: Key) -> io::Result<bool> {
        Ok(self.lock().gone.contains(&key.interface()))
    }
    fn journaled(&mut self, entry: &Entry) -> Result<(), Failure> {
        self.lock().system.journaled(entry)
    }
    fn retired(&mut self, owner: u64) {
        self.lock().system.retired(owner);
    }
}

struct TestAdapter(World);

impl Adapter for TestAdapter {
    type Device = FakeDevice;

    fn interface(&self) -> Interface {
        ADAPTER
    }
    fn start(self, mtu: u16) -> Result<FakeDevice, (Self, io::Error)> {
        Ok(FakeDevice::new(mtu).unwrap().0)
    }
    fn close(self) -> io::Result<()> {
        self.0.unplug(ADAPTER);
        Ok(())
    }
}

/// What the test can change while the service runs.
struct Controls {
    world: World,
    folder: Arc<PrivateFolder>,
    text: Mutex<String>,
    networks: Mutex<Vec<Option<Network>>>,
    /// How often the service looked for them.
    looks: AtomicUsize,
    /// How often the journal was opened.
    opens: AtomicUsize,
    created: AtomicUsize,
    create_fails: AtomicBool,
    panics: AtomicBool,
}

#[derive(Clone)]
struct TestMachine(Arc<Controls>);

impl Machine for TestMachine {
    type System = World;
    type Adapter = TestAdapter;

    fn is_simulated(&self) -> bool {
        true
    }
    fn settings(&self) -> Result<(String, Settings)> {
        let text = self.0.text.lock().unwrap().clone();
        let config = multilink_client::config::Config::parse(&text)?;
        let keys = (PrivateKey::from_bytes([3; 32]), Psk::from_bytes([4; 32]));
        Ok((text, config.with_keys(keys.0, keys.1)?))
    }
    fn networks(&self, _: &[PathSettings]) -> Result<Vec<Option<Network>>> {
        assert!(!self.0.panics.load(Ordering::SeqCst), "a bug");
        self.0.looks.fetch_add(1, Ordering::SeqCst);
        Ok(self.0.networks.lock().unwrap().clone())
    }
    fn before(&self) -> io::Result<Snapshot> {
        Ok(self.0.world.values())
    }
    fn open(&self) -> Result<Session<World>, Failure> {
        self.0.opens.fetch_add(1, Ordering::SeqCst);
        // Other threads get a chance to come too early.
        std::thread::sleep(Duration::from_millis(5));
        Session::open(self.0.world.clone(), &self.0.folder)
    }
    fn create(&self, warn: &mut dyn FnMut(&str)) -> io::Result<TestAdapter> {
        warn("a warning");
        if self.0.create_fails.load(Ordering::SeqCst) {
            return Err(io::Error::other("another program uses Wintun"));
        }
        self.0.created.fetch_add(1, Ordering::SeqCst);
        self.0.world.plug_in(ADAPTER);
        for (key, value) in new_adapter(ADAPTER) {
            self.0.world.lock().system.user_set(key, Some(value));
        }
        Ok(TestAdapter(self.0.world.clone()))
    }
    fn snapshot(&self, system: &World) -> io::Result<Snapshot> {
        Ok(system.values())
    }
}

/// A private folder that is deleted at the end.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("multilinkd-runner-{}-{next}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn open(&self) -> Arc<PrivateFolder> {
        #[cfg(windows)]
        let me = multilink_control::pipe::current_user().unwrap().to_string();
        #[cfg(not(windows))]
        let me = String::new();
        Arc::new(PrivateFolder::open_for_test(&self.0, &me).unwrap())
    }

    fn files(&self) -> Vec<PathBuf> {
        let files = std::fs::read_dir(&self.0).unwrap();
        files.map(|file| file.unwrap().path()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Test {
    service: Option<Arc<Service>>,
    controls: Arc<Controls>,
    folder: Folder,
    output: Arc<Mutex<Vec<u8>>>,
}

struct Output(Arc<Mutex<Vec<u8>>>);

impl io::Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn path(interface: Interface) -> Path {
    Path {
        interface,
        gateway: [192, 168, 42, 129].into(),
    }
}

/// The sockets are bound to loopback, so nothing leaves the computer.
fn phone(index: usize) -> Option<Network> {
    Some(Network {
        interface: PHONES[index],
        link: Link {
            if_index: 1,
            address: Ipv4Addr::new(127, 0, 0, index as u8 + 1),
            mtu: 1_500,
        },
        path: Some(path(PHONES[index])),
    })
}

fn server_route(index: usize) -> Key {
    let path = path(PHONES[index]);
    Key::Route(path.interface, SERVER, 32, path.gateway)
}

/// What the user had before.
fn initial() -> Snapshot {
    let default = |interface| Key::Route(interface, Ipv4Addr::UNSPECIFIED, 0, path(20).gateway);
    PHONES
        .map(|interface| (default(interface), Value::Metric(25)))
        .into()
}

impl Test {
    fn new() -> Self {
        let system = FakeSystem::new(initial());
        let world = World(Arc::new(Mutex::new(Computer {
            system,
            ..Computer::default()
        })));
        Self::with(world, Folder::new())
    }

    fn with(world: World, folder: Folder) -> Self {
        let text = include_str!("../../../multilink-client/client.example.toml")
            .replace("REPLACE_WITH_SERVER_PUBLIC_KEY", &"11".repeat(32));
        let controls = Arc::new(Controls {
            world,
            folder: folder.open(),
            text: Mutex::new(text),
            networks: Mutex::new(vec![phone(0), phone(1)]),
            looks: AtomicUsize::new(0),
            opens: AtomicUsize::new(0),
            created: AtomicUsize::new(0),
            create_fails: AtomicBool::new(false),
            panics: AtomicBool::new(false),
        });
        let output = Arc::new(Mutex::new(Vec::new()));
        let log = Log::new(Output(Arc::clone(&output)));
        let runner = Runner::new(TestMachine(Arc::clone(&controls)), log.clone());
        Self {
            service: Some(Arc::new(Service::start(runner, log))),
            controls,
            folder,
            output,
        }
    }

    fn send(&self, request: Request) -> Response {
        let service = self.service.as_ref().unwrap();
        service.handle(Caller::User, Ok(request))
    }

    fn status(&self) -> Status {
        match self.send(Request::Status {}) {
            Response::Status(status) => status,
            other => panic!("{other:?}"),
        }
    }

    fn plan(&self) -> multilink_control::messages::Plan {
        match self.send(Request::Plan {}) {
            Response::Plan(plan) => plan,
            other => panic!("{other:?}"),
        }
    }

    /// Why there is no plan.
    fn refused(&self) -> Refusal {
        match self.send(Request::Plan {}) {
            Response::Refused(refusal) => refusal,
            other => panic!("{other:?}"),
        }
    }

    fn confirm(&self, plan_id: String) {
        let connect = Request::Connect {
            plan_id,
            confirmed: true,
        };
        let response = self.send(connect);
        assert!(matches!(response, Response::Status(_)), "{response:?}");
    }

    fn connect(&self) {
        self.confirm(self.plan().plan_id);
        self.wait("connected", |test| {
            test.status().state == State::Connecting && test.status().tunnel.is_some()
        });
    }

    /// The reason why the connection ended.
    fn failed(&self) -> String {
        self.wait("the end", |test| test.status().state == State::Disconnected);
        self.status().last_error.unwrap().message
    }

    fn disconnect(&self) {
        self.send(Request::Disconnect {});
        self.wait("the end", |test| test.status().state == State::Disconnected);
    }

    fn wait(&self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..1_000 {
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{what} not reached: {:?}\n{}", self.status(), self.log());
    }

    fn log(&self) -> String {
        String::from_utf8(self.output.lock().unwrap().clone()).unwrap()
    }

    fn assert_clean(&self) {
        assert_eq!(self.controls.world.values(), initial());
        assert!(self.folder.files().is_empty());
    }
}

#[test]
fn connecting_changes_what_the_plan_says_and_disconnecting_undoes_it() {
    let test = Test::new();
    let plan = test.plan();
    assert_eq!(plan.networks, ["Phone 1", "Home Wi-Fi"]);
    assert_eq!(
        plan.changes,
        [
            "add a virtual network adapter named MultiLink",
            "give this adapter the address 10.77.0.2/24",
            "limit packets on this adapter to 1400 bytes",
            "reach the server 203.0.113.10 directly through \"Phone 1\"",
            "reach the server 203.0.113.10 directly through \"Home Wi-Fi\"",
            "block IPv6, and DNS that does not use this adapter",
            "use the DNS server 9.9.9.9 on this adapter",
            "send all other IPv4 traffic through this adapter",
        ]
    );
    assert_eq!(plan.warnings.len(), 3);
    test.assert_clean();
    assert_eq!(test.controls.created.load(Ordering::SeqCst), 0);

    for _ in 0..2 {
        test.connect();
        let values = test.controls.world.values();
        assert_eq!(values.len(), initial().len() + 8);
        for index in [0, 1] {
            assert_eq!(values[&server_route(index)], Value::Metric(1));
        }
        assert_eq!(test.folder.files().len(), 8);
        test.disconnect();
        assert_eq!(test.status().last_error, None);
        // The device in memory does not remove its adapter.
        test.controls.world.unplug(ADAPTER);
        test.assert_clean();
    }
    assert!(test.log().contains("a warning"));
}

#[test]
fn only_what_the_user_has_seen_is_carried_out() {
    let test = Test::new();
    let change_server = |test: &Test| {
        let mut text = test.controls.text.lock().unwrap();
        *text = text.replace("203.0.113.10", "203.0.113.11");
    };
    let change_key = |test: &Test| {
        let mut text = test.controls.text.lock().unwrap();
        *text = text.replace(&"11".repeat(32), &"12".repeat(32));
    };
    let unplug = |test: &Test| test.controls.networks.lock().unwrap()[1] = None;
    for change in [&change_server as &dyn Fn(&Test), &change_key, &unplug] {
        let plan = test.plan();
        change(&test);
        test.confirm(plan.plan_id);
        assert!(test.failed().contains("no longer valid"));
        assert_eq!(test.controls.created.load(Ordering::SeqCst), 0);
        test.assert_clean();
    }
    let plan = test.plan();
    assert_eq!(plan.networks, ["Phone 1"]);
    assert!(plan.warnings[3].contains("1 of 2"));
}

#[test]
fn a_plan_that_cannot_work_is_refused_with_a_reason() {
    let test = Test::new();
    let vpn = Key::Route(77, [128, 0, 0, 0].into(), 1, [10, 8, 0, 1].into());
    let world = &test.controls.world;
    world.lock().system.user_set(vpn, Some(Value::Metric(1)));
    assert!(test.refused().message.contains("another VPN"));
    world.lock().system.user_set(vpn, None);

    let without_internet = Network {
        path: None,
        ..phone(1).unwrap()
    };
    *test.controls.networks.lock().unwrap() = vec![None, Some(without_internet)];
    let refusal = test.refused();
    assert!(refusal.retryable && refusal.message.contains("none of the"));

    *test.controls.text.lock().unwrap() = "version = 1".to_owned();
    assert_eq!(test.refused().code, ErrorCode::ConfigError);
    test.assert_clean();
}

#[test]
fn an_adapter_that_cannot_be_created_changes_nothing() {
    let test = Test::new();
    test.controls.create_fails.store(true, Ordering::SeqCst);
    test.confirm(test.plan().plan_id);
    assert!(test.failed().contains("another program uses Wintun"));
    test.assert_clean();
    test.controls.create_fails.store(false, Ordering::SeqCst);
    test.connect();
}

#[test]
fn a_change_that_fails_undoes_everything() {
    let test = Test::new();
    let plan = test.plan();
    test.controls.world.lock().gone.insert(PHONES[1]);
    test.confirm(plan.plan_id);
    assert!(test.failed().contains("did not accept network change 4"));
    test.assert_clean();
}

#[test]
fn after_a_crash_the_next_start_undoes_everything() {
    let test = Test::new();
    test.connect();
    let crashed = test.controls.world.after_crash();
    assert_ne!(crashed.values(), initial());
    let folder = Folder::new();
    drop(folder.open());
    for file in test.folder.files() {
        std::fs::copy(&file, folder.0.join(file.file_name().unwrap())).unwrap();
    }

    let restarted = Test::with(crashed, folder);
    assert_eq!(restarted.status().last_error, None);
    restarted.assert_clean();
    restarted.connect();
}

#[test]
fn a_damaged_journal_stops_connections_and_is_kept() {
    let folder = Folder::new();
    drop(folder.open());
    let file = folder.0.join("00000000000000000001.json");
    std::fs::write(&file, b"damaged").unwrap();
    let world = World::default();
    world.lock().system = FakeSystem::new(initial());

    let test = Test::with(world, folder);
    assert!(test.status().last_error.is_some());
    assert!(test.log().contains("recovery_failed"));
    assert!(test.refused().message.contains("could not be undone"));
    assert_eq!(test.controls.world.values(), initial());
    assert_eq!(std::fs::read(&file).unwrap(), b"damaged");
}

#[test]
fn what_could_not_be_undone_is_tried_again_before_the_next_connection() {
    let test = Test::new();
    test.connect();
    test.controls.world.lock().refuses = true;
    test.disconnect();
    assert!(test.failed().contains("could not be undone"));
    assert!(!test.folder.files().is_empty());

    // Still refused, so nothing new may begin.
    assert!(test.refused().message.contains("could not be undone"));
    assert_eq!(test.controls.created.load(Ordering::SeqCst), 1);

    // Our own routes are still there, but they are not another VPN.
    test.controls.world.lock().refuses = false;
    test.connect();
    test.disconnect();
    test.controls.world.unplug(ADAPTER);
    test.assert_clean();
}

#[test]
fn a_phone_that_comes_back_gets_its_route_again() {
    let test = Test::new();
    test.connect();
    test.controls.world.unplug(PHONES[0]);
    test.controls.networks.lock().unwrap()[0] = None;
    let interface = |test: &Test| test.status().tunnel.unwrap().paths[0].interface;
    test.wait("a lost phone", |test| interface(test).is_none());
    let has_route = |test: &Test| {
        let values = test.controls.world.values();
        values.contains_key(&server_route(0))
    };
    assert!(!has_route(&test));

    // It is there, but Windows is not ready for its route yet.
    test.controls.networks.lock().unwrap()[0] = phone(0);
    test.wait("the phone", |test| interface(test).is_some());
    assert!(!has_route(&test));
    assert!(test.log().contains("server_route_failed"));
    // Tried again and again, but written down once.
    let looks = || test.controls.looks.load(Ordering::SeqCst);
    let before = looks();
    test.wait("more tries", |_| looks() >= before + 2);
    assert_eq!(test.log().matches("server_route_failed").count(), 1);
    test.controls.world.plug_in(PHONES[0]);
    test.wait("the route", has_route);
    test.wait("the log", |test| test.log().contains("server_route_added"));
    assert_eq!(test.folder.files().len(), 8);

    test.disconnect();
    assert_eq!(test.status().last_error, None);
    let values = test.controls.world.values();
    assert!(
        values
            .keys()
            .all(|key| !matches!(key, Key::Route(_, _, 1 | 32, _)))
    );
}

/// For example with a wrong LUID in the configuration. The client would send
/// its own packets into the tunnel.
#[test]
fn our_own_adapter_is_never_used_as_a_network() {
    let test = Test::new();
    test.controls.networks.lock().unwrap()[1] = None;
    test.connect();
    let own = Network {
        interface: ADAPTER,
        path: Some(path(ADAPTER)),
        ..phone(1).unwrap()
    };
    let before = test.controls.world.values();
    *test.controls.networks.lock().unwrap() = vec![None, Some(own)];
    let interface =
        |test: &Test, index: usize| test.status().tunnel.unwrap().paths[index].interface;
    test.wait("the change", |test| interface(test, 0).is_none());
    assert_eq!(interface(&test, 1), None);
    assert_eq!(test.controls.world.values(), before);
}

/// All parts together, as the user program sees them.
#[cfg(windows)]
#[test]
fn the_service_can_be_controlled_over_its_pipe() {
    use multilink_control::pipe::{self, Access, Owner, Server};
    let test = Test::new();
    let me = pipe::current_user().unwrap();
    let name = format!(r"\\.\pipe\multilinkd-test-{}", std::process::id());
    let service = Arc::clone(test.service.as_ref().unwrap());
    let server = Server::start(&name, &Access::OnlyMe(me.clone()), service).unwrap();
    let send = |request| pipe::request(&name, &Owner::Me(me.clone()), &request);
    let status = || match send(Request::Status {}).unwrap() {
        Response::Status(status) => status,
        other => panic!("{other:?}"),
    };

    assert_eq!(status().state, State::Disconnected);
    let Response::Plan(plan) = send(Request::Plan {}).unwrap() else {
        panic!("no plan");
    };
    assert!(plan.simulated && !plan.changes.is_empty());
    let connect = Request::Connect {
        plan_id: plan.plan_id,
        confirmed: true,
    };
    send(connect.clone()).unwrap();
    test.wait("a connection", |_| status().tunnel.is_some());
    // The same confirmation cannot be used twice.
    let again = send(connect).unwrap();
    assert!(matches!(again, Response::Refused(_)), "{again:?}");
    send(Request::Disconnect {}).unwrap();
    test.wait("the end", |_| status().state == State::Disconnected);
    test.controls.world.unplug(ADAPTER);
    test.assert_clean();
    drop(server);
    assert_eq!(
        send(Request::Status {}).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn a_bug_while_connected_undoes_everything() {
    let test = Test::new();
    test.connect();
    test.controls.panics.store(true, Ordering::SeqCst);
    assert!(test.failed().contains("bug in MultiLink"));
    test.controls.panics.store(false, Ordering::SeqCst);
    test.controls.world.unplug(ADAPTER);
    assert!(test.folder.files().is_empty());
    test.connect();
}

#[test]
fn stopping_the_service_disconnects() {
    let mut test = Test::new();
    test.connect();
    drop(test.service.take());
    test.controls.world.unplug(ADAPTER);
    test.assert_clean();
}

#[test]
fn a_stop_request_while_connecting_creates_no_connection() {
    let test = Test::new();
    let plan = test.plan();
    // Holds the connecting thread until it was asked to stop.
    let networks = test.controls.networks.lock().unwrap();
    test.confirm(plan.plan_id);
    test.send(Request::Disconnect {});
    drop(networks);
    test.wait("the end", |test| test.status().state == State::Disconnected);
    assert_eq!(test.status().last_error, None);
    assert_eq!(test.controls.created.load(Ordering::SeqCst), 0);
    test.assert_clean();
}

/// They all find out that something may be left. One of them has to deal with
/// it, because a slower one could be late and meet a connection.
#[test]
fn overlapping_plans_recover_only_once() {
    let test = Test::new();
    let opens = || test.controls.opens.load(Ordering::SeqCst);
    for _ in 0..20 {
        let runner = Runner::new(
            TestMachine(Arc::clone(&test.controls)),
            Log::new(io::sink()),
        );
        let before = opens();
        let start = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    start.wait();
                    runner.draft().unwrap();
                });
            }
        });
        assert_eq!(opens() - before, 1);
    }
}

#[test]
fn a_late_recovery_does_not_touch_a_live_connection() {
    let test = Test::new();
    let runner = Runner::new(
        TestMachine(Arc::clone(&test.controls)),
        Log::new(io::sink()),
    );
    let draft = runner.draft().unwrap();
    let opens = || test.controls.opens.load(Ordering::SeqCst);
    let control = Control::default();
    std::thread::scope(|scope| {
        let connection = scope.spawn(|| runner.run(&draft, &control));
        let is_connected = || {
            test.controls
                .world
                .values()
                .contains_key(&Key::BlockIpv6(ADAPTER))
        };
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while !is_connected() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        // The last change comes a little later.
        std::thread::sleep(Duration::from_millis(100));
        let (values, before) = (test.controls.world.values(), opens());
        let results = [runner.recover(), runner.draft().map(drop)];
        let after = (test.controls.world.values(), opens());
        // Before any check, or a failure would wait here forever.
        control.stop().unwrap();
        connection.join().unwrap().unwrap();

        assert!(values.contains_key(&Key::BlockIpv6(ADAPTER)));
        assert_eq!(after, (values, before));
        for result in results {
            assert!(result.unwrap_err().message.contains("connected already"));
        }
    });
    // The simulated device leaves its adapter behind, with its first values.
    test.controls.world.unplug(ADAPTER);
    test.assert_clean();
    // Afterwards everything works again, without another recovery.
    let before = opens();
    runner.draft().unwrap();
    assert_eq!(opens(), before);
}
