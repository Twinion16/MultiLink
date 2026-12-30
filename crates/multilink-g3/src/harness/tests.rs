//! Every step with a real journal, a simulated Windows and a simulated
//! person. Nothing here can change the computer.
use std::collections::{BTreeMap, BTreeSet};
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::{MutexGuard, PoisonError};

use multilink_windows::apply::{Entry, Failure, FakeSystem, Origin};
use multilink_windows::plan::Change;
use multilink_windows::{FakeDevice, FakePeer, PrivateFolder, ShutdownHandle, WakeReason};

use super::*;
use crate::gate::{self, Approval, STATEMENT};
use crate::ping::tests::request;

const ADAPTER: Interface = 101;
const LABS: [Interface; 2] = [20, 40];
const NEW_LAB_B: Interface = 41;
const GATEWAYS: [Ipv4Addr; 2] = [
    Ipv4Addr::new(198, 51, 100, 1),
    Ipv4Addr::new(203, 0, 113, 1),
];

/// What this simulated Windows does wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Bug {
    AcceptsUnknownDriver,
    ChecksOnlyOnce,
    AcceptsWrongMtu,
    KeepsAdapter,
    KeepsRoute,
    /// The program goes on where it should have ended.
    GoesOn,
    NoWarning,
    /// It does not call an adapter missing that is.
    SaysPresent,
}

#[derive(Default)]
struct Computer {
    system: FakeSystem,
    bugs: BTreeSet<Bug>,
    /// The process has ended.
    halted: bool,
    gone: BTreeSet<Interface>,
    /// The settings of a network that is switched off.
    switched_off: Option<Snapshot>,
    lab_b: Interface,
    has_driver: bool,
    other_has_our_name: bool,
    created: usize,
    peer: Option<FakePeer>,
    started_unix: u64,
    now_unix: u64,
}

impl Computer {
    fn set(&mut self, values: &Snapshot) {
        for (key, value) in values {
            self.system.user_set(*key, Some(value.clone()));
        }
    }

    fn remove(&mut self, interface: Interface) -> Snapshot {
        self.gone.insert(interface);
        let mut removed = self.system.snapshot().clone();
        removed.retain(|key, _| key.interface() == interface);
        for key in removed.keys() {
            self.system.user_set(*key, None);
        }
        removed
    }

    fn works(&self) -> io::Result<()> {
        match self.halted {
            true => Err(io::Error::other("the process has ended")),
            false => Ok(()),
        }
    }
}

#[derive(Clone)]
struct TestLab {
    computer: Arc<Mutex<Computer>>,
    folder: PathBuf,
}

impl TestLab {
    fn lock(&self) -> MutexGuard<'_, Computer> {
        self.computer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn values(&self) -> Snapshot {
        self.lock().system.snapshot().clone()
    }

    fn restart_windows(&self) {
        let mut computer = self.lock();
        computer.halted = true;
        // Nothing of ours is permanent.
        let now = computer.system.snapshot().clone();
        for key in now.keys() {
            computer.system.user_set(*key, None);
        }
        computer.set(&initial());
        computer.gone.insert(ADAPTER);
        computer.started_unix = computer.now_unix + 60;
        computer.now_unix += 120;
    }
}

fn lab_b(interface: Interface) -> Snapshot {
    let route = Key::Route(interface, Ipv4Addr::UNSPECIFIED, 0, GATEWAYS[1]);
    let address = Key::Address(interface, [203, 0, 113, 10].into());
    Snapshot::from([
        (route, Value::Metric(25)),
        (address, Value::Prefix(24)),
        (Key::Mtu(interface), Value::Mtu(1_500)),
    ])
}

fn initial() -> Snapshot {
    let mut values = lab_b(LABS[1]);
    let route = Key::Route(LABS[0], Ipv4Addr::UNSPECIFIED, 0, GATEWAYS[0]);
    values.insert(route, Value::Metric(25));
    values.insert(Key::Mtu(LABS[0]), Value::Mtu(1_500));
    values
}

struct TestSystem(TestLab);

