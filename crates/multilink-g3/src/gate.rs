//! Decides whether the harness may change anything. The answer is no unless
//! every single point is right.

use serde::Deserialize;
use std::net::Ipv6Addr;

const LAB_ADDRESS: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0xa, 0, 0, 0, 0, 0x10);
const LAB_GATEWAY: Ipv6Addr = Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1);

#[derive(Clone, Debug)]
pub struct Ipv6Route {
    pub destination: Ipv6Addr,
    pub length: u8,
    pub next_hop: Ipv6Addr,
}

impl Ipv6Route {
    fn lab_default(&self) -> bool {
        self.destination.is_unspecified() && self.length == 0 && self.next_hop == LAB_GATEWAY
    }
}

#[derive(Clone, Debug, Default)]
pub struct Ipv6Interface {
    pub lab_a: bool,
    pub addresses: Vec<Ipv6Addr>,
    pub routes: Vec<Ipv6Route>,
}

impl Ipv6Interface {
    fn isolated(&self) -> bool {
        self.addresses.iter().all(|ip| {
            ip.is_loopback() || ip.is_unicast_link_local() || (self.lab_a && *ip == LAB_ADDRESS)
        }) && self
            .routes
            .iter()
            .all(|route| route.next_hop.is_unspecified() || (self.lab_a && route.lab_default()))
    }

    fn ready(&self) -> bool {
        self.lab_a
            && self.addresses.contains(&LAB_ADDRESS)
            && self.routes.iter().any(Ipv6Route::lab_default)
    }
}

use crate::smbios::Machine;
use crate::steps::STEPS;

/// The owners write this sentence themselves. The harness never does.
pub const STATEMENT: &str = "We approve this G3 run in the disposable virtual machine named here.";
/// Both owners have to agree.
pub const OWNERS: usize = 2;
pub const MAX_APPROVAL_SECONDS: u64 = 24 * 60 * 60;
/// The network adapters of the virtual machine. The last one is a spare.
pub const LAB: [&str; 3] = ["Lab-A", "Lab-B", "Lab-C"];
/// Windows 11.
const MIN_BUILD: u32 = 22_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    version: u32,
    statement: String,
    approved_by: Vec<String>,
    machine: String,
    harness: String,
    approved_unix: u64,
    steps: Vec<String>,
}

impl Approval {
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|error| format!("the approval is not valid: {error}"))
    }
}

/// What was found on this computer. A missing answer counts against the run.
#[derive(Clone, Debug)]
pub struct Facts {
    /// This build contains the code that changes Windows.
    pub can_change: bool,
    pub machine: Option<Machine>,
    /// The processor says that it is virtual.
    pub hypervisor: bool,
    pub build: Option<u32>,
    pub administrator: bool,
    /// Somebody works over the network, and would be cut off.
    pub remote: bool,
    /// Names and IPv4 addresses of all connected adapters, except loopback.
    pub adapters: Option<Vec<(String, Vec<[u8; 4]>)>>,
    /// All IPv6 unicast addresses and route next hops, including IPv6-only adapters.
    pub ipv6: Option<Vec<Ipv6Interface>>,
    /// SHA-256 of this program.
    pub harness: Option<String>,
    pub now_unix: u64,
}

/// Proof that the gate was passed. Only `check` can make one.
#[derive(Clone, Debug)]
pub struct Permit {
    harness: String,
    steps: Vec<String>,
}

impl Permit {
    pub(crate) fn harness(&self) -> &str {
        &self.harness
    }

    pub(crate) fn allows(&self, step: &str) -> bool {
        self.steps.iter().any(|name| name == step)
    }
}

/// Networks for documentation. No real network uses them.
fn is_lab_address(address: &[u8; 4]) -> bool {
    matches!(
        address,
        [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] | [169, 254, _, _]
    )
}

