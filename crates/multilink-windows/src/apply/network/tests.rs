//! The rules for a system without owner labels, against a simulated Windows.
mod paths;

use super::*;
use crate::{
    apply::{Session, tests::fixture},
    folder::tests::Temp,
    plan::{Plan, Snapshot, tests::config},
};
use std::{collections::BTreeSet, io::ErrorKind};

const ADAPTER: u128 = 1 << 100;

/// Keeps values and when they were made, and nothing about who made them.
#[derive(Clone)]
pub(crate) struct Simulated {
    pub state: BTreeMap<Key, (Value, u64)>,
    boot: u32,
    pub uptime: u64,
    pub actions: usize,
    /// The action with this number has an effect, but reports an error.
    pub fails_at: Option<usize>,
    /// Then it has no effect either.
    pub without_effect: bool,
    collision: Option<Key>,
    /// Adapters that are gone.
    pub gone: BTreeSet<Interface>,
    /// Windows can keep the identity of an adapter that is gone.
    pub remembers_gone: bool,
    /// Windows does not say whether an adapter is there.
    pub unclear: bool,
    /// This adapter disappears just before the action with this number.
    pub disappears_at: Option<(Interface, usize)>,
}

impl Simulated {
    pub fn new(initial: &Snapshot) -> Self {
        Self {
            state: initial.iter().map(|(k, v)| (*k, (v.clone(), 5))).collect(),
            boot: 1,
            uptime: 1000,
            actions: 0,
            fails_at: None,
            without_effect: false,
            collision: None,
            gone: BTreeSet::new(),
            remembers_gone: false,
            unclear: false,
            disappears_at: None,
        }
    }

    pub fn values(&self) -> Snapshot {
        self.state
            .iter()
            .map(|(k, (v, _))| (*k, v.clone()))
            .collect()
    }

    pub fn user_adds(&mut self, key: Key, value: Value) {
        self.state.insert(key, (value, self.uptime));
    }

    /// The adapter and the filters end with the process.
    pub fn process_ends(mut self) -> Self {
        self.adapter_disappears(101);
        self.state.retain(|key, _| key.interface() != 101);
        self
    }

    /// Its settings go with it. Filters belong to the process and stay.
    pub fn adapter_disappears(&mut self, gone: Interface) {
        self.gone.insert(gone);
        self.state
            .retain(|key, _| key.interface() != gone || matches!(key, Key::BlockIpv6(_)));
    }

    fn set(&mut self, key: Key, value: Value) {
        let made = match (&key, self.state.get(&key)) {
            (Key::Mtu(_) | Key::Dns(_), Some((_, made))) => *made,
            (_, None) => self.uptime,
            _ => panic!("Windows refuses to add {key:?} twice"),
        };
        self.state.insert(key, (value, made));
    }
}

impl Os for Simulated {
    fn find(&self, key: Key) -> io::Result<Option<Found>> {
        Ok(self.state.get(&key).map(|(value, made)| Found {
            value: value.clone(),
            age: matches!(key, Key::Route(..)).then(|| self.uptime - made),
        }))
    }

    fn origin(&self, key: Key) -> io::Result<Origin> {
        if self.gone.contains(&key.interface()) && !self.remembers_gone {
            return Err(ErrorKind::NotFound.into());
        }
        Ok(Origin {
            interface: match key.interface() {
                101 => ADAPTER,
                other => other.into(),
            },
            boot: Some(self.boot),
            uptime: self.uptime,
        })
    }

    fn present(&self, interface: Interface) -> io::Result<bool> {
        match self.unclear {
            true => Err(ErrorKind::Other.into()),
            false => Ok(!self.gone.contains(&interface)),
        }
    }