impl System for TestSystem {
    fn read(&self, key: Key) -> io::Result<Option<Value>> {
        let computer = self.0.lock();
        computer.works()?;
        computer.system.read(key)
    }
    fn write(&mut self, change: &Change, owner: Option<u64>) -> io::Result<()> {
        let mut computer = self.0.lock();
        computer.works()?;
        if computer.gone.contains(&change.key.interface()) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let is_removal = change.after.is_none() && matches!(change.key, Key::Route(_, _, 32, _));
        if is_removal && computer.bugs.contains(&Bug::KeepsRoute) {
            return Ok(());
        }
        computer.system.write(change, owner)
    }
    fn origin(&self, key: Key) -> io::Result<Origin> {
        self.0.lock().system.origin(key)
    }
    fn check(&self, entries: &[Entry]) -> Result<(), Failure> {
        self.0.lock().system.check(entries)
    }
    fn owner(&self, key: Key, entries: &[Entry]) -> Result<Option<u64>, Failure> {
        self.0.lock().system.owner(key, entries)
    }
    fn next_owner(&mut self, entries: &[Entry]) -> Option<u64> {
        self.0.lock().system.next_owner(entries)
    }
    fn adapter_missing(&self, key: Key) -> io::Result<bool> {
        let computer = self.0.lock();
        computer.works()?;
        let is_gone = computer.gone.contains(&key.interface());
        Ok(is_gone && !computer.bugs.contains(&Bug::SaysPresent))
    }
    fn journaled(&mut self, entry: &Entry) -> Result<(), Failure> {
        self.0.lock().system.journaled(entry)
    }
    fn retired(&mut self, owner: u64) {
        self.0.lock().system.retired(owner);
    }
}

struct TestAdapter(TestLab);

impl Adapter for TestAdapter {
    type Device = TestDevice;

    fn interface(&self) -> Interface {
        ADAPTER
    }
    fn start(self, mtu: u16) -> Result<TestDevice, (Self, io::Error)> {
        let current = self.0.values().get(&Key::Mtu(ADAPTER)).cloned();
        let accepts_all = self.0.lock().bugs.contains(&Bug::AcceptsWrongMtu);
        if current != Some(Value::Mtu(mtu)) && !accepts_all {
            return Err((self, io::ErrorKind::InvalidInput.into()));
        }
        let (device, peer) = FakeDevice::new(mtu).unwrap();
        self.0.lock().peer = Some(peer);
        Ok(TestDevice(device, self.0))
    }
    fn close(self) -> io::Result<()> {
        close(&self.0)
    }
}

fn close(lab: &TestLab) -> io::Result<()> {
    let mut computer = lab.lock();
    computer.works()?;
    if !computer.bugs.contains(&Bug::KeepsAdapter) {
        computer.remove(ADAPTER);
    }
    Ok(())
}

/// Removes its adapter when it shuts down.
struct TestDevice(FakeDevice, TestLab);

impl PacketDevice for TestDevice {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.0.read_packet()
    }
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.0.write_packet(packet)
    }
    fn mtu(&self) -> u16 {
        self.0.mtu()
    }
    fn shutdown(&mut self) -> io::Result<()> {
        self.0.shutdown()?;
        close(&self.1)
    }
}

impl WaitableDevice for TestDevice {
    fn wait(&mut self, sockets: &[&UdpSocket], until: Option<Instant>) -> io::Result<WakeReason> {
        self.0.wait(sockets, until)
    }
    fn shutdown_handle(&self) -> ShutdownHandle {
        self.0.shutdown_handle()
    }
}

impl Device for TestDevice {
    fn pause(&mut self) -> io::Result<()> {
        Device::pause(&mut self.0)
    }
    fn resume(&mut self, mtu: u16) -> io::Result<()> {
        self.0.resume(mtu)
    }
}

impl Lab for TestLab {
    type System = TestSystem;
    type Adapter = TestAdapter;

    fn system(&self) -> TestSystem {
        // Only the process that deleted something knows that it did.
        let mut computer = self.lock();
        let written: Vec<Key> = computer
            .system
            .writes
            .iter()
            .map(|write| write.key)
            .collect();
        for key in written {
            if !computer.system.snapshot().contains_key(&key) {
                computer.system.user_set(key, None);
            }
        }
        drop(computer);
        TestSystem(self.clone())
    }

    fn snapshot(&self) -> io::Result<Snapshot> {
        self.lock().works()?;
        let mut values = self.values();
        values.retain(|key, _| !matches!(key, Key::BlockIpv6(_)));
        Ok(values)
    }

