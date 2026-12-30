//! The steps of the test. The harness shows them, and the written plan
//! contains the same text. A test compares both.

use std::fmt::Write;

pub struct Step {
    pub name: &'static str,
    /// What it answers.
    pub question: &'static str,
    pub changes: &'static str,
    /// What the harness and the person do, in this order.
    pub actions: &'static [&'static str],
    pub expected: &'static [&'static str],
    pub undo: &'static str,
    pub stop: &'static str,
    /// The process ends on purpose. `recover` comes next.
    pub ends: bool,
}

const NO_REST: &str = "The harness undoes everything itself and compares all settings with the baseline. If that fails, go back to the checkpoint.";
const RECOVER: &str = "`recover` undoes everything and compares all settings with the baseline. If that fails, go back to the checkpoint.";
const STOP: &str = "The harness says FAILED, or a setting differs from the baseline.";

/// Used by several steps. The harness shows the same commands.
pub const REMOVE_OUR_ADAPTER: &str = r"& C:\G3\GuestNic.ps1 RemoveTunnel";
pub const REMOVE_LAB_B: &str = r"& C:\G3\GuestNic.ps1 UnplugB";
pub const RETURN_LAB_B: &str = r"& C:\G3\GuestNic.ps1 ReturnB";
pub const USER_ROUTE: &str = r"& C:\G3\GuestNic.ps1 ReplaceRoute";
pub const REMOVE_USER_ROUTE: &str = r"& C:\G3\GuestNic.ps1 RemoveRoute";