    fn act(&mut self, action: &Action) -> io::Result<()> {
        self.actions += 1;
        self.uptime += 1;
        if let Some((interface, at)) = self.disappears_at
            && at == self.actions
        {
            self.adapter_disappears(interface);
        }
        if let Action::AddRoute(Route { interface, .. }, _)
        | Action::RemoveRoute(Route { interface, .. })
        | Action::AddAddress(interface, ..) = action
            && self.gone.contains(interface)
        {
            return Err(ErrorKind::NotFound.into());
        }
        let fails = self.fails_at == Some(self.actions);
        if fails && self.without_effect {
            return Err(ErrorKind::Other.into());
        }
        match action.clone() {
            Action::AddAddress(i, ip, prefix) => {
                self.set(Key::Address(i, ip), Value::Prefix(prefix));
            }
            Action::RemoveAddress(i, ip) => {
                self.state.remove(&Key::Address(i, ip)).unwrap();
            }
            Action::SetMtu(i, mtu) => self.set(Key::Mtu(i), Value::Mtu(mtu)),
            Action::AddRoute(route, metric) => {
                self.set(route.key(), Value::Metric(metric));
                if self.collision == Some(route.key()) {
                    // Another application just installed this exact route.
                    return Err(ErrorKind::AlreadyExists.into());
                }
            }
            Action::RemoveRoute(route) => {
                self.state.remove(&route.key()).unwrap();
            }
            Action::SetDns(i, servers) if servers.is_empty() => {
                self.set(Key::Dns(i), Value::Automatic);
            }
            Action::SetDns(i, servers) => self.set(Key::Dns(i), Value::Servers(servers)),
            Action::Block { adapter, dns } => {
                let value = match dns {
                    true => Value::BlockOutboundIpv6AndDns,
                    false => Value::BlockOutboundIpv6,
                };
                self.set(Key::BlockIpv6(adapter), value);
            }
            Action::Unblock => self.state.retain(|k, _| !matches!(k, Key::BlockIpv6(_))),
        }
        if fails {
            return Err(ErrorKind::Other.into());
        }
        Ok(())
    }
}

pub(crate) fn open(os: Simulated, dir: &Temp) -> Result<Session<Network<Simulated>>, Failure> {
    Session::open(Network::new(os, ADAPTER), &dir.0)
}

pub(crate) fn os(session: &Session<Network<Simulated>>) -> &Simulated {
    session.system().os()
}

pub(crate) fn os_mut(session: &mut Session<Network<Simulated>>) -> &mut Simulated {
    &mut session.system.os
}

/// What remains of a snapshot when the adapter is gone.
pub(crate) fn without_adapter(mut all: Snapshot) -> Snapshot {
    all.retain(|key, _| key.interface() != 101);
    all
}

#[test]
fn connecting_and_disconnecting_much_later_changes_nothing() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = open(Simulated::new(&initial), &dir).unwrap();
    s.apply(&plan).unwrap();
    for step in plan.steps() {
        assert_eq!(os(&s).values().get(&step.key), step.after.as_ref());
    }
    os_mut(&mut s).uptime += 90_000;
    s.cleanup().unwrap();
    assert_eq!(os(&s).values(), initial);
    assert_eq!(s.pending(), 0);
}

// Characterize ADR-0053's known ambiguity. Both paths currently remove a
// foreign /32 made inside the timestamp window.
fn restart_without_saved_refusal(fail_reject: bool) {
    let (initial, plan) = fixture();
    let (i, step) = plan
        .steps()
        .iter()
        .enumerate()
        .find(|(_, s)| matches!(s.key, Key::Route(_, _, 32, _)))
        .unwrap();
    let dir = Temp::new();
    let mut sim = Simulated::new(&initial);
    sim.collision = Some(step.key);
    let mut session = open(sim, &dir).unwrap();
    for (index, before) in plan.steps()[..i].iter().enumerate() {
        session.apply_step(index, before).unwrap();
    }
    let mut intent = session.prepare(i, step).unwrap();
    let error = session.system.write(step, Some(intent.owner)).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(session.system.read(step.key).unwrap(), step.after);
    if fail_reject {
        intent.foreign = true;
        // Block staging after the original intent has been published.
        let staging = dir.0.path().join(format!("{:020}.pending", intent.owner));
        std::fs::create_dir(&staging).unwrap();
        let code = std::fs::remove_file(&staging).unwrap_err().raw_os_error();
        assert!(code.is_some());
        let failure = session
            .journal
            .as_ref()
            .unwrap()
            .reject(&intent)
            .unwrap_err();
        std::fs::remove_dir(&staging).unwrap();
        assert_eq!(
            failure,
            Failure::Journal {
                operation: "remove file",
                os_code: code
            }
        );
    }
    let after = os(&session).clone();
    drop(session); // Process loss before rollback can retire the original intent.
    let recovered = open(after, &dir).unwrap();
    assert_eq!(
        recovered.system.read(step.key).unwrap(),
        None,
        "known loss of an identical foreign route"
    );
}