    fn paths(&self) -> io::Result<[Option<Path>; 2]> {
        let computer = self.lock();
        let path = |interface, gateway| {
            let is_there = !computer.gone.contains(&interface);
            is_there.then_some(Path { interface, gateway })
        };
        Ok([
            path(LABS[0], GATEWAYS[0]),
            path(computer.lab_b, GATEWAYS[1]),
        ])
    }

    fn journal(&self, without_record: bool) -> io::Result<Arc<PrivateFolder>> {
        private(&self.folder.join(format!("journal-{without_record}"))).map(Arc::new)
    }

    fn create(
        &self,
        journal: &PrivateFolder,
        warn: &mut dyn FnMut(&str),
    ) -> io::Result<TestAdapter> {
        let refuse = |what: &str| Err(io::Error::new(io::ErrorKind::AlreadyExists, what));
        // The person changes the computer inside of the warning.
        let has = |bug| self.lock().bugs.contains(&bug);
        let record = journal.path().join("record");
        let is_known = !self.lock().has_driver || record.exists();
        if !is_known && !has(Bug::AcceptsUnknownDriver) {
            return refuse("a Wintun driver that we did not install");
        }
        if !has(Bug::NoWarning) {
            warn("no revocation data");
        }
        if self.lock().other_has_our_name && !has(Bug::ChecksOnlyOnce) {
            return refuse("another network interface has the name MultiLink");
        }
        std::fs::write(record, "")?;
        let mut computer = self.lock();
        computer.has_driver = true;
        computer.created += 1;
        computer.gone.remove(&ADAPTER);
        computer.set(&Snapshot::from([
            (Key::Mtu(ADAPTER), Value::Mtu(1_500)),
            (Key::Dns(ADAPTER), Value::Automatic),
        ]));
        drop(computer);
        Ok(TestAdapter(self.clone()))
    }

    fn sleep(&self, time: Duration) {
        self.lock().now_unix += time.as_secs();
    }

    fn now_unix(&self) -> u64 {
        self.lock().now_unix
    }

    fn started_unix(&self) -> u64 {
        self.lock().started_unix
    }

    fn halt(&self) {
        let mut computer = self.lock();
        if !computer.bugs.contains(&Bug::GoesOn) {
            computer.remove(ADAPTER);
            computer.halted = true;
        }
    }

    fn is_halted(&self) -> bool {
        self.lock().halted
    }
}

/// Does what the harness asks for, except where the test says otherwise.
struct Person {
    lab: TestLab,
    /// Part of a question, and what is typed without doing anything.
    refuses: Option<(&'static str, &'static str)>,
    seen: String,
    questions: usize,
}

impl Owner for Person {
    fn show(&mut self, text: &str) {
        self.seen += text;
        self.seen.push('\n');
    }

    fn ask(&mut self, text: &str) -> io::Result<String> {
        self.show(text);
        self.questions += 1;
        if let Some((_, answer)) = self.refuses.filter(|(part, _)| text.contains(part)) {
            return Ok(answer.to_owned());
        }
        if let Some(rest) = text.strip_prefix("Type ") {
            return Ok(rest.split(' ').next().unwrap().to_owned());
        }
        self.act(text);
        Ok(if text.contains("Type yes") { "yes" } else { "" }.to_owned())
    }
}

impl Person {
    fn act(&self, text: &str) {
        let lab = &self.lab;
        let user_route = Key::Route(LABS[0], SERVERS[0], 32, GATEWAYS[0]);
        if text.contains("checks for a connected computer") {
            self.use_tunnel();
        }
        if text.contains("Restart Windows") {
            lab.restart_windows();
        }
        let mut computer = lab.lock();
        if text.contains("NameConflict") {
            computer.other_has_our_name = true;
        }
        if text.contains("RestoreName") {
            computer.other_has_our_name = false;
        }
        if text.contains(steps::REMOVE_OUR_ADAPTER) {
            computer.remove(ADAPTER);
        }
        if text.contains(steps::REMOVE_LAB_B) {
            computer.remove(LABS[1]);
        }
        if text.contains(steps::RETURN_LAB_B) {
            computer.lab_b = NEW_LAB_B;
            computer.set(&lab_b(NEW_LAB_B));
        }
        if text.contains("DisableB") {
            computer.remove(LABS[1]);
            computer.switched_off = Some(lab_b(LABS[1]));
        }
        if text.contains("EnableB") {
            computer.gone.remove(&LABS[1]);
            let values = computer.switched_off.take().unwrap();
            computer.set(&values);
        }
        if text.contains(steps::USER_ROUTE) {
            computer.system.user_set(user_route, Some(Value::Metric(1)));
        } else if text.contains(steps::REMOVE_USER_ROUTE) {
            computer.system.user_set(user_route, None);
        }
    }

