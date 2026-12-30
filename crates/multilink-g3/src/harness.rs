//! Carries out the steps. It needs a permit of the gate, remembers what runs
//! before it begins, and refuses to go on after anything unexpected.
#[cfg(test)]
mod tests;

use std::io;
use std::net::Ipv4Addr;
use std::path::Path as FilePath;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use multilink_windows::apply::{Session, System};
use multilink_windows::connection::{self, Adapter, Device, Shared, Tunnel, Unconnected, lock};
use multilink_windows::plan::{Config, DnsPolicy, Interface, Key, Path, Plan, Snapshot, Value};
use multilink_windows::{PacketDevice, PrivateFolder, WaitableDevice};

use crate::gate::Permit;
use crate::lab::{CLIENT, Event, Interrupted, Lab, MTU, Owner, PEER, PREFIX, Point, SERVERS};
use crate::ping;
use crate::state::{Outcome, Running, State};
use crate::steps::{self, Step};

/// More changes than any connection makes.
const MAX_CHANGES: usize = 200;
const LAB_B: usize = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum End {
    Passed,
    Failed,
    /// Another round of the same step follows.
    NextRound,
    /// The person did not confirm.
    Declined,
    /// Only in tests: the process would have ended.
    Halted,
}

type Changed<L> = Interrupted<<L as Lab>::System>;
type Connection<L> = Tunnel<Changed<L>, <<L as Lab>::Adapter as Adapter>::Device>;

pub struct Harness<'a, L: Lab> {
    lab: &'a L,
    folder: &'a FilePath,
    owner: &'a mut dyn Owner,
    state: State,
    permit: Permit,
    /// What a step wants to have written down.
    notes: Vec<String>,
}

/// Counts what arrived in the adapter.
#[derive(Default)]
struct Arrived {
    pings: usize,
    dns: usize,
    other: usize,
}

struct Connected<L: Lab> {
    tunnel: Connection<L>,
    session: Shared<Changed<L>>,
    config: Config,
    /// The changes that connecting made.
    plan: Plan,
    changes: Arc<AtomicUsize>,
}

