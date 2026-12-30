//! Against a simulated Windows and a simulated adapter.
use super::*;
use crate::{
    FakeDevice, FakePeer,
    apply::{
        network::{
            Network,
            tests::{Simulated, open, os, os_mut, without_adapter},
        },
        tests::fixture,
    },
    folder::tests::Temp,
    plan::{Snapshot, tests::config},
};
use std::{io::ErrorKind, sync::Weak};

type Windows = Network<Simulated>;

/// Its settings disappear with it, like those of the real one.
struct TestAdapter {
    device: Option<(FakeDevice, FakePeer)>,
    session: Weak<Mutex<Session<Windows>>>,
    start_fails: bool,
}

struct TestDevice {
    device: FakeDevice,
    session: Weak<Mutex<Session<Windows>>>,
    resume_fails: bool,
}

fn disappear(session: &Weak<Mutex<Session<Windows>>>) {
    if let Some(session) = session.upgrade() {
        os_mut(&mut lock(&session)).adapter_disappears(101);
    }
}

impl Adapter for TestAdapter {
    type Device = TestDevice;

    fn interface(&self) -> Interface {
        101
    }

    fn start(mut self, mtu: u16) -> Result<TestDevice, (Self, io::Error)> {
        let session = self.session.upgrade().unwrap();
        let set = os(&lock(&session)).values()[&Key::Mtu(101)].clone();
        assert_eq!(set, Value::Mtu(mtu));
        if self.start_fails {
            return Err((self, ErrorKind::Other.into()));
        }
        Ok(TestDevice {
            device: self.device.take().unwrap().0,
            session: self.session.clone(),
            resume_fails: false,
        })
    }

    fn close(self) -> io::Result<()> {
        disappear(&self.session);
        Ok(())
    }
}

impl PacketDevice for TestDevice {
    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.device.read_packet()
    }
    fn write_packet(&mut self, packet: &[u8]) -> io::Result<()> {
        self.device.write_packet(packet)
    }
    fn mtu(&self) -> u16 {
        self.device.mtu()
    }
    fn shutdown(&mut self) -> io::Result<()> {
        disappear(&self.session);
        self.device.shutdown()
    }
}

impl WaitableDevice for TestDevice {
    fn wait(&mut self, sockets: &[&UdpSocket], until: Option<Instant>) -> io::Result<WakeReason> {
        self.device.wait(sockets, until)
    }
    fn shutdown_handle(&self) -> ShutdownHandle {
        self.device.shutdown_handle()
    }
}

impl Device for TestDevice {
    fn pause(&mut self) -> io::Result<()> {
        Device::pause(&mut self.device)
    }
    fn resume(&mut self, mtu: u16) -> io::Result<()> {
        match std::mem::take(&mut self.resume_fails) {
            true => Err(ErrorKind::Other.into()),
            false => self.device.resume(mtu),
        }
    }
}

struct Test {
    session: Shared<Windows>,
    dir: Temp,
}

impl Test {
    fn new(prepare: impl FnOnce(&mut Simulated)) -> Self {
        let dir = Temp::new();
        let mut system = Simulated::new(&fixture().0);
        prepare(&mut system);
        let session = Arc::new(Mutex::new(open(system, &dir).unwrap()));
        Self { session, dir }
    }

    fn adapter(&self) -> TestAdapter {
        TestAdapter {
            device: Some(FakeDevice::new(1400).unwrap()),
            session: Arc::downgrade(&self.session),
            start_fails: false,
        }
    }

    fn connect_to(&self, adapter: TestAdapter) -> Result<Tunnel<Windows, TestDevice>, Unconnected> {
        connect(&self.session, adapter, &config(), |system| {
            Ok(system.os().values())
        })
    }

    fn connect(&self) -> Tunnel<Windows, TestDevice> {
        self.connect_to(self.adapter()).unwrap()
    }

    fn values(&self) -> Snapshot {
        os(&lock(&self.session)).values()
    }