pub const STEPS: &[Step] = &[
    Step {
        name: "baseline",
        question: "What are the clean network settings?",
        changes: "Nothing in the network. Creates the folder `%ProgramData%\\MultiLink-G3`, which only SYSTEM and administrators can open.",
        actions: &[
            "The harness reads all addresses, routes, packet sizes and DNS servers, and stores them.",
        ],
        expected: &["PASSED. All later steps are compared with this."],
        undo: "Not needed.",
        stop: "The harness cannot read the settings, or refuses the folder.",
        ends: false,
    },
    Step {
        name: "adapter",
        question: "Can Wintun be loaded, and does its adapter disappear again?",
        changes: "Installs the Wintun driver. Adds the network adapter MultiLink twice, one after the other. Changes no other setting.",
        actions: &[
            "Create the adapter, and try to start it with a wrong packet size.",
            "Start it with the right one, stop it from another thread, and shut it down twice.",
            "Wait 30 seconds, because Wintun still works in the background after closing.",
            "Do the same again with the same record.",
        ],
        expected: &[
            "The wrong packet size is refused, and the adapter stays usable.",
            "Both adapters are gone afterwards, and the program does not crash.",
            "In an isolated machine, exactly one warning about missing revocation data for each adapter (ADR-0002).",
        ],
        undo: "The harness closes the adapter. The driver stays installed, as planned (ADR-0053). Only the checkpoint removes it.",
        stop: "The adapter is still there, the program or Windows crashes, or the harness says FAILED.",
        ends: false,
    },
    Step {
        name: "refuse-unknown-driver",
        question: "W1: is a driver without our record refused?",
        changes: "Installs the Wintun driver and adds the adapter MultiLink once.",
        actions: &[
            "Create and close the adapter, so that a Wintun driver is installed.",
            "Try again with a second journal that has no record of it.",
        ],
        expected: &["The second try is refused. It adds no adapter."],
        undo: NO_REST,
        stop: "The second try succeeds: W1 is not fixed.",
        ends: false,
    },
    Step {
        name: "crash-creating",
        question: "W1: does the next start recognise our own adapter and driver after a crash?",
        changes: "Installs the Wintun driver, adds the adapter MultiLink and ends the program at once. `recover` adds and removes the adapter once more.",
        actions: &[
            "Create the adapter and end the program without any cleanup.",
            "Run `recover`.",
        ],
        expected: &["`recover` accepts the driver as ours, and the adapter is gone."],
        undo: RECOVER,
        stop: STOP,
        ends: true,
    },
    Step {
        name: "refuse-race",
        question: "W2: is the check repeated right before Wintun is loaded?",
        changes: "You rename the spare adapter Lab-C to MultiLink, and back. The harness must change nothing.",
        actions: &[
            "The harness makes its first check and stops at the warning about revocation data.",
            "You: & C:\\G3\\GuestNic.ps1 NameConflict. Then press Enter.",
            "The harness goes on and must notice it.",
            "You: & C:\\G3\\GuestNic.ps1 RestoreName. Then press Enter.",
        ],
        expected: &[
            "Refused, because another network interface has the name MultiLink. No driver is installed.",
        ],
        undo: "Rename the adapter back.",
        stop: "An adapter is created: W2 is not fixed. Without the warning the step says FAILED, because nothing was tested. Then go back to a checkpoint without cached certificates.",
        ends: false,
    },
    Step {
        name: "connect",
        question: "Do packets go through the tunnel, and does nothing leave beside it?",
        changes: "Adds the adapter MultiLink with the address 192.0.2.13/24, packet size 1400 and DNS server 192.0.2.1. Adds a /32 route to 203.0.113.90 on Lab-A and Lab-B and two /1 routes on MultiLink. Blocks IPv6, and DNS outside of the tunnel, until the program ends.",
        actions: &[
            "The harness connects and answers pings to 192.0.2.1 itself.",
            "You: do the checks for a connected computer, see below.",
            "You: type yes if all of them were as expected. The harness disconnects.",
            "You: do the checks for a disconnected computer, see below.",
        ],
        expected: &[
            "All checks have their expected result, and the harness counted pings and DNS packets.",
        ],
        undo: "The harness disconnects, also if you type something else.",
        stop: "Any IPv6 or DNS packet leaves through Lab-A or Lab-B, a check fails, or the harness says FAILED.",
        ends: false,
    },
    Step {
        name: "fail-write",
        question: "Is everything undone if Windows refuses any single change?",
        changes: "The same as `connect`, again and again. Each time another change fails, also while disconnecting.",
        actions: &[
            "The harness connects until every change has failed once, and compares all settings each time.",
        ],
        expected: &["PASSED, with the number of changes that were tried."],
        undo: NO_REST,
        stop: STOP,
        ends: false,
    },
    Step {
        name: "kill",
        question: "Does the next start repair everything if the program ends at any moment?",
        changes: "The same as `connect`. The program ends at one change. Every run ends it one moment later, also while disconnecting.",
        actions: &[
            "The harness connects and ends itself before or after one change.",
            "Run `recover`, then `kill` again, until `kill` says PASSED. The loop below does this.",
        ],
        expected: &["Every `recover` finds the settings of the baseline afterwards."],
        undo: RECOVER,
        stop: STOP,
        ends: true,
    },
    Step {
        name: "keep-user-route",
        question: "After a crash, does a route of the user stay that looks like ours?",
        changes: "The same as `connect`, then the program ends. You replace one route by hand.",
        actions: &[
            "The harness connects and ends itself.",
            "You: & C:\\G3\\GuestNic.ps1 ReplaceRoute",
            "Run `recover`. It asks you to remove your route at the end.",
        ],
        expected: &["`recover` keeps your route and removes everything else."],
        undo: "You: & C:\\G3\\GuestNic.ps1 RemoveRoute",
        stop: "Your route is gone after `recover`, or the harness says FAILED.",
        ends: true,
    },
    Step {
        name: "remove-adapter",
        question: "W3: are the filters gone if our adapter disappears while connected?",
        changes: "The same as `connect`. You remove the adapter MultiLink.",
        actions: &[
            "The harness connects.",
            "You: & C:\\G3\\GuestNic.ps1 RemoveTunnel. Then press Enter.",
            "The harness disconnects.",
            "You: netsh wfp show filters file=C:\\G3\\filters.xml; Select-String MultiLink C:\\G3\\filters.xml",
        ],
        expected: &[
            "PASSED, and the journal is empty.",
            "The last command finds nothing, while the harness still runs. It waits for you.",
        ],
        undo: NO_REST,
        stop: "The filters are still there: W3 is not fixed. Closing the harness removes them in any case.",
        ends: false,
    },
    Step {
        name: "unplug-network",
        question: "W4: can we disconnect if a network was unplugged after a server change?",
        changes: "The same as `connect`, then the /32 routes change to 203.0.113.91. You remove Lab-B.",
        actions: &[
            "The harness connects and changes the server.",
            "You: & C:\\G3\\GuestNic.ps1 UnplugB. Then press Enter.",
            "The harness disconnects.",
        ],
        expected: &[
            "PASSED. Everything is as before, except that Lab-B is missing, and the journal is empty.",
        ],
        undo: "Go back to the checkpoint, which brings Lab-B back.",
        stop: "Disconnecting fails: W4 is not fixed.",
        ends: false,
    },
    Step {
        name: "disable-network",
        question: "W4: what happens if the network is switched off, but not unplugged?",
        changes: "The same as `unplug-network`, but you switch Lab-B off and on again.",
        actions: &[
            "The harness connects and changes the server.",
            "You: & C:\\G3\\GuestNic.ps1 DisableB. Then press Enter.",
            "The harness writes down whether Windows calls the adapter missing, and disconnects.",
            "You: & C:\\G3\\GuestNic.ps1 EnableB. Wait for its address, then press Enter.",
            "If disconnecting did not work before, the harness tries it again.",
        ],
        expected: &[
            "Either result while it is switched off is allowed. Write it down: it decides whether the known limit of ADR-0054 is real.",
            "The filters are gone in both cases, so normal connections work.",
            "After switching it on, everything is as in the baseline and the journal is empty.",
        ],
        undo: "You: & C:\\G3\\GuestNic.ps1 EnableB. The harness does the rest.",
        stop: "Something of ours is left after Lab-B is back.",
        ends: false,
    },
    Step {
        name: "replug-network",
        question: "Does a network that comes back get its route to the server again?",
        changes: "The same as `unplug-network`. You add Lab-B again. The harness then adds one /32 route on it.",
        actions: &[
            "The harness connects and changes the server.",
            "You: & C:\\G3\\GuestNic.ps1 UnplugB",
            "You: & C:\\G3\\GuestNic.ps1 ReturnB. Then press Enter.",
            "The harness adds the route, checks it and disconnects.",
        ],
        expected: &[
            "The route to 203.0.113.91 is back on Lab-B. After disconnecting, no route of ours is left.",
        ],
        undo: "Go back to the checkpoint.",
        stop: STOP,
        ends: false,
    },
    Step {
        name: "reboot",
        question: "Is everything clean after restarting Windows while connected?",
        changes: "The same as `connect`, then you restart Windows.",
        actions: &[
            "The harness connects and waits.",
            "You: Restart-Computer -Force, in a second window.",
            "After the restart, first do the checks for a disconnected computer, see below. Then run `recover`.",
        ],
        expected: &[
            "Already before `recover`: no address, route, filter or adapter of ours.",
            "`recover` says PASSED.",
        ],
        undo: RECOVER,
        stop: "Something of ours is active after the restart, or `recover` says FAILED.",
        ends: true,
    },
    Step {
        name: "power-off",
        question: "The same after a loss of power?",
        changes: "The same as `connect`, then you turn the virtual machine off.",
        actions: &[
            "The harness connects and waits.",
            "You, on the host: & D:\\G3\\HostLab.ps1 PowerCut.",
            "First do the checks for a disconnected computer, see below. Then run `recover`.",
        ],
        expected: &["The same as for `reboot`."],
        undo: RECOVER,
        stop: "The same as for `reboot`. A damaged journal is refused and not repaired: then go back to the checkpoint and report it.",
        ends: true,
    },
];