#[test]
fn failed_reject_then_restart_can_delete_another_programs_route() {
    restart_without_saved_refusal(true);
}

#[test]
fn crash_immediately_before_reject_can_delete_another_programs_route() {
    restart_without_saved_refusal(false);
}

#[test]
fn an_identical_route_won_by_another_process_survives_rollback_and_restart() {
    let (initial, plan) = fixture();
    for (i, step) in plan.steps().iter().enumerate() {
        if !matches!(step.key, Key::Route(..)) {
            continue;
        }
        let dir = Temp::new();
        let mut sim = Simulated::new(&initial);
        sim.collision = Some(step.key);
        let mut s = open(sim, &dir).unwrap();
        for (index, before) in plan.steps()[..i].iter().enumerate() {
            s.apply_step(index, before).unwrap();
        }
        assert_eq!(s.apply_step(i, step), Err(Failure::Apply(i)));
        assert!(!s.system.written.contains_key(&step.key));
        assert_eq!(s.cleanup().is_err(), step.key.is_capture());
        assert_eq!(s.system.read(step.key).unwrap(), step.after);
        let mut after = os(&s).clone();
        drop(s);
        if step.key.is_capture() {
            assert!(matches!(open(after.clone(), &dir), Err(Failure::Rollback)));
            // A foreign capture keeps the protections until it disappears.
            after.state.remove(&step.key);
        }
        let recovered = open(after, &dir).unwrap();
        assert_eq!(recovered.pending(), 0);
        if !step.key.is_capture() {
            assert_eq!(recovered.system.read(step.key).unwrap(), step.after);
        }
    }
}

#[test]
fn a_crash_at_any_step_leaves_nothing_behind() {
    let (mut initial, plan) = fixture();
    // A route of the user next to ours.
    let own = Key::Route(20, [198, 18, 0, 0].into(), 15, [198, 51, 100, 1].into());
    initial.insert(own, Value::Metric(1));
    for step in 1..=plan.steps().len() {
        for (acted, adapter_survives) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let dir = Temp::new();
            let mut s = open(Simulated::new(&initial), &dir).unwrap();
            for (i, change) in plan.steps()[..step - 1].iter().enumerate() {
                s.apply_step(i, change).unwrap();
            }
            let change = &plan.steps()[step - 1];
            let intent = s.prepare(step - 1, change).unwrap();
            if acted {
                s.system.write(change, Some(intent.owner)).unwrap();
            }
            let mut after = os(&s).clone();
            drop(s);
            after.uptime += 3600;
            let expected = match adapter_survives {
                true => initial.clone(),
                false => {
                    after = after.process_ends();
                    without_adapter(initial.clone())
                }
            };
            let s = open(after, &dir).unwrap();
            assert_eq!(os(&s).values(), expected, "step {step}");
            assert_eq!(s.pending(), 0);
        }
    }
}

#[test]
fn a_failed_step_is_undone_even_if_it_had_an_effect() {
    let (initial, plan) = fixture();
    for step in 1..=plan.steps().len() {
        for without_effect in [false, true] {
            let dir = Temp::new();
            let mut system = Simulated::new(&initial);
            system.fails_at = Some(step);
            system.without_effect = without_effect;
            let mut s = open(system, &dir).unwrap();
            assert_eq!(s.apply(&plan), Err(Failure::Apply(step - 1)));
            assert_eq!(os(&s).values(), initial);
            assert_eq!(s.pending(), 0);
        }
    }
}

/// Add two new routes on the adapters 20 and 40, then remove the old ones.
fn other_server(connected: &Snapshot, plan: &Plan) -> Plan {
    let mut cfg = config();
    cfg.server = [203, 0, 113, 9].into();
    Plan::replace_server(&cfg, connected, plan).unwrap()
}

