//! CLI smoke tests for the deterministic simulator binary.

use std::process::{Command, Output};

use multilink_sim::{DEFAULT_SEED, SCENARIOS};
use serde_json::Value;

fn sim_command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_multilink-sim"))
}

fn run(args: &[&str]) -> Output {
    sim_command()
        .args(args)
        .output()
        .expect("simulator binary must spawn")
}

fn parse_stdout(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).expect("stdout must be valid JSON")
}

#[test]
fn list_json_matches_scenario_table() {
    let output = run(&["list", "--json"]);
    assert!(output.status.success(), "list --json must exit 0");
    let parsed = parse_stdout(&output);
    let items = parsed.as_array().expect("list JSON must be an array");
    assert_eq!(items.len(), SCENARIOS.len());
    for (item, info) in items.iter().zip(SCENARIOS.iter()) {
        assert_eq!(item["id"].as_str(), Some(info.id));
        assert_eq!(item["title"].as_str(), Some(info.title));
    }
}

#[test]
fn list_plain_marks_results_as_simulated() {
    let output = run(&["list"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Simulated scenarios"));
    assert!(stdout.contains("not live network tests"));
    for info in SCENARIOS {
        assert!(stdout.contains(info.id), "missing {}", info.id);
    }
}

#[test]
fn run_json_reports_simulated_result_and_checks() {
    let output = run(&["run", "SIM-001", "--json"]);
    assert!(
        output.status.success(),
        "SIM-001 should pass: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = parse_stdout(&output);
    assert_eq!(report["simulated"].as_bool(), Some(true));
    assert_eq!(report["label"].as_str(), Some("simulated"));
    assert_eq!(report["scenario"].as_str(), Some("SIM-001"));
    assert_eq!(report["seed"].as_u64(), Some(DEFAULT_SEED));
    let checks = report["checks"].as_array().expect("checks array");
    assert!(!checks.is_empty());
    assert!(
        checks
            .iter()
            .all(|check| check["passed"] == Value::Bool(true))
    );
}

#[test]
fn run_accepts_hex_seed_and_is_deterministic() {
    let args = ["run", "sim-008", "--seed", "0x4D756C74694C696E", "--json"];
    let first = run(&args);
    let second = run(&args);
    assert!(
        first.status.success(),
        "SIM-008 should pass: {}",
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(second.status.success());
    assert_eq!(
        first.stdout, second.stdout,
        "same seed must produce byte-identical JSON"
    );
    let report = parse_stdout(&first);
    assert_eq!(report["scenario"].as_str(), Some("SIM-008"));
    assert_eq!(report["seed"].as_u64(), Some(DEFAULT_SEED));
    assert_eq!(report["simulated"].as_bool(), Some(true));
    assert!(
        !report["checks"]
            .as_array()
            .expect("checks array")
            .is_empty()
    );
    assert!(
        report["checks"]
            .as_array()
            .expect("checks array")
            .iter()
            .all(|check| check["passed"] == Value::Bool(true))
    );
}

#[test]
fn run_plain_text_marks_results_as_simulated() {
    let output = run(&["run", "SIM-001"]);
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("SIMULATED RESULT"));
    assert!(stdout.contains("not an internet measurement"));
    assert!(stdout.contains("Scenario SIM-001"));
    assert!(stdout.contains("Checks (simulated):"));
}

#[test]
fn run_all_json_passes_every_scenario_and_seed() {
    let output = run(&["run-all", "--seed", "0x1", "--json"]);
    assert!(
        output.status.success(),
        "run-all should pass: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reports = parse_stdout(&output);
    let reports = reports.as_array().expect("run-all JSON array");
    assert_eq!(reports.len(), SCENARIOS.len());
    for (report, info) in reports.iter().zip(SCENARIOS.iter()) {
        assert_eq!(report["scenario"].as_str(), Some(info.id));
        assert_eq!(report["seed"].as_u64(), Some(1));
        assert_eq!(report["simulated"].as_bool(), Some(true));
        let checks = report["checks"].as_array().expect("checks array");
        assert!(!checks.is_empty());
        assert!(
            checks
                .iter()
                .all(|check| check["passed"] == Value::Bool(true)),
            "{} failed a check with seed 1",
            info.id
        );
    }
}

#[test]
fn unknown_scenario_exits_with_code_2() {
    let output = run(&["run", "SIM-999"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown scenario"), "stderr: {stderr}");
}

#[test]
fn invalid_seed_exits_with_code_2() {
    let output = run(&["run", "SIM-001", "--seed", "not-a-number"]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("invalid"), "stderr: {stderr}");
}

#[test]
fn missing_subcommand_exits_with_code_2() {
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(2));
}