impl<'a, L: Lab + Clone + Send + 'static> Harness<'a, L> {
    /// `folder` holds the state. Fails if it is damaged.
    pub fn new(
        lab: &'a L,
        folder: &'a FilePath,
        owner: &'a mut dyn Owner,
        permit: &Permit,
    ) -> Result<Self> {
        let state = State::load(folder)
            .context("the state of the harness is damaged. Go back to the checkpoint")?;
        Ok(Self {
            lab,
            folder,
            owner,
            state,
            permit: permit.clone(),
            notes: Vec::new(),
        })
    }

    pub fn run(&mut self, step: &'static Step) -> Result<End> {
        if !self.permit.allows(step.name) {
            bail!("the approval does not include this step");
        }
        if self.state.stopped {
            bail!("an earlier step failed. Go back to the checkpoint before anything else");
        }
        if let Some(running) = &self.state.running {
            bail!(
                "the step {} was interrupted. Run recover first",
                running.step
            );
        }
        let is_first = step.name == "baseline";
        match self.state.baseline() {
            None if !is_first => bail!("run the step baseline first"),
            Some(_) if is_first => bail!("there is a baseline already"),
            Some(clean) => self
                .is_clean(&clean)
                .context("the network settings differ from the baseline. Nothing was done")?,
            None => {}
        }
        // The rounds of one series are confirmed once.
        let is_next_round = step.name == "kill" && self.state.next_end != State::default().next_end;
        if !is_next_round && !self.confirm(step)? {
            return Ok(End::Declined);
        }
        self.state.running = Some(Running {
            harness: self.permit.harness().to_owned(),
            step: step.name.to_owned(),
            since_unix: self.lab.now_unix(),
        });
        self.state.save(self.folder)?;
        let result = self.carry_out(step.name);
        self.finish(step.name, result)
    }

    /// Clean up after the process ended in the middle of a step.
    pub fn recover(&mut self) -> Result<End> {
        let Some(running) = self.state.running.clone() else {
            bail!("no step was interrupted");
        };
        if !self.permit.allows(&running.step) || self.permit.harness() != running.harness {
            bail!("recovery requires approval for the interrupted step and its original build");
        }
        let result = self.clean_up(&running);
        let end = self.finish(&running.step, result)?;
        match running.step.as_str() {
            "kill" if end == End::Passed => Ok(End::NextRound),
            _ => Ok(end),
        }
    }

    fn confirm(&mut self, step: &Step) -> Result<bool> {
        let number = steps::STEPS
            .iter()
            .position(|other| other.name == step.name)
            .map_or(0, |index| index + 1);
        self.owner.show(&steps::describe(number, step));
        let question = format!("Type {} to do this now: ", step.name);
        let is_confirmed = self.owner.ask(&question)? == step.name;
        if !is_confirmed {
            self.owner.show("Nothing was done.");
        }
        Ok(is_confirmed)
    }

    fn finish(&mut self, step: &str, result: Result<()>) -> Result<End> {
        if self.lab.is_halted() {
            return Ok(End::Halted);
        }
        let mut notes = std::mem::take(&mut self.notes);
        let passed = result.is_ok();
        if let Err(error) = result {
            notes.push(format!("{error:#}"));
        }
        let word = if passed { "PASSED" } else { "FAILED" };
        self.owner.show(&format!("{word} {step}"));
        for note in &notes {
            self.owner.show(&format!("  {note}"));
        }
        if !passed {
            self.owner
                .show("Stop here. Write this down and go back to the checkpoint.");
        }
        self.state.running = None;
        self.state.stopped = !passed;
        self.state.results.push(Outcome {
            step: step.to_owned(),
            passed,
            notes,
        });
        self.state.save(self.folder)?;
        Ok(if passed { End::Passed } else { End::Failed })
    }

    fn carry_out(&mut self, step: &str) -> Result<()> {
        match step {
            "baseline" => {
                let now = self.lab.snapshot()?;
                self.state.set_baseline(now);
                Ok(())
            }
            "adapter" => self.adapter(),
            "refuse-unknown-driver" => self.refuse_unknown_driver(),
            "crash-creating" => {
                let _adapter = self.create(false)?;
                self.end_here()
            }
            "refuse-race" => self.refuse_race(),
            "connect" => self.traffic(),
            "fail-write" => self.fail_every_change(),
            "kill" => self.end_at_next_change(),
            "keep-user-route" => {
                let _connected = self.connect(None)?;
                self.end_here()
            }
            "remove-adapter" => self.remove_adapter(),
            "unplug-network" => self.unplug_network(),
            "disable-network" => self.disable_network(),
            "replug-network" => self.replug_network(),
            "reboot" | "power-off" => self.restart(),
            _ => bail!("the harness does not know this step"),
        }
    }

    fn baseline(&self) -> Result<Snapshot> {
        self.state.baseline().context("there is no baseline")
    }

    /// Compare the network settings. Windows needs a moment for some of them.
    fn is_clean(&self, expected: &Snapshot) -> Result<()> {
        let mut different = String::new();
        for _ in 0..15 {
            let now = self.lab.snapshot()?;
            if now == *expected {
                return Ok(());
            }
            let missing = expected
                .iter()
                .filter(|(key, value)| now.get(key) != Some(value));
            let added = now
                .iter()
                .filter(|(key, value)| expected.get(key) != Some(value));
            different = format!(
                "missing or changed: {:?}, new: {:?}",
                missing.collect::<Vec<_>>(),
                added.collect::<Vec<_>>()
            );
            self.lab.sleep(Duration::from_secs(1));
        }
        bail!(different)
    }

    /// Also nothing may be left in the journal.
    fn is_undone(&self, expected: &Snapshot) -> Result<()> {
        let journal = self.lab.journal(false)?;
        let session = Session::open(self.lab.system(), &journal)
            .map_err(|failure| anyhow::anyhow!("the journal cannot be used: {failure:?}"))?;
        ensure!(session.pending() == 0, "the journal is not empty");
        self.is_clean(expected)
    }

    /// End this process as a crash would.
    fn end_here(&self) -> Result<()> {
        self.lab.halt();
        bail!("the process did not end")
    }

    fn create(&mut self, without_record: bool) -> io::Result<L::Adapter> {
        let journal = self.lab.journal(without_record)?;
        self.create_with(&journal)
    }

    /// The folder can be open only once.
    fn create_with(&mut self, journal: &PrivateFolder) -> io::Result<L::Adapter> {
        let notes = &mut self.notes;
        let mut warn = |message: &str| {
            let note = format!("warning: {message}");
            if !notes.contains(&note) {
                notes.push(note);
            }
        };
        self.lab.create(journal, &mut warn)
    }

    fn connect(&mut self, point: Option<Point>) -> Result<Connected<L>> {
        let (connected, _) = self.try_connect(point)?;
        connected.map_err(|error| {
            let left = if error.is_clean {
                ""
            } else {
                ", and something is left"
            };
            anyhow::anyhow!("cannot connect: {}{left}", error.cause)
        })
    }

    /// Also returns how many changes were tried.
    fn try_connect(
        &mut self,
        point: Option<Point>,
    ) -> Result<(Result<Connected<L>, Unconnected>, usize)> {
        let journal = self.lab.journal(false)?;
        let changes = Arc::new(AtomicUsize::new(0));
        let halting = self.lab.clone();
        let system = Interrupted::new(self.lab.system(), point, Arc::clone(&changes), move || {
            halting.halt();
        });
        let session = Session::open(system, &journal)
            .map_err(|failure| anyhow::anyhow!("the journal cannot be used: {failure:?}"))?;
        let session = Arc::new(Mutex::new(session));
        let paths = self.lab.paths()?;
        let paths: Vec<Path> = paths.into_iter().flatten().collect();
        ensure!(paths.len() == 2, "Lab-A and Lab-B are not both connected");
        let adapter = self.create_with(&journal)?;
        let config = config(adapter.interface(), SERVERS[0], paths);
        let mut plan = Plan::default();
        let result = connection::connect(&session, adapter, &config, |_| {
            let now = self.lab.snapshot()?;
            plan = Plan::connect(&config, &now).unwrap_or_default();
            Ok(now)
        });
        let count = changes.load(Ordering::SeqCst);
        let connected = result.map(|tunnel| Connected {
            tunnel,
            session,
            config,
            plan,
            changes,
        });
        Ok((connected, count))
    }

    /// Move packets while the person does something. Returns what was typed.
    fn hold(&mut self, connected: &mut Connected<L>, text: &str) -> Result<(String, Arrived)> {
        let stop = AtomicBool::new(false);
        let tunnel = &mut connected.tunnel;
        let (answer, arrived) = std::thread::scope(|scope| {
            let pump = scope.spawn(|| pump(tunnel, &stop));
            let answer = self.owner.ask(text);
            stop.store(true, Ordering::SeqCst);
            (answer, pump.join())
        });
        let arrived = arrived.map_err(|_| anyhow::anyhow!("the packet loop has a bug"))?;
        Ok((answer?, arrived))
    }

    fn disconnect(&mut self, mut connected: Connected<L>) -> Result<()> {
        connected
            .tunnel
            .shutdown()
            .context("disconnecting left something behind")?;
        ensure!(
            lock(&connected.session).pending() == 0,
            "the journal is not empty"
        );
        Ok(())
    }

    fn adapter(&mut self) -> Result<()> {
        let clean = self.baseline()?;
        for _ in 0..2 {
            let adapter = self.create(false)?;
            let key = Key::Mtu(adapter.interface());
            let mtu = match self.lab.snapshot()?.get(&key) {
                Some(Value::Mtu(mtu)) => *mtu,
                _ => bail!("the adapter has no packet size"),
            };
            let adapter = match adapter.start(mtu - 1) {
                Ok(_) => bail!("a wrong packet size was accepted"),
                Err((adapter, _)) => adapter,
            };
            let mut device = adapter
                .start(mtu)
                .map_err(|(_, error)| error)
                .context("the adapter does not start")?;
            let handle = device.shutdown_handle();
            let stopper = std::thread::spawn(move || handle.request_shutdown());
            let until = Instant::now() + Duration::from_secs(10);
            let mut woken = false;
            while !woken && Instant::now() < until {
                let reason = device.wait(&[], Some(until))?;
                woken = reason == multilink_windows::WakeReason::Shutdown;
                // Windows itself sends packets through a new adapter.
                while !woken && device.read_packet().is_ok() {}
            }
            stopper
                .join()
                .map_err(|_| anyhow::anyhow!("a thread has a bug"))??;
            ensure!(woken, "the stop request did not arrive");
            device.shutdown().context("closing the adapter")?;
            device.shutdown().context("closing the adapter again")?;
            self.lab.sleep(Duration::from_secs(30));
            self.is_undone(&clean)?;
        }
        Ok(())
    }

    fn refuse_unknown_driver(&mut self) -> Result<()> {
        self.create(false)?.close()?;
        let refused = self.create(true);
        self.was_refused(refused)
    }

    fn was_refused(&mut self, result: io::Result<L::Adapter>) -> Result<()> {
        match result {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                self.notes.push(format!("refused: {error}"));
                let clean = self.baseline()?;
                self.is_undone(&clean)
            }
            Err(error) => Err(error).context("it failed for another reason"),
            Ok(adapter) => {
                adapter.close()?;
                bail!("the adapter was created, but it had to be refused")
            }
        }
    }

    fn refuse_race(&mut self) -> Result<()> {
        let journal = self.lab.journal(false)?;
        let mut asked = None;
        let owner = &mut *self.owner;
        let mut warn = |_: &str| {
            asked.get_or_insert_with(|| {
                owner.ask("Now: & C:\\G3\\GuestNic.ps1 NameConflict\nThen press Enter: ")
            });
        };
        let result = self.lab.create(&journal, &mut warn);
        drop(journal);
        let Some(asked) = asked else {
            if let Ok(adapter) = result {
                adapter.close()?;
            }
            bail!("there was no warning to stop at, so nothing was tested");
        };
        let outcome = asked
            .map_err(Into::into)
            .and_then(|_| self.was_refused(result));
        self.owner
            .ask("Now: & C:\\G3\\GuestNic.ps1 RestoreName\nThen press Enter: ")?;
        outcome
    }

    fn traffic(&mut self) -> Result<()> {
        let mut connected = self.connect(None)?;
        let (answer, arrived) = self.hold(
            &mut connected,
            "Connected. Do the checks for a connected computer in the plan.\n\
             Type yes if all of them were as expected: ",
        )?;
        self.notes.push(format!(
            "arrived in the tunnel: {} pings, {} DNS packets, {} others",
            arrived.pings, arrived.dns, arrived.other
        ));
        self.disconnect(connected)?;
        let clean = self.baseline()?;
        self.is_undone(&clean)?;
        ensure!(answer == "yes", "a check had another result: {answer}");
        ensure!(arrived.pings > 0, "no ping went through the tunnel");
        ensure!(arrived.dns > 0, "no DNS packet went through the tunnel");
        let answer = self.owner.ask(
            "Disconnected. Do the checks for a disconnected computer in the plan.\n\
             Type yes if all of them were as expected: ",
        )?;
        ensure!(answer == "yes", "a check had another result: {answer}");
        Ok(())
    }

    fn fail_every_change(&mut self) -> Result<()> {
        let clean = self.baseline()?;
        for number in 1..=MAX_CHANGES {
            let point = Point {
                number,
                event: Event::Fail,
            };
            let (result, _) = self.try_connect(Some(point))?;
            let tried = match result {
                Ok(connected) => {
                    let changes = Arc::clone(&connected.changes);
                    self.disconnect(connected)
                        .with_context(|| format!("change {number} failed"))?;
                    changes.load(Ordering::SeqCst)
                }
                Err(error) => {
                    ensure!(
                        error.is_clean,
                        "change {number} failed, and something is left"
                    );
                    number
                }
            };
            self.is_undone(&clean)
                .with_context(|| format!("after change {number} failed"))?;
            if tried < number {
                self.notes
                    .push(format!("{} changes failed once", number - 1));
                return Ok(());
            }
        }
        bail!("there are too many changes")
    }

    fn end_at_next_change(&mut self) -> Result<()> {
        let point = self.state.next_end;
        ensure!(point.number <= MAX_CHANGES, "there are too many changes");
        self.owner.show(&format!(
            "This time the program ends at change {} ({:?}).",
            point.number, point.event
        ));
        // Stored before anything happens: this process will not come back.
        self.state.next_end = match point.event {
            Event::EndBefore => Point {
                event: Event::EndAfter,
                ..point
            },
            _ => Point {
                number: point.number + 1,
                event: Event::EndBefore,
            },
        };
        self.state.save(self.folder)?;
        let connected = self.connect(Some(point))?;
        let changes = Arc::clone(&connected.changes);
        self.disconnect(connected)?;
        let tried = changes.load(Ordering::SeqCst);
        ensure!(tried < point.number, "the process did not end");
        self.notes.push(format!(
            "the program ended before and after {tried} changes"
        ));
        self.state.next_end = State::default().next_end;
        let clean = self.baseline()?;
        self.is_undone(&clean)
    }

    fn remove_adapter(&mut self) -> Result<()> {
        let mut connected = self.connect(None)?;
        let text = format!(
            "Connected. Now: {}\nThen press Enter: ",
            steps::REMOVE_OUR_ADAPTER
        );
        self.hold(&mut connected, &text)?;
        let interface = connected.config.adapter;
        let is_gone = self
            .lab
            .snapshot()?
            .keys()
            .all(|key| key.interface() != interface);
        self.disconnect(connected)?;
        let clean = self.baseline()?;
        self.is_undone(&clean)?;
        ensure!(
            is_gone,
            "the adapter was not removed, so nothing was tested"
        );
        let answer = self.owner.ask(
            "Disconnected. Now: netsh wfp show filters file=C:\\G3\\filters.xml; \
             Select-String MultiLink C:\\G3\\filters.xml\nType yes if it finds nothing: ",
        )?;
        ensure!(answer == "yes", "filters are left: {answer}");
        Ok(())
    }

    /// A connection that has changed its server.
    fn connect_and_change_server(&mut self) -> Result<Connected<L>> {
        let mut connected = self.connect(None)?;
        connected.config.server = SERVERS[1];
        let now = self.lab.snapshot()?;
        let change = Plan::replace_server(&connected.config, &now, &connected.plan)
            .map_err(|error| anyhow::anyhow!("cannot change the server: {error:?}"))?;
        lock(&connected.session)
            .apply(&change)
            .map_err(|failure| anyhow::anyhow!("cannot change the server: {failure:?}"))?;
        Ok(connected)
    }

    fn unplug_network(&mut self) -> Result<()> {
        let mut connected = self.connect_and_change_server()?;
        let gone = connected.config.paths[LAB_B].interface;
        let text = format!("Now: {}\nThen press Enter: ", steps::REMOVE_LAB_B);
        self.hold(&mut connected, &text)?;
        let is_gone = self.lab.paths()?[LAB_B].is_none();
        self.disconnect(connected)?;
        ensure!(is_gone, "Lab-B was not removed, so nothing was tested");
        let mut clean = self.baseline()?;
        clean.retain(|key, _| key.interface() != gone);
        self.is_undone(&clean)?;
        self.notes
            .push("go back to the checkpoint, because Lab-B is missing".to_owned());
        Ok(())
    }

    fn disable_network(&mut self) -> Result<()> {
        let mut connected = self.connect_and_change_server()?;
        let path = connected.config.paths[LAB_B];
        self.hold(
            &mut connected,
            "Now: & C:\\G3\\GuestNic.ps1 DisableB\nThen press Enter: ",
        )?;
        let is_off = self.lab.paths()?[LAB_B].is_none();
        let route = Key::Route(path.interface, SERVERS[0], 32, path.gateway);
        let missing = lock(&connected.session).system().adapter_missing(route);
        self.notes.push(match missing {
            Ok(true) => "switched off: Windows calls the adapter missing".to_owned(),
            Ok(false) => "switched off: Windows calls the adapter present".to_owned(),
            Err(error) => format!("switched off: unclear whether it is missing ({error})"),
        });
        let session = Arc::clone(&connected.session);
        let first = self.disconnect(connected);
        self.notes.push(match &first {
            Ok(()) => "disconnecting worked while it was switched off".to_owned(),
            Err(error) => format!("disconnecting did not work while it was off: {error:#}"),
        });
        self.owner.ask(
            "Now: & C:\\G3\\GuestNic.ps1 EnableB\nWait until it has its address, then press Enter: ",
        )?;
        if first.is_err() {
            lock(&session)
                .cleanup()
                .map_err(|failure| anyhow::anyhow!("something is left: {failure:?}"))?;
        }
        drop(session);
        let clean = self.baseline()?;
        self.is_undone(&clean)?;
        ensure!(is_off, "Lab-B was not switched off, so nothing was tested");
        Ok(())
    }

    fn replug_network(&mut self) -> Result<()> {
        let mut connected = self.connect_and_change_server()?;
        let old = connected.config.paths[LAB_B].interface;
        let text = format!(
            "Now: {}\nAnd then: {}\nThen press Enter: ",
            steps::REMOVE_LAB_B,
            steps::RETURN_LAB_B
        );
        self.hold(&mut connected, &text)?;
        let paths: Vec<Path> = self.lab.paths()?.into_iter().flatten().collect();
        let results = lock(&connected.session).follow_paths(SERVERS[1], &paths);
        let new = paths.get(LAB_B).copied();
        let route = new.map(|path| Key::Route(path.interface, SERVERS[1], 32, path.gateway));
        let now = self.lab.snapshot()?;
        let has_route = route.is_some_and(|route| now.contains_key(&route));
        self.disconnect(connected)?;
        let new = new.context("Lab-B did not come back")?.interface;
        let clean = self
            .baseline()?
            .into_iter()
            .map(|(key, value)| (moved(key, old, new), value));
        self.is_undone(&clean.collect())?;
        ensure!(
            results.get(LAB_B) == Some(&Ok(true)),
            "the route was not added again: {results:?}"
        );
        ensure!(has_route, "Windows does not have the route");
        self.notes
            .push("go back to the checkpoint, because Lab-B is a new adapter".to_owned());
        Ok(())
    }

    fn restart(&mut self) -> Result<()> {
        let mut connected = self.connect(None)?;
        self.hold(
            &mut connected,
            "Connected. Restart Windows or turn the machine off, as the plan says.\n\
             Press Enter only to give up: ",
        )?;
        self.disconnect(connected)?;
        bail!("the machine was not restarted, so nothing was tested")
    }

    fn clean_up(&mut self, running: &Running) -> Result<()> {
        let mut expected = match running.step.as_str() {
            // It ended before it had one. Nothing was changed then.
            "baseline" => bail!("the first step ended early"),
            _ => self.baseline()?,
        };
        let is_planned = steps::find(&running.step).is_some_and(|step| step.ends);
        let restarted = self.lab.started_unix() > running.since_unix;
        let mut own_route = None;
        if running.step == "keep-user-route" {
            let text = format!("Now: {}\nThen press Enter: ", steps::USER_ROUTE);
            self.owner.ask(&text)?;
            let path = self.lab.paths()?[0].context("Lab-A is not connected")?;
            let key = Key::Route(path.interface, SERVERS[0], 32, path.gateway);
            expected.insert(key, Value::Metric(1));
            own_route = Some(key);
        }
        self.is_undone(&expected)?;
        if let Some(key) = own_route {
            let text = format!(
                "Your route is still there. Now: {}\nThen press Enter: ",
                steps::REMOVE_USER_ROUTE
            );
            self.owner.ask(&text)?;
            expected.remove(&key);
        }
        // The next start must also accept what is left of Wintun.
        self.create(false)
            .context("the next start does not work")?
            .close()?;
        self.is_undone(&expected)?;
        ensure!(
            is_planned,
            "the step ended unexpectedly. Everything is cleaned up"
        );
        let needs_restart = ["reboot", "power-off"].contains(&running.step.as_str());
        ensure!(
            restarted || !needs_restart,
            "the machine was not restarted, so nothing was tested"
        );
        Ok(())
    }
}