/// Connect and change the server an hour later. Its old routes are removed.
fn changed_server(
    dir: &Temp,
    fails_at: Option<usize>,
    without_effect: bool,
) -> (Session<Network<Simulated>>, Snapshot) {
    let (initial, plan) = fixture();
    let mut s = open(Simulated::new(&initial), dir).unwrap();
    s.apply(&plan).unwrap();
    let connected = os(&s).values();
    let delta = other_server(&connected, &plan);
    let system = os_mut(&mut s);
    system.uptime += 3600;
    system.without_effect = without_effect;
    system.fails_at = fails_at.map(|step| system.actions + step);
    assert_eq!(s.apply(&delta).is_err(), fails_at.is_some());
    os_mut(&mut s).uptime += 3600;
    (s, connected)
}

#[test]
fn a_failed_server_change_restores_the_old_routes_and_still_owns_them() {
    for step in 1..=4 {
        for without_effect in [false, true] {
            let dir = Temp::new();
            let (mut s, connected) = changed_server(&dir, Some(step), without_effect);
            assert_eq!(os(&s).values(), connected, "step {step}");
            s.cleanup().unwrap();
            assert_eq!(os(&s).values(), fixture().0, "step {step}");
        }
    }
}

#[test]
fn a_failed_undo_is_tried_again() {
    let (initial, plan) = fixture();
    for step in 1..=plan.steps().len() {
        for without_effect in [false, true] {
            let dir = Temp::new();
            let mut s = open(Simulated::new(&initial), &dir).unwrap();
            s.apply(&plan).unwrap();
            let system = os_mut(&mut s);
            system.fails_at = Some(system.actions + step);
            system.without_effect = without_effect;
            assert_eq!(s.cleanup(), Err(Failure::Rollback));
            os_mut(&mut s).uptime += 60;
            s.cleanup().unwrap();
            assert_eq!(os(&s).values(), initial, "step {step}");
        }
    }
}

#[test]
fn a_failed_packet_size_change_keeps_the_earlier_one_ours() {
    let (initial, plan) = fixture();
    for without_effect in [false, true] {
        let dir = Temp::new();
        let mut s = open(Simulated::new(&initial), &dir).unwrap();
        s.apply(&plan).unwrap();
        let smaller = Plan::change_mtu(101, &os(&s).values(), 1200).unwrap();
        let system = os_mut(&mut s);
        system.fails_at = Some(system.actions + 1);
        system.without_effect = without_effect;
        s.apply(&smaller).unwrap_err();
        assert_eq!(os(&s).values()[&Key::Mtu(101)], Value::Mtu(1400));
        s.cleanup().unwrap();
        assert_eq!(os(&s).values(), initial);
    }
}

#[test]
fn everything_goes_after_a_server_change() {
    let dir = Temp::new();
    let (mut s, _) = changed_server(&dir, None, false);
    s.cleanup().unwrap();
    assert_eq!(os(&s).values(), fixture().0);

    let dir = Temp::new();
    let (s, _) = changed_server(&dir, None, false);
    let after = os(&s).clone().process_ends();
    drop(s);
    let s = open(after, &dir).unwrap();
    assert_eq!(os(&s).values(), without_adapter(fixture().0));
}

#[test]
fn a_route_that_the_user_made_in_place_of_ours_stays() {
    let (_, plan) = fixture();
    let ours = &plan.steps()[2];
    for crash in [false, true] {
        let dir = Temp::new();
        let mut s = open(Simulated::new(&fixture().0), &dir).unwrap();
        s.apply(&plan).unwrap();
        let system = os_mut(&mut s);
        system.uptime += 60;
        system.user_adds(ours.key, ours.after.clone().unwrap());
        if crash {
            let after = os(&s).clone().process_ends();
            drop(s);
            s = open(after, &dir).unwrap();
        } else {
            s.cleanup().unwrap();
        }
        assert_eq!(os(&s).values().get(&ours.key), ours.after.as_ref());
        assert_eq!(s.pending(), 0);
    }
}

