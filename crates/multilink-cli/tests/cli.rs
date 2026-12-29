use serde_json::Value;
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempConfig(PathBuf);

impl TempConfig {
    fn new(contents: &str) -> Self {
        // Use Cargo's per-target scratch directory (under the git-ignored
        // `target/` tree) instead of the user's shared temp directory, so tests
        // stay isolated even in restricted local sandboxes.
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        fs::create_dir_all(&dir).expect("create target temp dir");
        let path = dir.join(format!(
            "multilink-cli-test-{}-{}.json",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, contents).expect("write temp config");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempConfig {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn multilink(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_multilink"))
        .args(args)
        .output()
        .expect("run multilink CLI")
}

fn json_stdout(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "stdout was not valid JSON: {error}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn discover_json_contract_contains_native_fields() {
    let output = multilink(&["discover", "--json"]);
    assert!(
        output.status.success(),
        "discover failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = json_stdout(&output);
    for key in [
        "timestamp_utc",
        "hostname",
        "os",
        "adapters",
        "routes",
        "default_routes",
        "warnings",
    ] {
        assert!(json.get(key).is_some(), "snapshot missing key {key}");
    }

    let adapters = json["adapters"].as_array().expect("adapters array");
    assert!(!adapters.is_empty());
    for adapter in adapters {
        for key in [
            "name",
            "description",
            "if_index",
            "ipv6_if_index",
            "luid",
            "mac",
            "status",
            "adapter_type",
            "classification",
            "ipv4_addresses",
            "ipv6_addresses",
            "gateways",
            "dns_servers",
            "ipv4_metric",
            "ipv6_metric",
            "mtu",
            "link_speed_bps",
            "receive_link_speed_bps",
            "transmit_link_speed_bps",
            "counters",
            "notes",
        ] {
            assert!(
                adapter.get(key).is_some(),
                "adapter missing field {key}: {adapter}"
            );
        }
        let luid = adapter["luid"].as_str().expect("luid string");
        assert!(luid.starts_with("0x"));
        assert_eq!(luid.len(), 18);
        assert_ne!(luid, "0x0000000000000000");
        let evidence = adapter["classification"]["evidence"]
            .as_array()
            .expect("classification evidence");
        assert!(!evidence.is_empty());
    }
    assert!(!json["routes"].as_array().unwrap().is_empty());
    assert!(!json["default_routes"].as_array().unwrap().is_empty());
}

#[test]
fn doctor_json_contract_contains_native_checks() {
    let output = multilink(&["doctor", "--json"]);
    assert!(
        matches!(output.status.code(), Some(0) | Some(2)),
        "unexpected doctor exit status: {:?}\nstderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    let json = json_stdout(&output);
    assert!(
        json["timestamp_utc"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z'))
    );
    assert!(json["ok"].is_boolean());
    let checks = json["checks"].as_array().expect("checks array");
    let ids: Vec<&str> = checks
        .iter()
        .filter_map(|check| check["id"].as_str())
        .collect();
    for expected in [
        "rustc",
        "cargo",
        "native_discovery",
        "probe_transport",
        "default_route_v4",
        "default_route_v6",
    ] {
        assert!(ids.contains(&expected), "doctor missing check {expected}");
    }
    for check in checks {
        assert!(check["id"].as_str().is_some());
        assert!(check["status"].as_str().is_some());
        assert!(check["summary"].as_str().is_some());
    }
}

#[test]
fn probe_help_documents_interface_and_target_options() {
    let output = multilink(&["probe", "--help"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for flag in [
        "--json",
        "--interface",
        "--timeout-ms",
        "--ipv4-target",
        "--ipv6-target",
        "--config",
        "--override",
    ] {
        assert!(stdout.contains(flag), "help missing {flag}: {stdout}");
    }
}

#[test]
fn probe_loopback_json_reports_both_families() {
    let discover_output = multilink(&["discover", "--json"]);
    assert!(discover_output.status.success());
    let discovery = json_stdout(&discover_output);
    let loopback = discovery["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|adapter| adapter["classification"]["class"] == "loopback")
        .expect("loopback adapter in discovery")
        .clone();
    let loopback_index = loopback["if_index"].as_u64().expect("loopback if_index");
    let loopback_index = loopback_index.to_string();

    let listener4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind IPv4 loopback");
    let listener6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("bind IPv6 loopback");
    let port4 = listener4.local_addr().unwrap().port();
    let port6 = listener6.local_addr().unwrap().port();
    let target4 = format!("127.0.0.1:{port4}");
    let target6 = format!("[::1]:{port6}");

    let output = multilink(&[
        "probe",
        "--interface",
        &loopback_index,
        "--ipv4-target",
        &target4,
        "--ipv6-target",
        &target6,
        "--timeout-ms",
        "2000",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "loopback probe failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let report = json_stdout(&output);
    assert_eq!(report["timeout_ms"], 2000);
    assert_eq!(report["targets"].as_array().unwrap().len(), 2);
    assert_eq!(report["summary"]["total"], 2);
    assert_eq!(report["summary"]["succeeded"], 2);
    assert_eq!(report["summary"]["failed"], 0);

    let results = report["results"].as_array().expect("results array");
    assert_eq!(results.len(), 2);
    for result in results {
        assert_eq!(result["success"], true);
        assert!(result["latency_us"].as_u64().is_some());
        assert!(result["error"].is_null());
        assert_eq!(result["interface_alias"], "Loopback Pseudo-Interface 1");
        assert_eq!(
            result["interface_index"],
            loopback_index.parse::<u64>().unwrap()
        );
    }
    let ipv4 = results
        .iter()
        .find(|result| result["family"] == "ipv4")
        .expect("IPv4 result");
    let ipv6 = results
        .iter()
        .find(|result| result["family"] == "ipv6")
        .expect("IPv6 result");
    assert_eq!(
        ipv4["socket_option"],
        format!("IP_UNICAST_IF={loopback_index}")
    );
    assert_eq!(
        ipv6["socket_option"],
        format!("IPV6_UNICAST_IF={loopback_index}")
    );
    assert_eq!(ipv4["target"], target4);
    assert_eq!(ipv6["target"], target6);

    drop(listener4);
    drop(listener6);
}

#[test]
fn probe_rejects_unknown_interface_and_bad_target() {
    let unknown = multilink(&[
        "probe",
        "--interface",
        "__no_such_interface__",
        "--ipv4-target",
        "127.0.0.1:1",
        "--ipv6-target",
        "[::1]:1",
    ]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&unknown.stderr).contains("no adapter matches interface selector")
    );

    let bad_target = multilink(&["probe", "--ipv4-target", "not-a-target"]);
    assert_eq!(bad_target.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_target.stderr).contains("IPv4 target"));
}

fn baseline_loopback() -> (u64, String, String) {
    let output = multilink(&["discover", "--json"]);
    assert!(output.status.success());
    let json = json_stdout(&output);
    let loopback = json["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|adapter| adapter["classification"]["class"] == "loopback")
        .expect("loopback adapter in discovery");
    (
        loopback["if_index"].as_u64().expect("loopback if_index"),
        loopback["luid"]
            .as_str()
            .expect("loopback luid")
            .to_string(),
        json["timestamp_utc"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    )
}

#[test]
fn config_and_cli_overrides_apply_to_discover_and_probe() {
    let (loopback_index, loopback_luid, _) = baseline_loopback();
    let config = TempConfig::new(&format!(
        r#"{{"adapter_overrides":{{"{loopback_index}":"tunnel"}}}}"#
    ));
    let config_path = config.path().to_str().expect("temp config path");

    let output = multilink(&["discover", "--config", config_path, "--json"]);
    assert!(
        output.status.success(),
        "discover with config failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = json_stdout(&output);
    let adapter = json["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|adapter| adapter["if_index"] == loopback_index)
        .expect("loopback adapter");
    assert_eq!(adapter["classification"]["class"], "tunnel");
    assert_eq!(adapter["classification"]["confidence"], "manual");
    let evidence = adapter["classification"]["evidence"].as_array().unwrap();
    assert!(evidence.iter().any(|e| {
        e["kind"] == "manual_override"
            && e["detail"]
                .as_str()
                .is_some_and(|detail| detail.contains("tunnel"))
    }));
    assert!(adapter["notes"].as_array().unwrap().iter().any(|note| {
        note.as_str()
            .is_some_and(|note| note.contains("overridden manually"))
    }));
    assert!(json["warnings"].as_array().unwrap().iter().all(|warning| {
        !warning
            .as_str()
            .unwrap_or_default()
            .contains("matched no adapter")
    }));

    // A CLI override is applied after config-file overrides.
    let override_arg = format!("{loopback_luid}=wifi");
    let output = multilink(&[
        "discover",
        "--config",
        config_path,
        "--override",
        &override_arg,
        "--json",
    ]);
    assert!(
        output.status.success(),
        "discover with config+override failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = json_stdout(&output);
    let adapter = json["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|adapter| adapter["if_index"] == loopback_index)
        .expect("loopback adapter");
    assert_eq!(adapter["classification"]["class"], "wifi");
    assert_eq!(adapter["classification"]["confidence"], "manual");
    let manual_count = adapter["classification"]["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "manual_override")
        .count();
    assert_eq!(manual_count, 2, "both config and CLI overrides recorded");

    // Probe uses the same options and reports the effective interface class.
    let listener4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind IPv4 loopback");
    let listener6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).expect("bind IPv6 loopback");
    let port4 = listener4.local_addr().unwrap().port();
    let port6 = listener6.local_addr().unwrap().port();
    let target4 = format!("127.0.0.1:{port4}");
    let target6 = format!("[::1]:{port6}");
    let loopback_index_arg = loopback_index.to_string();
    let output = multilink(&[
        "probe",
        "--config",
        config_path,
        "--override",
        &override_arg,
        "--interface",
        &loopback_index_arg,
        "--ipv4-target",
        &target4,
        "--ipv6-target",
        &target6,
        "--timeout-ms",
        "2000",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "probe with overrides failed: {}\nstdout: {}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    let report = json_stdout(&output);
    let results = report["results"].as_array().expect("probe results");
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|result| result["interface_class"] == "wifi" && result["success"] == true)
    );
    drop(listener4);
    drop(listener6);
}

#[test]
fn unmatched_override_warns_and_invalid_config_errors() {
    let output = multilink(&["discover", "--override", "__missing__=wifi", "--json"]);
    assert!(output.status.success());
    let json = json_stdout(&output);
    let warnings = json["warnings"].as_array().expect("warnings array");
    assert!(
        warnings.iter().any(|warning| {
            warning.as_str().is_some_and(|text| {
                text.contains("manual override selector '__missing__' matched no adapter")
            })
        }),
        "unmatched selector warning missing: {warnings:?}"
    );

    let bad_override = multilink(&["discover", "--override", "__missing__"]);
    assert_eq!(bad_override.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_override.stderr).contains("expected SELECTOR=CLASS"));

    let bad_class = multilink(&["discover", "--override", "10=modem"]);
    assert_eq!(bad_class.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&bad_class.stderr).contains("unknown adapter class"));

    let missing = multilink(&["discover", "--config", "__missing_config__.json"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("failed to read config"));

    let invalid = TempConfig::new(r#"{"unknown":true}"#);
    let invalid_path = invalid.path().to_str().expect("temp config path");
    let invalid_output = multilink(&["discover", "--config", invalid_path]);
    assert_eq!(invalid_output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid_output.stderr).contains("invalid config"));
}
