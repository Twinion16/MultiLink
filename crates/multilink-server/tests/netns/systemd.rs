//! The deployment files of `deploy/linux` under the real systemd.
//!
//! This installs a service on the computer, so it runs only if
//! `MULTILINK_TEST_SYSTEMD` is set. Only the GitHub workflow sets it, because
//! that machine is deleted afterwards. Both units are placed into the server
//! namespace, and the network of the runner stays as it is.

use std::fs;
use std::time::Duration;

use multilink_server::keys::encode_key;

use crate::client::Client;
use crate::lab::{Lab, SERVER_OUTER, run, succeeds};
use crate::{MEGABYTE, fast, shared};

const CONFIG: &str = "/etc/multilink/server.toml";
const INSTALL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../deploy/linux/install.sh");

/// Removes everything again, also after a failed check.
struct Installed;

impl Drop for Installed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for unit in ["multilink-network", "multilink-server"] {
                let log = format!("journalctl --no-pager -n 40 -u {unit} 2>&1 || true");
                eprintln!("{}", run(&log));
            }
        }
        succeeds(&format!("sh {INSTALL} uninstall --yes"));
        succeeds("rm -rf /etc/multilink /run/systemd/system/multilink-*.service.d");
        succeeds("userdel multilink");
        succeeds("systemctl daemon-reload");
    }
}

fn install(program: &str) -> String {
    run(&format!("sh {INSTALL} install {program} --yes"))
}

fn property(name: &str) -> String {
    run(&format!(
        "systemctl show --value -p {name} multilink-server"
    ))
}

fn process_status(name: &str) -> String {
    let status = fs::read_to_string(format!("/proc/{}/status", property("MainPID"))).unwrap();
    let line = status.lines().find(|line| line.starts_with(name)).unwrap();
    line[name.len()..].trim().to_owned()
}

fn wait_for_session(client: &Client, old: Option<u64>) {
    client.wait_for("a new session", Duration::from_secs(15), |view| {
        view.session.is_some_and(|new| Some(new) != old) && view.usable_paths == 2
    });
}