#[test]
fn an_old_server_route_that_the_user_adds_again_stays() {
    let dir = Temp::new();
    let (mut s, connected) = changed_server(&dir, None, false);
    let old = fixture().1.steps()[2].key;
    os_mut(&mut s).user_adds(old, connected[&old].clone());
    s.cleanup().unwrap();
    assert_eq!(os(&s).values().get(&old), connected.get(&old));
}

#[test]
fn after_a_restart_an_equal_route_belongs_to_the_user() {
    let (initial, plan) = fixture();
    let dir = Temp::new();
    let mut s = open(Simulated::new(&initial), &dir).unwrap();
    s.apply(&plan).unwrap();
    let mut after = os(&s).clone().process_ends();
    drop(s);
    after.boot += 1;
    // Even made at the same uptime as ours.
    let s = open(after.clone(), &dir).unwrap();
    assert_eq!(os(&s).values(), after.values());
    assert_eq!(s.pending(), 0);
}

#[test]
fn the_filters_go_even_if_the_adapter_disappeared() {
    let (initial, plan) = fixture();
    let block = plan
        .steps()
        .iter()
        .position(|step| matches!(step.key, Key::BlockIpv6(_)))
        .unwrap();
    // While connected, and at every moment of connecting with filters.
    for steps in block + 1..=plan.steps().len() {
        let dir = Temp::new();
        let mut s = open(Simulated::new(&initial), &dir).unwrap();
        for (i, change) in plan.steps()[..steps].iter().enumerate() {
            s.apply_step(i, change).unwrap();
        }
        os_mut(&mut s).adapter_disappears(101);
        assert!(os(&s).values().contains_key(&plan.steps()[block].key));
        assert_eq!(s.cleanup(), Ok(()), "after step {steps}");
        assert_eq!(os(&s).values(), without_adapter(initial.clone()));
        assert_eq!(s.pending(), 0);
    }
}

#[test]
fn a_failed_removal_of_the_filters_is_tried_again_without_the_adapter() {
    let (initial, plan) = fixture();
    for without_effect in [false, true] {
        // The filters, and the routes to the server on other adapters.
        let left = plan
            .steps()
            .iter()
            .filter(|step| step.key.interface() != 101 || matches!(step.key, Key::BlockIpv6(_)))
            .count();
        for step in 1..=left {
            let dir = Temp::new();
            let mut s = open(Simulated::new(&initial), &dir).unwrap();
            s.apply(&plan).unwrap();
            let system = os_mut(&mut s);
            system.adapter_disappears(101);
            system.fails_at = Some(system.actions + step);
            system.without_effect = without_effect;
            assert_eq!(s.cleanup(), Err(Failure::Rollback), "action {step}");
            assert_eq!(s.cleanup(), Ok(()), "action {step}");
            assert_eq!(os(&s).values(), without_adapter(initial.clone()));
            assert_eq!(s.pending(), 0);
        }
    }
}

/// Only the memory of this process replaces the adapter, and only to remove.
#[test]
fn without_the_adapter_nothing_else_is_decided_or_changed() {
    let block = Change {
        key: Key::BlockIpv6(101),
        before: None,
        after: Some(Value::BlockOutboundIpv6),
    };
    let address = Change {
        key: Key::Address(101, [192, 0, 2, 13].into()),
        before: None,
        after: Some(Value::Prefix(24)),
    };
    for change in [&block, &address] {
        let mut network = Network::new(Simulated::new(&Snapshot::new()), ADAPTER);
        let intent = Entry {
            foreign: false,
            change: change.clone(),
            prior_owner: None,
            owner: 1,
            origin: network.origin(change.key).unwrap(),
        };
        let intents = std::slice::from_ref(&intent);
        // Someone else made the same, and this process remembers nothing.
        network.os.adapter_disappears(101);
        network
            .os
            .user_adds(change.key, change.after.clone().unwrap());
        assert_eq!(
            network.owner(change.key, intents),
            Err(Failure::RecoveryRequired)
        );
        network.write(&change.undo(), None).unwrap_err();
        network.os.state.clear();
        network.write(change, Some(1)).unwrap_err();
        assert_eq!(network.os.actions, 0);

        // The adapter is here again, and this process made it.
        network.os.gone.clear();
        network.write(change, Some(1)).unwrap();
        network.os.gone.insert(101);
        let ours = matches!(change.key, Key::BlockIpv6(_));
        let owner = network.owner(change.key, intents);
        assert_eq!(owner == Ok(Some(1)), ours);
        // Not even our own filters can be added again.
        let actions = network.os.actions;
        network.write(change, Some(1)).unwrap_err();
        assert_eq!(network.os.actions, actions);
        // Without the intent it is not ours in any case.
        assert_eq!(network.owner(change.key, &[]), Ok(None));
        assert_eq!(network.write(&change.undo(), None).is_ok(), ours);
        assert_eq!(network.os.state.is_empty(), ours);
    }
}