/// All reasons against this run, so that nobody has to try again and again.
/// `step` is `None` for cleaning up after an interrupted step.
pub fn check(
    approval: Option<&Approval>,
    facts: &Facts,
    step: Option<&str>,
) -> Result<Permit, Vec<String>> {
    let mut against: Vec<String> = Vec::new();
    let mut need = |ok: bool, why: &str| {
        if !ok {
            against.push(why.to_owned());
        }
    };
    need(
        facts.can_change,
        "this build cannot change Windows (feature network-writer is off)",
    );
    let is_virtual = facts.machine.as_ref().is_some_and(Machine::is_virtual);
    need(
        is_virtual && facts.hypervisor,
        "this is not a known kind of virtual machine",
    );
    need(
        facts.build.is_some_and(|build| build >= MIN_BUILD),
        "this is not Windows 11",
    );
    need(
        facts.administrator,
        "the program needs administrator rights",
    );
    need(
        !facts.remote,
        "this is a remote session. Use the console of the virtual machine",
    );
    let names = |adapters: &Vec<(String, Vec<[u8; 4]>)>| {
        adapters
            .iter()
            .all(|(name, _)| LAB.contains(&name.as_str()))
            && LAB[..2]
                .iter()
                .all(|lab| adapters.iter().any(|(name, _)| name == lab))
    };
    need(
        facts.adapters.as_ref().is_some_and(names),
        "the connected adapters must be Lab-A and Lab-B, and nothing except Lab-C besides them",
    );
    let isolated = |adapters: &Vec<(String, Vec<[u8; 4]>)>| {
        adapters
            .iter()
            .all(|(_, addresses)| addresses.iter().all(is_lab_address))
    };
    need(
        facts.adapters.as_ref().is_some_and(isolated),
        "an adapter has an address of a real network",
    );
    need(
        facts.ipv6.as_ref().is_some_and(|all| {
            // Recovery must reach cleanup if a lab setting disappeared.
            all.iter().all(Ipv6Interface::isolated)
                && (step.is_none() || all.iter().any(Ipv6Interface::ready))
        }),
        "check Lab-A IPv6 addresses and routes. New runs require 2001:db8:a::10 and ::/0 via fe80::1",
    );
    match approval {
        None => need(false, "there is no approval of the owners"),
        Some(approval) => check_approval(approval, facts, step, &mut need),
    }
    match against.is_empty() {
        true => {
            let approved = approval.expect("missing approval was refused");
            Ok(Permit {
                harness: approved.harness.clone(),
                steps: approved.steps.clone(),
            })
        }
        false => Err(against),
    }
}

fn check_approval(
    approval: &Approval,
    facts: &Facts,
    step: Option<&str>,
    need: &mut impl FnMut(bool, &str),
) {
    need(approval.version == 1, "the approval has another version");
    need(
        approval.statement == STATEMENT,
        "the approval does not contain the agreed sentence",
    );
    let mut owners: Vec<String> = approval
        .approved_by
        .iter()
        .map(|owner| owner.trim().to_lowercase())
        .filter(|owner| !owner.is_empty())
        .collect();
    owners.sort();
    owners.dedup();
    need(
        owners.len() >= OWNERS,
        "the approval does not name both owners",
    );
    let machine = facts.machine.as_ref().map(|machine| machine.id.as_str());
    need(
        machine == Some(approval.machine.as_str()),
        "the approval is for another virtual machine",
    );
    need(
        facts.harness.as_ref() == Some(&approval.harness),
        "the approval is for another build of this program",
    );
    let age = facts.now_unix.checked_sub(approval.approved_unix);
    need(
        age.is_some_and(|age| age <= MAX_APPROVAL_SECONDS),
        "the approval is older than 24 hours or from the future",
    );
    let known = |name: &String| STEPS.iter().any(|step| step.name == *name);
    need(
        approval.steps.iter().all(known),
        "the approval names an unknown step",
    );
    let is_listed = |step: &str| approval.steps.iter().any(|name| name == step);
    need(
        step.map_or(!approval.steps.is_empty(), is_listed),
        "the approval does not include this step",
    );
}