pub fn find(name: &str) -> Option<&'static Step> {
    STEPS.iter().find(|step| step.name == name)
}

/// The text for one step, as in the written plan.
pub fn describe(number: usize, step: &Step) -> String {
    let mut text = format!("#### {number}. `{}`\n\n{}\n\n", step.name, step.question);
    let mut line = |title: &str, content: &str| {
        let space = if content.starts_with('\n') { "" } else { " " };
        let _ = writeln!(text, "- **{title}:**{space}{content}");
    };
    line("Changes", step.changes);
    line("Steps", &numbered(step.actions));
    line("Expected", &numbered(step.expected));
    line("Undo", step.undo);
    line("Stop if", step.stop);
    text
}

fn numbered(items: &[&str]) -> String {
    match items {
        [one] => (*one).to_owned(),
        _ => items
            .iter()
            .enumerate()
            .map(|(index, item)| format!("\n  {}. {item}", index + 1))
            .collect(),
    }
}

pub fn describe_all() -> String {
    let steps: Vec<String> = STEPS
        .iter()
        .enumerate()
        .map(|(index, step)| describe(index + 1, step))
        .collect();
    steps.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_written_plan_has_exactly_these_steps() {
        let plan = include_str!("../../../docs/G3_TEST_PLAN.md").replace("\r\n", "\n");
        let (_, rest) = plan.split_once("<!-- steps begin -->\n").unwrap();
        let (written, _) = rest.split_once("<!-- steps end -->").unwrap();
        assert_eq!(
            written.trim(),
            describe_all().trim(),
            "copy the output of `cargo run -p multilink-g3 -- plan` into the plan"
        );
        assert!(plan.contains(crate::gate::STATEMENT));
    }

    /// The commands in the plan and the ones that the harness shows.
    #[test]
    fn every_command_for_the_person_is_in_the_plan() {
        let text = describe_all();
        for command in [
            REMOVE_OUR_ADAPTER,
            REMOVE_LAB_B,
            RETURN_LAB_B,
            USER_ROUTE,
            REMOVE_USER_ROUTE,
        ] {
            assert!(text.contains(command), "{command}");
        }
    }

    #[test]
    fn names_are_unique() {
        for (index, step) in STEPS.iter().enumerate() {
            assert!(STEPS[..index].iter().all(|other| other.name != step.name));
        }
    }
}