/// These have no age, so only the memory of this process can tell.
#[test]
fn the_memory_of_this_process_ends_with_the_intent() {
    let address = Key::Address(101, [192, 0, 2, 13].into());
    memory_ends_with_the_intent(address, Value::Prefix(24));
    memory_ends_with_the_intent(Key::BlockIpv6(101), Value::BlockOutboundIpv6);
}

fn memory_ends_with_the_intent(key: Key, value: Value) {
    let add = Change {
        key,
        before: None,
        after: Some(value.clone()),
    };
    let remove = Change {
        key,
        before: add.after.clone(),
        after: None,
    };
    let mut network = Network::new(Simulated::new(&Snapshot::new()), ADAPTER);
    let intent = |network: &Network<Simulated>, change: &Change, owner| Entry {
        foreign: false,
        change: change.clone(),
        prior_owner: None,
        owner,
        origin: network.origin(change.key).unwrap(),
    };
    let added = intent(&network, &add, 1);
    network.write(&add, Some(1)).unwrap();
    assert_eq!(network.owner(key, &[added]), Ok(Some(1)));
    // The intent is gone.
    assert_eq!(network.owner(key, &[]), Ok(None));

    // We undid it, the user made the same, and the number is used again.
    network.write(&remove, None).unwrap();
    network.os.user_adds(key, value.clone());
    let other = Change {
        key: Key::Mtu(101),
        before: None,
        after: Some(Value::Mtu(1400)),
    };
    let other = intent(&network, &other, 1);
    assert_eq!(network.owner(key, &[other]), Ok(None));

    // We removed it, and the user made it again at once.
    let removed = intent(&network, &remove, 2);
    network.write(&remove, Some(2)).unwrap();
    assert_eq!(
        network.owner(key, std::slice::from_ref(&removed)),
        Ok(Some(2))
    );
    network.os.user_adds(key, value.clone());
    assert_eq!(network.owner(key, &[removed]), Ok(None));
}

/// Windows can forget an adapter that is gone, or know it and refuse routes.
#[test]
fn an_old_server_route_is_not_restored_on_a_missing_adapter() {
    let initial = fixture().0;
    for remembers in [false, true] {
        for gone in [&[20][..], &[40], &[20, 40]] {
            let dir = Temp::new();
            let (mut s, _) = changed_server(&dir, None, false);
            let system = os_mut(&mut s);
            system.remembers_gone = remembers;
            for adapter in gone {
                system.adapter_disappears(*adapter);
            }
            assert_eq!(s.cleanup(), Ok(()), "{gone:?} {remembers}");
            assert_eq!(os(&s).values(), initial);
            assert_eq!(s.pending(), 0);
            // The numbers of these intents are used again.
            assert!(s.system.written.is_empty());

            // The phone is back, and nothing stops the next connection.
            os_mut(&mut s).gone.clear();
            s.apply(&fixture().1).unwrap();
            s.cleanup().unwrap();
            assert_eq!(os(&s).values(), initial);
            let after = os(&s).clone();
            drop(s);
            assert_eq!(open(after, &dir).unwrap().pending(), 0);
        }
    }
}