/// An approval that approves nothing yet. The owners fill in the rest.
pub fn template(facts: &Facts) -> String {
    let machine = facts.machine.as_ref().map(|machine| machine.id.as_str());
    let harness = facts.harness.as_deref();
    format!(
        "version = 1\n\
         # Write the sentence from the G3 plan here.\n\
         statement = \"\"\n\
         # Both owners.\n\
         approved_by = []\n\
         machine = \"{}\"\n\
         harness = \"{}\"\n\
         approved_unix = {}\n\
         # Only the steps for today.\n\
         steps = []\n",
        machine.unwrap_or_default(),
        harness.unwrap_or_default(),
        facts.now_unix,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    pub(crate) fn facts() -> Facts {
        Facts {
            can_change: true,
            machine: Some(Machine {
                manufacturer: "Microsoft Corporation".to_owned(),
                product: "Virtual Machine".to_owned(),
                id: "ab".repeat(16),
            }),
            hypervisor: true,
            build: Some(26_200),
            administrator: true,
            remote: false,
            adapters: Some(vec![
                ("Lab-A".to_owned(), vec![[198, 51, 100, 10]]),
                ("Lab-B".to_owned(), vec![[203, 0, 113, 10]]),
            ]),
            ipv6: Some(vec![Ipv6Interface {
                lab_a: true,
                addresses: vec![
                    "fe80::2".parse().unwrap(),
                    "2001:db8:a::10".parse().unwrap(),
                ],
                routes: vec![
                    Ipv6Route {
                        destination: "2001:db8:a::".parse().unwrap(),
                        length: 64,
                        next_hop: Ipv6Addr::UNSPECIFIED,
                    },
                    Ipv6Route {
                        destination: Ipv6Addr::UNSPECIFIED,
                        length: 0,
                        next_hop: LAB_GATEWAY,
                    },
                ],
            }]),
            harness: Some("cd".repeat(32)),
            now_unix: NOW,
        }
    }

    fn text() -> String {
        template(&facts())
            .replace("statement = \"\"", &format!("statement = \"{STATEMENT}\""))
            .replace("approved_by = []", "approved_by = [\"One\", \"Two\"]")
            .replace("steps = []", "steps = [\"adapter\"]")
    }

    fn refusals(text: &str, facts: &Facts, step: Option<&str>) -> Vec<String> {
        let approval = Approval::parse(text).unwrap();
        check(Some(&approval), facts, step).map_or_else(|against| against, |_| Vec::new())
    }

    #[test]
    fn a_complete_approval_in_the_right_machine_is_enough() {
        assert_eq!(refusals(&text(), &facts(), Some("adapter")), [""; 0]);
        // The harness checks the interrupted step after reading private state.
        assert_eq!(refusals(&text(), &facts(), None), [""; 0]);
    }

    #[test]
    fn only_a_new_run_requires_both_ipv6_settings() {
        let mut missing_address = facts();
        missing_address.ipv6.as_mut().unwrap()[0].addresses.clear();
        let mut missing_route = facts();
        missing_route.ipv6.as_mut().unwrap()[0]
            .routes
            .retain(|route| route.next_hop.is_unspecified());
        for lab in [missing_address, missing_route] {
            assert_eq!(refusals(&text(), &lab, Some("adapter")).len(), 1);
            assert!(refusals(&text(), &lab, None).is_empty());
        }
    }

    #[test]
    fn a_gateway_for_another_destination_is_not_the_lab_default() {
        for (prefix, length) in [("::", 1), ("2001:db8:a::", 64), ("2001:db8:a::", 0)] {
            let mut lab = facts();
            let route = &mut lab.ipv6.as_mut().unwrap()[0].routes[1];
            route.destination = prefix.parse().unwrap();
            route.length = length;
            assert_eq!(refusals(&text(), &lab, Some("adapter")).len(), 1);
            assert_eq!(refusals(&text(), &lab, None).len(), 1);
        }
    }

    #[test]
    fn ipv6_must_be_read_and_match_the_lab_even_without_ipv4() {
        let mut lab = facts();
        lab.adapters.as_mut().unwrap()[0].1.clear();
        assert!(refusals(&text(), &lab, Some("adapter")).is_empty());
        for (address, gateway, on_a) in [
            ("2001:db8:2::1", "fe80::1", true),
            ("fd00::10", "fe80::1", true),
            ("2001:db8:a::10", "fe80::2", true),
            ("fe80::2", "2001:db8::1", true),
            ("2001:db8:a::10", "::", false),
            ("fe80::2", "fe80::1", false),
        ] {
            lab.ipv6 = Some(vec![Ipv6Interface {
                lab_a: on_a,
                addresses: vec![address.parse().unwrap()],
                routes: vec![Ipv6Route {
                    destination: Ipv6Addr::UNSPECIFIED,
                    length: 0,
                    next_hop: gateway.parse().unwrap(),
                }],
            }]);
            assert_eq!(refusals(&text(), &lab, Some("adapter")).len(), 1);
            assert_eq!(refusals(&text(), &lab, None).len(), 1);
        }
        lab.ipv6 = None;
        assert_eq!(refusals(&text(), &lab, None).len(), 1);
    }

    #[test]
    fn without_an_approval_nothing_runs() {
        let against = check(None, &facts(), Some("adapter")).unwrap_err();
        assert_eq!(against, ["there is no approval of the owners"]);
        // The template alone approves nothing.
        let against = refusals(&template(&facts()), &facts(), Some("adapter"));
        assert_eq!(against.len(), 3, "{against:?}");
        assert!(!refusals(&template(&facts()), &facts(), None).is_empty());
    }

    #[test]
    fn every_mistake_in_the_approval_is_enough_to_refuse() {
        for (from, to) in [
            ("version = 1", "version = 2"),
            ("We approve", "we approve"),
            ("[\"One\", \"Two\"]", "[\"One\"]"),
            ("[\"One\", \"Two\"]", "[\"One\", \" one \"]"),
            ("[\"One\", \"Two\"]", "[\"One\", \"\"]"),
            ("abab", "abac"),
            ("cdcd", "cdce"),
            ("1800000000", "1800000001"),
            ("1800000000", "1799913599"),
            ("[\"adapter\"]", "[\"connect\"]"),
            ("[\"adapter\"]", "[\"adapter\", \"everything\"]"),
        ] {
            let changed = text().replacen(from, to, 1);
            assert_ne!(changed, text(), "{from}");
            let against = refusals(&changed, &facts(), Some("adapter"));
            assert_eq!(against.len(), 1, "{to}: {against:?}");
        }
        Approval::parse(&(text() + "force = true\n")).unwrap_err();
        Approval::parse("").unwrap_err();
    }

    #[test]
    fn every_wrong_or_missing_fact_is_enough_to_refuse() {
        let adapters = |list: &[(&str, [u8; 4])]| {
            let list = list
                .iter()
                .map(|(name, address)| ((*name).to_owned(), vec![*address]));
            Some(list.collect::<Vec<_>>())
        };
        let (a, b) = (("Lab-A", [198, 51, 100, 10]), ("Lab-B", [203, 0, 113, 10]));
        let laptop = Machine {
            product: "Laptop".to_owned(),
            ..facts().machine.unwrap()
        };
        type Edit = Box<dyn Fn(&mut Facts)>;
        let changes: Vec<Edit> = vec![
            Box::new(|facts| facts.can_change = false),
            Box::new(move |facts| facts.machine = Some(laptop.clone())),
            // Windows itself uses a hypervisor on normal computers.
            Box::new(|facts| facts.hypervisor = false),
            Box::new(|facts| facts.build = Some(19_045)),
            Box::new(|facts| facts.build = None),
            Box::new(|facts| facts.administrator = false),
            Box::new(|facts| facts.remote = true),
            Box::new(move |facts| facts.adapters = adapters(&[a])),
            Box::new(move |facts| {
                facts.adapters = adapters(&[a, b, ("Wi-Fi", [192, 0, 2, 7])]);
            }),
            Box::new(move |facts| facts.adapters = adapters(&[a, ("Lab-B", [192, 168, 1, 5])])),
            Box::new(|facts| facts.harness = None),
            Box::new(|facts| facts.now_unix += MAX_APPROVAL_SECONDS + 1),
        ];
        for (number, change) in changes.iter().enumerate() {
            let mut facts = facts();
            change(&mut facts);
            let against = refusals(&text(), &facts, Some("adapter"));
            assert_eq!(against.len(), 1, "{number}: {against:?}");
        }
        for change in [
            |facts: &mut Facts| facts.machine = None,
            |facts: &mut Facts| facts.adapters = None,
        ] {
            let mut facts = facts();
            change(&mut facts);
            assert!(!refusals(&text(), &facts, Some("adapter")).is_empty());
        }
    }
}