#[test]
#[ignore = "needs root and a GitHub runner"]
fn the_systemd_units_run_the_server_with_few_privileges() {
    if std::env::var_os("MULTILINK_TEST_SYSTEMD").is_none() {
        println!("skipped: this installs a service, so it runs only on GitHub");
        return;
    }
    let _turn = shared();
    let lab = Lab::new("systemd", fast());
    lab.network_script(&["remove", "--yes"]);
    let program = env!("CARGO_BIN_EXE_multilink-server");

    let _installed = Installed;
    let first = install(program);
    for unit in ["multilink-network", "multilink-server"] {
        let folder = format!("/run/systemd/system/{unit}.service.d");
        fs::create_dir_all(&folder).unwrap();
        let namespace = lab.space("server");
        let content = format!("[Service]\nNetworkNamespacePath=/run/netns/{namespace}\n");
        fs::write(format!("{folder}/test.conf"), content).unwrap();
    }
    run("systemctl daemon-reload");
    run("systemd-analyze verify multilink-network.service multilink-server.service");

    // Fresh key files, unreadable for others, and the public key is shown.
    let public_key = fs::read_to_string("/etc/multilink/server.pub").unwrap();
    assert!(first.contains(public_key.trim()), "{first}");
    for key in ["server.key", "psk.key"] {
        let owner = run(&format!("stat -c '%U %a' /etc/multilink/{key}"));
        assert_eq!(owner, "multilink 600");
        let secret = fs::read_to_string(format!("/etc/multilink/{key}")).unwrap();
        assert!(!first.contains(secret.trim()), "{key} was printed");
    }

    // Without the name of the internet interface nothing starts.
    assert!(!succeeds("systemctl start multilink-server"));
    assert_eq!(lab.nft_tables(), "");
    assert!(!lab.server_has_interface());

    let config = fs::read_to_string(CONFIG)
        .unwrap()
        .replace("0.0.0.0:51820", &format!("{SERVER_OUTER}:51820"))
        .replace(
            "REPLACE_WITH_CLIENT_PUBLIC_KEY",
            &encode_key(lab.client_key.public.as_bytes()),
        );
    fs::write(CONFIG, config).unwrap();
    // The test client knows the keys of the lab. Writing keeps the owner.
    for key in ["server.key", "psk.key"] {
        fs::write(
            format!("/etc/multilink/{key}"),
            fs::read(lab.file(key)).unwrap(),
        )
        .unwrap();
    }
    let network = fs::read_to_string("/etc/multilink/network.env").unwrap();
    assert!(network.contains("\nWAN=\n"), "{network}");
    fs::write(
        "/etc/multilink/network.env",
        network.replace("\nWAN=\n", "\nWAN=wan0\n"),
    )
    .unwrap();

    run("systemctl start multilink-server");
    assert_eq!(lab.nft_tables(), "table inet multilink");
    assert_eq!(lab.forwarding(), "1");
    let client = Client::connect(&lab);
    lab.transfer_down(3 * MEGABYTE, Duration::from_secs(20));
    lab.transfer_up(3 * MEGABYTE, Duration::from_secs(20));

    // Not root, and CAP_NET_ADMIN (bit 12) is the only capability.
    let user = run("id -u multilink");
    assert!(
        process_status("Uid:")
            .split_whitespace()
            .all(|id| id == user)
    );
    for set in ["CapEff:", "CapBnd:", "CapPrm:"] {
        assert_eq!(process_status(set), "0000000000001000", "{set}");
    }
    assert_eq!(process_status("NoNewPrivs:"), "1");
    println!(
        "{}",
        run("systemd-analyze security --no-pager multilink-server | tail -1")
    );

    // The file is rewritten every second.
    std::thread::sleep(Duration::from_millis(1_100));
    let status: serde_json::Value =
        serde_json::from_slice(&fs::read("/run/multilink/status.json").unwrap()).unwrap();
    assert_eq!(status["sessions"][0]["client"], "laptop");
    let journal = run("journalctl --no-pager -o cat -u multilink-server");
    assert!(journal.contains("\"server_started\""), "{journal}");

    // A crash.
    let session = client.session();
    run("systemctl kill -s KILL multilink-server");
    wait_for_session(&client, session);

    // An update, and the way back. Settings and keys stay.
    let before = fs::read_to_string(CONFIG).unwrap();
    let newer = lab.file("newer");
    run(&format!("cp {program} {0} && echo >> {0}", newer.display()));
    let session = client.session();
    install(newer.to_str().unwrap());
    let same = |path: &str| succeeds(&format!("cmp {path} /usr/local/bin/multilink-server"));
    assert!(same(newer.to_str().unwrap()));
    wait_for_session(&client, session);
    let session = client.session();
    run(&format!("sh {INSTALL} rollback --yes"));
    assert!(same(program));
    wait_for_session(&client, session);
    assert_eq!(fs::read_to_string(CONFIG).unwrap(), before);
    lab.transfer_down(MEGABYTE, Duration::from_secs(10));

    // A program that does not accept the settings never replaces the old one.
    assert!(!succeeds(&format!("sh {INSTALL} install /bin/false --yes")));
    assert!(same(program));
    assert_eq!(property("ActiveState"), "active");

    // The server never runs without the rules that protect it.
    run("systemctl stop multilink-network");
    assert_ne!(property("ActiveState"), "active");
    assert!(!lab.server_has_interface());
    assert_eq!(lab.nft_tables(), "");
    assert_eq!(lab.forwarding(), "0");

    // New keys after the old ones were lost or seen.
    run("cd /etc/multilink && rm server.key server.pub psk.key");
    install("/usr/local/bin/multilink-server");
    let new_key = fs::read_to_string("/etc/multilink/server.pub").unwrap();
    assert_ne!(new_key, public_key);
    run("systemctl start multilink-server");
    run("systemctl is-active multilink-network multilink-server");

    run(&format!("sh {INSTALL} uninstall --yes"));
    assert!(!succeeds("systemctl cat multilink-server"));
    assert!(!fs::exists("/usr/local/bin/multilink-server").unwrap());
    assert!(fs::exists(CONFIG).unwrap(), "settings and keys are kept");
}