#[test]
fn an_unclear_adapter_keeps_the_intent() {
    for remembers in [false, true] {
        // Also if the phone is there all the time.
        for (unplugged, phone_returns) in [(true, false), (true, true), (false, false)] {
            let dir = Temp::new();
            let (mut s, _) = changed_server(&dir, None, false);
            let system = os_mut(&mut s);
            system.remembers_gone = remembers;
            system.unclear = true;
            if unplugged {
                system.adapter_disappears(20);
                system.adapter_disappears(40);
            }
            for _ in 0..2 {
                assert_eq!(s.cleanup(), Err(Failure::Rollback));
                // Both intents of each old route.
                assert_eq!(s.pending(), 4);
            }
            let system = os_mut(&mut s);
            system.unclear = false;
            if phone_returns {
                system.gone.clear();
            }
            assert_eq!(s.cleanup(), Ok(()));
            assert_eq!(os(&s).values(), fixture().0);
            assert_eq!(s.pending(), 0);
        }
    }
}

#[test]
fn nothing_but_an_old_server_route_is_skipped_on_a_missing_adapter() {
    let (initial, plan) = fixture();
    // Something else that was removed, on our own adapter.
    for index in [0, plan.steps().len() - 1] {
        let dir = Temp::new();
        let mut s = open(Simulated::new(&initial), &dir).unwrap();
        s.apply(&plan).unwrap();
        s.apply_step(0, &plan.steps()[index].undo()).unwrap();
        let system = os_mut(&mut s);
        system.remembers_gone = true;
        system.adapter_disappears(101);
        assert_eq!(s.cleanup(), Err(Failure::Rollback), "{index}");
        assert!(s.pending() > 0);
    }

    // A route that Windows still lists must be removed, not forgotten.
    let dir = Temp::new();
    let mut s = open(Simulated::new(&initial), &dir).unwrap();
    s.apply(&plan).unwrap();
    let system = os_mut(&mut s);
    system.remembers_gone = true;
    system.gone.insert(20);
    assert_eq!(s.cleanup(), Err(Failure::Rollback));
    assert_eq!(s.pending(), 1);
    os_mut(&mut s).gone.clear();
    s.cleanup().unwrap();
    assert_eq!(os(&s).values(), initial);
}

#[test]
fn any_failure_on_an_adapter_that_is_there_keeps_the_intent() {
    let dir = Temp::new();
    let (mut s, _) = changed_server(&dir, None, false);
    let before = os(&s).actions;
    s.cleanup().unwrap();
    for step in 1..=os(&s).actions - before {
        for without_effect in [false, true] {
            let dir = Temp::new();
            let (mut s, _) = changed_server(&dir, None, false);
            let system = os_mut(&mut s);
            system.fails_at = Some(system.actions + step);
            system.without_effect = without_effect;
            assert_eq!(s.cleanup(), Err(Failure::Rollback), "action {step}");
            assert!(s.pending() > 0);
            assert_eq!(s.cleanup(), Ok(()), "action {step}");
            assert_eq!(os(&s).values(), fixture().0);
        }
    }
}

/// The phone is unplugged before or during the change and comes back later.
#[test]
fn a_server_change_can_fail_while_a_phone_is_missing() {
    let (initial, plan) = fixture();
    let old = plan.steps()[2].key;
    assert_eq!(old.interface(), 20);
    for remembers in [false, true] {
        // Unplugged before this action, and the step that fails then.
        for (unplugged, failed) in [(0, 0), (1, 0), (2, 2), (3, 2), (4, 3)] {
            let dir = Temp::new();
            let mut s = open(Simulated::new(&initial), &dir).unwrap();
            s.apply(&plan).unwrap();
            let intents = s.pending();
            let mut expected = os(&s).values();
            let route = expected[&old].clone();
            let delta = other_server(&expected, &plan);
            expected.retain(|key, _| key.interface() != 20);

            let system = os_mut(&mut s);
            system.uptime += 3600;
            system.remembers_gone = remembers;
            match unplugged {
                0 => system.adapter_disappears(20),
                n => system.disappears_at = Some((20, system.actions + n)),
            }
            // Nothing else fails if the old route was removed in time.
            system.fails_at = (unplugged == 4).then_some(system.actions + 4);
            system.without_effect = true;
            assert_eq!(s.apply(&delta), Err(Failure::Apply(failed)), "{unplugged}");
            assert_eq!(os(&s).values(), expected);
            assert_eq!(s.pending(), intents);

            // The session goes on, and the phone returns with its own route.
            let smaller = Plan::change_mtu(101, &expected, 1200).unwrap();
            s.apply(&smaller).unwrap();
            let system = os_mut(&mut s);
            system.gone.clear();
            system.uptime += 3600;
            system.user_adds(old, route.clone());
            s.cleanup().unwrap();
            let mut left = initial.clone();
            left.insert(old, route);
            assert_eq!(os(&s).values(), left);
            assert_eq!(s.pending(), 0);
        }
    }
}