    fn fail(&self, step: usize, without_effect: bool) {
        let mut session = lock(&self.session);
        let system = os_mut(&mut session);
        system.fails_at = Some(system.actions + step);
        system.without_effect = without_effect;
    }

    fn assert_clean(&self) {
        assert_eq!(self.values(), without_adapter(fixture().0));
        assert_eq!(lock(&self.session).pending(), 0);
        assert_eq!(std::fs::read_dir(self.dir.path()).unwrap().count(), 0);
    }
}

#[test]
fn connecting_and_disconnecting_leaves_nothing_behind() {
    let test = Test::new(|_| {});
    let mut tunnel = test.connect();
    for step in fixture().1.steps() {
        assert_eq!(test.values().get(&step.key), step.after.as_ref());
    }
    assert_eq!(tunnel.mtu(), 1400);
    tunnel.shutdown().unwrap();
    test.assert_clean();
    tunnel.shutdown().unwrap();
    drop(tunnel);
    test.assert_clean();
}

#[test]
fn any_failure_while_connecting_is_undone() {
    for step in 1..=fixture().1.steps().len() {
        for without_effect in [false, true] {
            let test = Test::new(|_| {});
            test.fail(step, without_effect);
            let error = test.connect_to(test.adapter()).err().unwrap();
            let cause = Cause::Settings(Failure::Apply(step - 1));
            assert_eq!(error.cause.to_string(), cause.to_string());
            assert!(error.is_clean);
            test.assert_clean();
        }
    }
}

#[test]
fn an_adapter_that_does_not_start_is_undone() {
    let test = Test::new(|_| {});
    let adapter = TestAdapter {
        start_fails: true,
        ..test.adapter()
    };
    let error = test.connect_to(adapter).err().unwrap();
    assert!(matches!(error.cause, Cause::Device(_)) && error.is_clean);
    test.assert_clean();
}

#[test]
fn a_network_that_does_not_allow_a_plan_is_not_changed() {
    let other_vpn = Key::Route(77, [128, 0, 0, 0].into(), 1, [10, 0, 0, 1].into());
    let test = Test::new(|system| system.user_adds(other_vpn, Value::Metric(1)));
    let error = test.connect_to(test.adapter()).err().unwrap();
    assert!(matches!(
        error.cause,
        Cause::Plan(PlanError::CompetingCapture(_))
    ));
    assert_eq!(os(&lock(&test.session)).actions, 0);
    let mut expected = without_adapter(fixture().0);
    expected.insert(other_vpn, Value::Metric(1));
    assert_eq!(test.values(), expected);

    let unreadable = connect(&test.session, test.adapter(), &config(), |_| {
        Err(ErrorKind::Other.into())
    });
    assert!(matches!(unreadable.err().unwrap().cause, Cause::Device(_)));
    assert_eq!(test.values(), expected);
}

/// Also when the program panics.
#[test]
fn a_forgotten_connection_is_undone() {
    let test = Test::new(|_| {});
    let tunnel = test.connect();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _tunnel = tunnel;
        panic!("a bug");
    }));
    result.unwrap_err();
    test.assert_clean();
}

#[test]
fn a_failed_cleanup_is_tried_again_without_the_adapter() {
    for step in 1..=fixture().1.steps().len() {
        for without_effect in [false, true] {
            let test = Test::new(|_| {});
            let mut tunnel = test.connect();
            test.fail(step, without_effect);
            tunnel.shutdown().unwrap();
            test.assert_clean();
        }
    }
}

#[test]
fn a_lasting_failure_is_reported_and_blocks_the_next_connection() {
    let test = Test::new(|_| {});
    let mut tunnel = test.connect();
    let unclear = |on| {
        let mut session = lock(&test.session);
        let system = os_mut(&mut session);
        system.remembers_gone = true;
        match on {
            // Still listed, but it cannot be removed.
            true => system.gone.insert(20),
            false => system.gone.remove(&20),
        };
    };
    unclear(true);
    tunnel.shutdown().unwrap_err();
    assert!(lock(&test.session).pending() > 0);

    let error = test.connect_to(test.adapter()).err().unwrap();
    assert!(matches!(
        error.cause,
        Cause::Settings(Failure::RecoveryRequired)
    ));
    assert!(!error.is_clean);
    unclear(false);
    lock(&test.session).cleanup().unwrap();
    test.assert_clean();
}