    /// One ping with its answer, and one DNS packet.
    fn use_tunnel(&self) {
        let peer = self.lab.lock().peer.clone().unwrap();
        peer.enqueue(request(PEER.octets())).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        let answer = loop {
            match peer.take_written() {
                Some(answer) => break answer,
                None => assert!(Instant::now() < until, "no answer to the ping"),
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(answer[16..20], CLIENT.octets());
        let mut dns = request(PEER.octets());
        dns[9] = 17;
        dns[22..24].copy_from_slice(&[0, 53]);
        // Two, because the last one could still be on its way.
        for _ in 0..2 {
            peer.enqueue(dns.clone()).unwrap();
        }
        peer.enqueue(request(PEER.octets())).unwrap();
        while peer.take_written().is_none() {
            assert!(Instant::now() < until, "no answer to the second ping");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn private(path: &FilePath) -> io::Result<PrivateFolder> {
    #[cfg(windows)]
    let me = multilink_control::pipe::current_user()?.to_string();
    #[cfg(not(windows))]
    let me = String::new();
    PrivateFolder::open_for_test(path, &me)
}

struct Test {
    /// The program holds it all the time.
    held: Option<PrivateFolder>,
    lab: TestLab,
    person: Person,
}

impl Test {
    /// After the first step.
    fn new() -> Self {
        let mut test = Self::without_baseline();
        assert_eq!(test.run("baseline").unwrap(), End::Passed);
        test
    }

    fn with(bug: Bug) -> Self {
        let test = Self::new();
        test.lab.lock().bugs.insert(bug);
        test
    }

    fn without_baseline() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("multilink-g3-{}-{next}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let held = Some(private(&folder).unwrap());
        let computer = Computer {
            system: FakeSystem::new(initial()),
            gone: BTreeSet::from([ADAPTER]),
            lab_b: LABS[1],
            started_unix: 1_000,
            now_unix: 2_000,
            ..Computer::default()
        };
        let lab = TestLab {
            computer: Arc::new(Mutex::new(computer)),
            folder,
        };
        let person = Person {
            lab: lab.clone(),
            refuses: None,
            seen: String::new(),
            questions: 0,
        };
        Self { held, lab, person }
    }

    /// Every call is a new process.
    fn harness(&mut self) -> Result<Harness<'_, TestLab>> {
        self.lab.lock().halted = false;
        Harness::new(&self.lab, &self.lab.folder, &mut self.person, &permit())
    }

    fn run(&mut self, step: &str) -> Result<End> {
        self.harness()?.run(steps::find(step).unwrap())
    }

    fn recover(&mut self) -> Result<End> {
        self.harness()?.recover()
    }

    fn state(&self) -> State {
        State::load(&self.lab.folder).unwrap()
    }

    #[track_caller]
    fn assert_seen(&self, text: &str) {
        assert!(self.person.seen.contains(text), "{}", self.person.seen);
    }

    /// The step fails for this reason, and nothing runs after it.
    #[track_caller]
    fn assert_fails(mut self, step: &str, reason: &str) {
        assert_eq!(self.run(step).unwrap(), End::Failed, "{step}");
        self.assert_seen(reason);
        let questions = self.person.questions;
        let error = self.run("connect").unwrap_err();
        assert!(error.to_string().contains("an earlier step failed"));
        assert_eq!(self.person.questions, questions);
    }
}

impl Drop for Test {
    fn drop(&mut self) {
        self.held = None;
        let _ = std::fs::remove_dir_all(&self.lab.folder);
    }
}

fn permit() -> Permit {
    let facts = gate::tests::facts();
    let text = gate::template(&facts)
        .replace("statement = \"\"", &format!("statement = \"{STATEMENT}\""))
        .replace("approved_by = []", "approved_by = [\"One\", \"Two\"]")
        .replace(
            "steps = []",
            &format!(
                "steps = {:?}",
                steps::STEPS.iter().map(|s| s.name).collect::<Vec<_>>()
            ),
        );
    let approval = Approval::parse(&text).unwrap();
    gate::check(Some(&approval), &facts, None).unwrap()
}

#[test]
fn without_the_right_answer_nothing_happens() {
    for step in steps::STEPS.iter().filter(|step| step.name != "baseline") {
        let mut test = Test::new();
        test.person.refuses = Some(("to do this now", "yes"));
        let before = test.state();
        assert_eq!(test.run(step.name).unwrap(), End::Declined);
        assert_eq!(test.state(), before);
        assert_eq!(test.lab.values(), initial());
        let computer = test.lab.lock();
        assert_eq!((computer.created, computer.system.writes.len()), (0, 0));
    }
}

#[test]
fn the_order_is_kept() {
    let mut test = Test::without_baseline();
    let error = test.run("connect").unwrap_err();
    assert!(error.to_string().contains("run the step baseline first"));
    assert!(test.recover().is_err());
    assert_eq!(test.run("baseline").unwrap(), End::Passed);
    assert!(test.run("baseline").is_err());
    assert!(test.recover().is_err());
    assert_eq!(test.lab.lock().created, 0);
}

#[test]
fn a_changed_computer_is_not_touched() {
    let mut test = Test::new();
    let route = Key::Route(LABS[0], [198, 51, 100, 0].into(), 24, GATEWAYS[0]);
    let mut computer = test.lab.lock();
    computer.system.user_set(route, Some(Value::Metric(5)));
    drop(computer);
    let error = test.run("connect").unwrap_err();
    assert!(error.to_string().contains("differ from the baseline"));
    assert_eq!(test.lab.lock().created, 0);
    assert_eq!(test.state().running, None);
}

#[test]
fn steps_that_leave_the_same_networks_pass() {
    let mut test = Test::new();
    for (step, seen) in [
        ("adapter", "warning: no revocation data"),
        ("refuse-unknown-driver", "refused: a Wintun driver"),
        ("refuse-race", "refused: another network interface"),
        ("connect", "2 pings, 2 DNS packets, 0 others"),
        ("fail-write", "changes failed once"),
        ("remove-adapter", "Type yes if it finds nothing"),
    ] {
        let end = test.run(step).unwrap();
        assert_eq!(end, End::Passed, "{step}: {}", test.person.seen);
        test.assert_seen(seen);
        assert_eq!(test.lab.values(), initial(), "{step}");
        assert_eq!(test.state().running, None);
    }
    // Every connection was really made.
    let computer = test.lab.lock();
    let was_written = |key: Key| computer.system.writes.iter().any(|write| write.key == key);
    assert!(was_written(Key::BlockIpv6(ADAPTER)) && was_written(Key::Dns(ADAPTER)));
    assert!(test.state().results.iter().all(|outcome| outcome.passed));
}

#[test]
fn every_change_fails_once() {
    let mut test = Test::new();
    assert_eq!(test.run("fail-write").unwrap(), End::Passed);
    let notes = test.state().results.last().unwrap().notes.join("\n");
    // Eight to connect and eight to disconnect.
    assert!(notes.contains("16 changes failed once"), "{notes}");
}

#[test]
fn the_program_can_end_at_every_change() {
    let mut test = Test::new();
    let mut ends = BTreeMap::new();
    let end = loop {
        match test.run("kill").unwrap() {
            End::Halted => {}
            end => break end,
        }
        let error = test.run("connect").unwrap_err();
        assert!(error.to_string().contains("Run recover first"));
        assert_eq!(test.recover().unwrap(), End::NextRound);
        assert_eq!(test.lab.values(), initial());
        ends.insert(ends.len(), test.state().next_end);
        assert!(ends.len() < 100);
    };
    assert_eq!(end, End::Passed, "{}", test.person.seen);
    test.assert_seen("the program ended before and after 16 changes");
    assert_eq!(ends.len(), 32);
    // Asked for the baseline, which is one question, and for one series.
    assert_eq!(test.person.questions, 2);
}

#[test]
fn recovery_requires_the_interrupted_step_and_the_original_executable() {
    let mut test = Test::new();
    assert_eq!(test.run("keep-user-route").unwrap(), End::Halted);
    let settings = test.lab.values();
    let state = test.state();
    for (step, hash) in [("connect", "cd"), ("keep-user-route", "de")] {
        let mut facts = gate::tests::facts();
        facts.harness = Some(hash.repeat(32));
        let text = gate::template(&facts)
            .replace("statement = \"\"", &format!("statement = \"{STATEMENT}\""))
            .replace("approved_by = []", "approved_by = [\"One\", \"Two\"]")
            .replace("steps = []", &format!("steps = [\"{step}\"]"));
        let approval = Approval::parse(&text).unwrap();
        let allowed = gate::check(Some(&approval), &facts, None).unwrap();
        test.lab.lock().halted = false;
        let mut harness =
            Harness::new(&test.lab, &test.lab.folder, &mut test.person, &allowed).unwrap();
        assert!(harness.recover().is_err());
        assert_eq!(test.state(), state);
        assert_eq!(test.lab.values(), settings);
    }
}

#[test]
fn recovery_after_each_planned_end() {
    for step in ["crash-creating", "keep-user-route", "reboot", "power-off"] {
        let mut test = Test::new();
        assert_eq!(test.run(step).unwrap(), End::Halted, "{step}");
        assert_eq!(test.state().running.unwrap().step, step);
        let end = test.recover().unwrap();
        assert_eq!(end, End::Passed, "{step}: {}", test.person.seen);
        assert_eq!(test.lab.values(), initial(), "{step}");
        // The next step may start.
        assert_eq!(test.run("connect").unwrap(), End::Passed);
    }
}

#[test]
fn an_unplanned_end_is_cleaned_up_but_not_passed() {
    let mut test = Test::new();
    // The process of the step connect dies in the middle.
    let mut state = test.state();
    assert_eq!(test.run("keep-user-route").unwrap(), End::Halted);
    state.running = Some(Running {
        step: "connect".to_owned(),
        harness: permit().harness().to_owned(),
        since_unix: 2_000,
    });
    state.save(&test.lab.folder).unwrap();
    assert_eq!(test.recover().unwrap(), End::Failed);
    test.assert_seen("the step ended unexpectedly. Everything is cleaned up");
    assert_eq!(test.lab.values(), initial());
    assert!(test.run("connect").is_err());
}

#[test]
fn a_network_that_is_unplugged_is_no_problem() {
    let mut test = Test::new();
    let end = test.run("unplug-network").unwrap();
    assert_eq!(end, End::Passed, "{}", test.person.seen);
    let mut expected = initial();
    expected.retain(|key, _| key.interface() == LABS[0]);
    assert_eq!(test.lab.values(), expected);
    // Without going back to the checkpoint nothing else starts.
    assert!(test.run("connect").is_err());

    let mut test = Test::new();
    let end = test.run("replug-network").unwrap();
    assert_eq!(end, End::Passed, "{}", test.person.seen);
    expected.extend(lab_b(NEW_LAB_B));
    assert_eq!(test.lab.values(), expected);
}

#[test]
fn a_network_that_is_switched_off_may_be_missing_or_present() {
    let mut test = Test::new();
    let end = test.run("disable-network").unwrap();
    assert_eq!(end, End::Passed, "{}", test.person.seen);
    test.assert_seen("Windows calls the adapter missing");
    test.assert_seen("disconnecting worked while it was switched off");
    assert_eq!(test.lab.values(), initial());

    let mut test = Test::with(Bug::SaysPresent);
    let end = test.run("disable-network").unwrap();
    assert_eq!(end, End::Passed, "{}", test.person.seen);
    test.assert_seen("Windows calls the adapter present");
    test.assert_seen("disconnecting did not work while it was off");
    assert_eq!(test.lab.values(), initial());
}

#[test]
fn a_wrong_windows_is_noticed() {
    for (bug, step, reason) in [
        (
            Bug::AcceptsUnknownDriver,
            "refuse-unknown-driver",
            "it had to be refused",
        ),
        (Bug::ChecksOnlyOnce, "refuse-race", "it had to be refused"),
        (Bug::NoWarning, "refuse-race", "nothing was tested"),
        (
            Bug::AcceptsWrongMtu,
            "adapter",
            "a wrong packet size was accepted",
        ),
        (
            Bug::KeepsAdapter,
            "adapter",
            "missing or changed: [], new: [(Mtu(101)",
        ),
        (
            Bug::KeepsRoute,
            "fail-write",
            "failed, and something is left",
        ),
        (
            Bug::KeepsRoute,
            "connect",
            "disconnecting left something behind",
        ),
        (
            Bug::SaysPresent,
            "unplug-network",
            "disconnecting left something behind",
        ),
    ] {
        Test::with(bug).assert_fails(step, reason);
    }
}

#[test]
fn a_program_that_does_not_end_is_noticed() {
    Test::with(Bug::GoesOn).assert_fails("crash-creating", "the process did not end");
    // The second round ends after a change that has worked.
    let mut test = Test::new();
    assert_eq!(test.run("kill").unwrap(), End::Halted);
    assert_eq!(test.recover().unwrap(), End::NextRound);
    test.lab.lock().bugs.insert(Bug::GoesOn);
    test.assert_fails("kill", "the process did not end");
}

#[test]
fn a_person_who_does_nothing_or_sees_something_wrong_is_noticed() {
    let checks = "checks for a connected computer";
    let after = "checks for a disconnected computer";
    for (step, refuses, reason) in [
        ("refuse-race", ("NameConflict", ""), "it had to be refused"),
        (
            "connect",
            (checks, "no, IPv6 left"),
            "another result: no, IPv6 left",
        ),
        ("connect", (checks, "yes"), "no ping went through"),
        ("connect", (after, ""), "another result"),
        (
            "remove-adapter",
            (steps::REMOVE_OUR_ADAPTER, ""),
            "the adapter was not removed",
        ),
        (
            "remove-adapter",
            ("Type yes if it finds nothing", "no"),
            "filters are left",
        ),
        (
            "unplug-network",
            (steps::REMOVE_LAB_B, ""),
            "Lab-B was not removed",
        ),
        (
            "disable-network",
            ("DisableB", ""),
            "Lab-B was not switched off",
        ),
        (
            "replug-network",
            (steps::REMOVE_LAB_B, ""),
            "the route was not added again",
        ),
        (
            "reboot",
            ("Restart Windows", ""),
            "the machine was not restarted",
        ),
    ] {
        let mut test = Test::new();
        test.person.refuses = Some(refuses);
        if step == "disable-network" {
            test.lab.lock().switched_off = Some(Snapshot::new());
        }
        test.assert_fails(step, reason);
    }
}

#[test]
fn recovery_notices_what_was_not_tested() {
    // The person did not add the route, or Windows was not restarted.
    let mut test = Test::new();
    test.person.refuses = Some((steps::USER_ROUTE, ""));
    assert_eq!(test.run("keep-user-route").unwrap(), End::Halted);
    assert_eq!(test.recover().unwrap(), End::Failed);

    let mut test = Test::new();
    assert_eq!(test.run("reboot").unwrap(), End::Halted);
    test.lab.lock().started_unix = 1_000;
    assert_eq!(test.recover().unwrap(), End::Failed);
    test.assert_seen("the machine was not restarted");
}

#[test]
fn a_damaged_state_or_journal_stops_everything() {
    let mut test = Test::new();
    std::fs::write(test.lab.folder.join("state.json"), "{").unwrap();
    let error = test.run("connect").unwrap_err();
    assert!(error.to_string().contains("damaged"));

    let mut test = Test::new();
    assert_eq!(test.run("keep-user-route").unwrap(), End::Halted);
    let journal = test.lab.folder.join("journal-false");
    let mut damaged = 0;
    for file in std::fs::read_dir(journal).unwrap() {
        let path = file.unwrap().path();
        let mut bytes = std::fs::read(&path).unwrap();
        if let Some(byte) = bytes.last_mut() {
            *byte ^= 1;
            std::fs::write(path, bytes).unwrap();
            damaged += 1;
        }
    }
    assert!(damaged > 0);
    assert_eq!(test.recover().unwrap(), End::Failed);
    test.assert_seen("the journal cannot be used");
}