fn action(key: Key, before: Option<Value>, after: Option<Value>, on_adapter: bool) -> bool {
    Action::new(&Change { key, before, after }, on_adapter).is_ok()
}

#[test]
fn other_adapters_only_get_routes_to_one_address() {
    let ip = [203, 0, 113, 1].into();
    let any = Ipv4Addr::UNSPECIFIED;
    let gateway = [198, 51, 100, 1].into();
    let metric = Some(Value::Metric(1));
    let mtu = |n| Some(Value::Mtu(n));
    let servers = Some(Value::Servers(vec![ip]));
    for (key, before, after) in [
        (Key::Address(1, ip), None, Some(Value::Prefix(24))),
        (Key::Mtu(1), mtu(1500), mtu(1400)),
        (Key::Dns(1), Some(Value::Automatic), servers.clone()),
        (Key::BlockIpv6(1), None, Some(Value::BlockOutboundIpv6)),
        (Key::Route(1, any, 1, any), None, metric.clone()),
        (
            Key::Route(1, [128, 0, 0, 0].into(), 1, any),
            None,
            metric.clone(),
        ),
    ] {
        assert!(action(key, before.clone(), after.clone(), true), "{key:?}");
        assert!(!action(key, before, after, false), "{key:?}");
    }
    let host = Key::Route(1, ip, 32, gateway);
    assert!(action(host, None, metric.clone(), false));
    assert!(action(host, metric.clone(), None, false));
    assert!(!action(host, None, metric.clone(), true));
    // Ours have no gateway.
    let capture = Key::Route(1, any, 1, gateway);
    assert!(!action(capture, None, metric.clone(), true));
    // The default route and networks of the user are never touched.
    for (dst, prefix) in [(any, 0), (ip, 24), (any, 1), (any, 32)] {
        for change in [(None, metric.clone()), (metric.clone(), None)] {
            let key = Key::Route(1, dst, prefix, gateway);
            assert!(!action(key, change.0, change.1, false), "{key:?}");
        }
    }
}

#[test]
fn values_of_the_wrong_kind_and_partial_changes_are_refused() {
    let ip = [203, 0, 113, 1].into();
    for (key, before, after) in [
        (Key::Mtu(1), Some(Value::Mtu(1500)), None),
        (Key::Mtu(1), None, Some(Value::Metric(1))),
        (Key::Mtu(1), None, Some(Value::Mtu(575))),
        (Key::Dns(1), Some(Value::Automatic), None),
        (
            Key::Dns(1),
            Some(Value::Automatic),
            Some(Value::Servers(vec![])),
        ),
        (Key::Address(1, ip), None, Some(Value::Prefix(33))),
        (Key::Address(1, ip), None, Some(Value::Prefix(0))),
        (
            Key::Address(1, ip),
            Some(Value::Prefix(24)),
            Some(Value::Prefix(16)),
        ),
        (Key::Address(1, ip), None, None),
        (
            Key::BlockIpv6(1),
            Some(Value::BlockOutboundIpv6),
            Some(Value::BlockOutboundIpv6AndDns),
        ),
    ] {
        assert!(!action(key, before, after, true), "{key:?}");
    }
    // Changing a route in place would hide that it was replaced.
    let route = Key::Route(1, ip, 32, ip);
    let metric = |n| Some(Value::Metric(n));
    assert!(!action(route, metric(5), metric(1), false));
}