#[test]
fn only_guarded_nic_commands_appear_in_guest_instructions() {
    let script = include_str!("../GuestNic.ps1");
    for guard in [
        "Check-Guest",
        "Win32_ComputerSystemProduct",
        "[guid]$lab.UUID",
        "Count -ne 1",
        "Single @($all",
        "PnPDeviceID -eq $id",
        "Mac $_.MacAddress",
        "Remove-Checked (Find-Nic Tunnel)",
        "Remove-Checked $b",
    ] {
        assert!(script.contains(guard), "{guard}");
    }
    let plan = include_str!("../../../docs/G3_TEST_PLAN.md");
    for src in [plan, &describe_all(), include_str!("harness.rs")] {
        for command in [
            "Rename-NetAdapter",
            "Disable-NetAdapter",
            "Enable-NetAdapter",
            "pnputil /remove-device",
            "Remove-NetRoute",
            "New-NetRoute",
            "New-NetIPAddress",
            "New-NetNeighbor",
            "Set-NetIPInterface",
        ] {
            assert!(!src.contains(command), "unguarded {command}");
        }
    }
    for action in [
        "RemoveTunnel",
        "UnplugB",
        "ReturnB",
        "DisableB",
        "EnableB",
        "NameConflict",
        "RestoreName",
        "ReplaceRoute",
        "RemoveRoute",
    ] {
        assert!(
            describe_all().contains(&format!(r"& C:\G3\GuestNic.ps1 {action}")),
            "{action}"
        );
    }
    assert!(plan.contains(r"& C:\G3\GuestNic.ps1 Setup"));
}

#[test]
fn returning_lab_b_requires_a_scoped_scan_and_bounded_rediscovery() {
    let script = include_str!("../GuestNic.ps1");
    let unplug = script.split_once("    'UnplugB' {").unwrap().1;
    let (save, restore) = unplug.split_once("    'ReturnB' {").unwrap();
    assert!(script.contains("DEVPKEY_Device_Parent"));
    assert!(save.contains("Parent-Id $b"));
    assert!(restore.contains("Parent-Id $b"));
    assert!(restore.contains("Find-Nic B -WaitForB"));
    assert!(restore.contains("Elapsed.TotalSeconds -lt 30"));
    assert!(save.find("Set-Content").unwrap() < save.find("Remove-Checked").unwrap());
    for guard in [
        "Get-Content",
        "/scan-devices /instanceid",
        "$LASTEXITCODE",
        "Stopwatch",
        "restore the checkpoint",
    ] {
        assert!(restore.contains(guard), "{guard}");
    }
    assert_eq!(script.matches("/scan-devices").count(), 1);
}

#[test]
fn host_setup_and_teardown_are_bound_to_the_lab_inventory() {
    let plan = include_str!("../../../docs/G3_TEST_PLAN.md");
    for raw in [
        "Remove-VM -Name",
        "Stop-VM -Name",
        "Start-VM -Name",
        "-VMName MultiLink-G3",
        "New-VMSwitch -Name",
    ] {
        assert!(!plan.contains(raw), "{raw}");
        assert!(!describe_all().contains(raw));
    }
    for action in ["Create", "PowerCut", "Remove"] {
        assert!(plan.contains(&format!(r"& D:\G3\HostLab.ps1 {action}")));
    }
    assert!(plan.contains("Remove-VM leaves the disk"));
    let script = include_str!("../HostLab.ps1");
    assert!(!script.contains("Remove-Item"));
    let attach = script.find("Connect-VMNetworkAdapter").unwrap();
    assert!(script[..attach].contains("Check-Switch"));
    assert!(script[attach..].contains("Check-Adapter $i"));
    assert!(script.contains("$adapter.SwitchId -ne [guid]$lab.SwitchIds[$i]"));
    assert!(script.contains("$adapter.MacAddress -ne $lab.Macs[$i]"));
    let first = script.find("New-VMSwitch").unwrap();
    for preflight in [
        "Get-VM ",
        "Get-VMSwitch ",
        "Test-Path -LiteralPath $disk",
        "CreateNew",
    ] {
        assert!(script[..first].contains(preflight), "{preflight}");
    }
    for guard in [
        "DiskIdentifier",
        "Get-VM -Id",
        "Remove-VM -VM $vm",
        "Remove-VMSwitch -VMSwitch",
        "Set-VMNetworkAdapter",
        "-StaticMacAddress",
        "DynamicMacAddressEnabled",
        ".SwitchId",
        "Write-Output $disk",
    ] {
        assert!(script.contains(guard), "{guard}");
    }
}