#[test]
fn the_packet_size_changes_and_everything_is_still_undone() {
    let test = Test::new(|_| {});
    let mut tunnel = test.connect();
    for mtu in [1280, 1280, 1400, 576] {
        tunnel.change_mtu(mtu).unwrap();
        assert_eq!(tunnel.mtu(), mtu);
        assert_eq!(test.values()[&Key::Mtu(101)], Value::Mtu(mtu));
        let empty = tunnel.read_packet().unwrap_err();
        assert_eq!(empty.kind(), ErrorKind::WouldBlock);
    }
    tunnel.shutdown().unwrap();
    test.assert_clean();
}

fn is_paused(tunnel: &mut Tunnel<Windows, TestDevice>) -> bool {
    let mut packet = [0u8; 20];
    packet[0] = 0x45;
    packet[3] = 20;
    match tunnel.write_packet(&packet) {
        Ok(()) => false,
        Err(error) => error.kind() == ErrorKind::WouldBlock,
    }
}

#[test]
fn a_failed_packet_size_keeps_the_old_one_and_pauses() {
    for without_effect in [false, true] {
        let test = Test::new(|_| {});
        let mut tunnel = test.connect();
        test.fail(1, without_effect);
        let error = tunnel.change_mtu(1280).unwrap_err();
        assert_ne!(error.kind(), ErrorKind::BrokenPipe);
        assert_eq!(tunnel.mtu(), 1400);
        assert_eq!(test.values()[&Key::Mtu(101)], Value::Mtu(1400));
        assert!(is_paused(&mut tunnel));
        tunnel.change_mtu(1280).unwrap();
        assert!(!is_paused(&mut tunnel));
        tunnel.shutdown().unwrap();
        test.assert_clean();
    }
}

#[test]
fn a_device_that_does_not_resume_is_tried_again() {
    let test = Test::new(|_| {});
    let mut tunnel = test.connect();
    tunnel.device.resume_fails = true;
    tunnel.change_mtu(1280).unwrap_err();
    assert!(is_paused(&mut tunnel));
    tunnel.change_mtu(1280).unwrap();
    assert_eq!(tunnel.mtu(), 1280);
    assert!(!is_paused(&mut tunnel));
}

#[test]
fn a_packet_size_that_cannot_be_restored_ends_the_connection() {
    let test = Test::new(|_| {});
    let mut tunnel = test.connect();
    // Nobody can say any more whose packet size this is.
    os_mut(&mut lock(&test.session)).gone.insert(101);
    let error = tunnel.change_mtu(1280).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    assert_eq!(
        tunnel.read_packet().unwrap_err().kind(),
        ErrorKind::BrokenPipe
    );
    test.assert_clean();
}

#[test]
fn after_a_crash_the_next_start_cleans_up() {
    for phone_replugged in [false, true] {
        let test = Test::new(|_| {});
        let mut tunnel = test.connect();
        tunnel.change_mtu(1280).unwrap();
        if phone_replugged {
            let mut session = lock(&test.session);
            let system = os_mut(&mut session);
            system.adapter_disappears(20);
            system.gone.clear();
            let results = session.follow_paths(config().server, &config().paths);
            assert_eq!(results, [Ok(true), Ok(false)]);
        }
        // What the crash leaves: the network, and these files.
        let after = os(&lock(&test.session)).clone().process_ends();
        let dir = Temp::new();
        for file in std::fs::read_dir(test.dir.path()).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), dir.path().join(file.file_name())).unwrap();
        }
        let s = open(after, &dir).unwrap();
        assert_eq!(os(&s).values(), without_adapter(fixture().0));
        assert_eq!(s.pending(), 0);
    }
}