fn config(adapter: Interface, server: Ipv4Addr, paths: Vec<Path>) -> Config {
    Config {
        adapter,
        client: CLIENT,
        prefix: PREFIX,
        mtu: MTU,
        server,
        paths,
        dns: DnsPolicy::Tunnel(PEER),
        // The plan names this change, and the person has confirmed the step.
        ipv6_consent: true,
    }
}

/// The same setting on an adapter that has another number now.
fn moved(key: Key, old: Interface, new: Interface) -> Key {
    let change = |interface| if interface == old { new } else { interface };
    match key {
        Key::Address(interface, address) => Key::Address(change(interface), address),
        Key::Mtu(interface) => Key::Mtu(change(interface)),
        Key::Route(interface, to, prefix, gateway) => {
            Key::Route(change(interface), to, prefix, gateway)
        }
        Key::Dns(interface) => Key::Dns(change(interface)),
        Key::BlockIpv6(interface) => Key::BlockIpv6(change(interface)),
    }
}

/// Runs until it should stop, or until the adapter is gone.
fn pump<S: System, D: Device>(tunnel: &mut Tunnel<S, D>, stop: &AtomicBool) -> Arrived {
    let mut arrived = Arrived::default();
    while !stop.load(Ordering::SeqCst) {
        let until = Instant::now() + Duration::from_millis(100);
        if tunnel.wait(&[], Some(until)).is_err() {
            break;
        }
        // In turns, so that a flood cannot keep it from stopping.
        for _ in 0..64 {
            let packet = match tunnel.read_packet() {
                Ok(packet) => packet,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => return arrived,
            };
            if let Some(answer) = ping::answer(&packet, PEER.octets()) {
                arrived.pings += 1;
                // A full adapter loses the answer, like a real network.
                let _ = tunnel.write_packet(&answer);
            } else if is_dns(&packet) {
                arrived.dns += 1;
            } else {
                arrived.other += 1;
            }
        }
    }
    arrived
}

fn is_dns(packet: &[u8]) -> bool {
    let header = usize::from(packet[0] & 15) * 4;
    let port = packet.get(header + 2..header + 4);
    [6, 17].contains(&packet[9]) && packet[16..20] == PEER.octets() && port == Some(&[0, 53])
}
