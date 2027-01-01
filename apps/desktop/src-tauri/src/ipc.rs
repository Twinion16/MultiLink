//! Typed arguments of the `ml_*` commands.
//!
//! Every command with input takes one struct named `request` or `patch`. A wrong or missing name
//! is then an error; loose arguments with a wrong name would silently become `None`.

use std::collections::BTreeMap;
use std::net::{SocketAddrV4, SocketAddrV6};

use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterClass {
    Wifi,
    Ethernet,
    UsbTether,
    Bluetooth,
    Virtual,
    Loopback,
    Tunnel,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BondingMode {
    Automatic,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchedulingPolicy {
    Balanced,
    Throughput,
    Latency,
    Failover,
    Redundant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ipv6Policy {
    BlockV1,
    AllowWithWarning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Dark,
    Light,
    System,
}

pub const MIN_REFRESH_INTERVAL_MS: u32 = 500;
pub const MAX_REFRESH_INTERVAL_MS: u32 = 30_000;

impl PreferencesPatch {
    pub fn validate(&self) -> Result<(), String> {
        in_range(
            "refresh_interval_ms",
            self.refresh_interval_ms,
            MIN_REFRESH_INTERVAL_MS,
            MAX_REFRESH_INTERVAL_MS,
        )
    }
}

impl SettingsPatch {
    /// True when the patch tries to change any daemon/tunnel/server/path/override setting
    /// rather than only local UI preferences.
    pub fn touches_backend_settings(&self) -> bool {
        self.bonding_mode.is_some()
            || self.policy.is_some()
            || self.redundant_copies.is_some()
            || self.reorder_timeout_ms.is_some()
            || self.configured_inner_mtu.is_some()
            || self.fallback_inner_mtu.is_some()
            || self.ipv6_policy.is_some()
            || self.server.is_some()
            || self.adapter_overrides.is_some()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotRequest {
    pub window_seconds: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscoveryRequest {
    pub overrides: Option<BTreeMap<String, AdapterClass>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeRequest {
    pub interface: Option<String>,
    pub timeout_ms: Option<u64>,
    pub ipv4_target: Option<SocketAddrV4>,
    pub ipv6_target: Option<SocketAddrV6>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectRequest {
    pub plan_id: String,
    pub confirmed: bool,
}

/// Changed settings only; an omitted field keeps its stored value.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsPatch {
    pub bonding_mode: Option<BondingMode>,
    pub policy: Option<SchedulingPolicy>,
    pub redundant_copies: Option<u8>,
    pub reorder_timeout_ms: Option<u16>,
    pub configured_inner_mtu: Option<u16>,
    pub fallback_inner_mtu: Option<u16>,
    pub ipv6_policy: Option<Ipv6Policy>,
    pub server: Option<ServerPatch>,
    /// `null` removes that adapter's override.
    pub adapter_overrides: Option<BTreeMap<String, Option<AdapterClass>>>,
    pub preferences: Option<PreferencesPatch>,
}

/// Has no `psk_configured`: the UI can never claim that a secret exists.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerPatch {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub server_public_key: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreferencesPatch {
    pub theme: Option<Theme>,
    pub refresh_interval_ms: Option<u32>,
    pub minimize_to_tray: Option<bool>,
    pub auto_refresh_discovery: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathPreferencePatch {
    pub selector: String,
    pub enabled: Option<bool>,
    pub priority: Option<u8>,
    pub backup: Option<bool>,
    /// Omitted keeps the cap (`None`); `null` removes it (`Some(None)`).
    #[serde(default, deserialize_with = "present")]
    pub data_limit_gb: Option<Option<u32>>,
}

fn present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Rules that the types cannot express. The message is shown to the user.
pub trait Validate {
    fn validate(&self) -> Result<(), String>;
}

/// Keeps the byte count of a cap exact in JavaScript (2^53 - 1 bytes).
const MAX_DATA_LIMIT_GB: u32 = 8_388_607;

fn in_range<T>(name: &str, value: Option<T>, min: T, max: T) -> Result<(), String>
where
    T: PartialOrd + std::fmt::Display,
{
    match value {
        Some(value) if value < min || value > max => Err(format!(
            "{name} must be between {min} and {max} (got {value})"
        )),
        _ => Ok(()),
    }
}

/// 32 bytes as 64 hex digits, or as padded base64 with no stray bits in the last character.
fn is_public_key(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() == 64 {
        return bytes.iter().all(u8::is_ascii_hexdigit);
    }
    bytes.len() == 44
        && bytes[43] == b'='
        && bytes[..43]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        && b"AEIMQUYcgkosw048".contains(&bytes[42])
}

impl Validate for SnapshotRequest {
    fn validate(&self) -> Result<(), String> {
        in_range("window_seconds", self.window_seconds, 1, 3600)
    }
}

impl Validate for DiscoveryRequest {
    fn validate(&self) -> Result<(), String> {
        Ok(())
    }
}

impl Validate for ProbeRequest {
    fn validate(&self) -> Result<(), String> {
        in_range("timeout_ms", self.timeout_ms, 1, 60_000)
    }
}

impl Validate for ConnectRequest {
    fn validate(&self) -> Result<(), String> {
        if self.plan_id.is_empty() {
            return Err("ml_connect needs the plan_id of the plan that was shown".into());
        }
        if !self.confirmed {
            return Err("ml_connect needs the user to confirm the plan".into());
        }
        Ok(())
    }
}

impl Validate for SettingsPatch {
    fn validate(&self) -> Result<(), String> {
        in_range("redundant_copies", self.redundant_copies, 2, 8)?;
        in_range("reorder_timeout_ms", self.reorder_timeout_ms, 0, 64)?;
        in_range("configured_inner_mtu", self.configured_inner_mtu, 576, 1400)?;
        in_range("fallback_inner_mtu", self.fallback_inner_mtu, 576, 1400)?;
        if let Some(prefs) = &self.preferences {
            prefs.validate()?;
        }
        let Some(server) = &self.server else {
            return Ok(());
        };
        in_range("server port", server.port, 1, u16::MAX)?;
        if let Some(host) = &server.host
            && (host.is_empty()
                || host.len() > 253
                || host.contains(|c: char| c.is_whitespace() || c == '/'))
        {
            return Err("server host must be a host name or IP address without spaces".into());
        }
        if let Some(key) = &server.server_public_key
            && !is_public_key(key)
        {
            return Err("server public key must be 32 bytes, written as base64 or hex".into());
        }
        Ok(())
    }
}

impl Validate for PathPreferencePatch {
    fn validate(&self) -> Result<(), String> {
        if self.selector.trim().is_empty() {
            return Err("selector must name an adapter".into());
        }
        in_range(
            "data_limit_gb",
            self.data_limit_gb.flatten(),
            1,
            MAX_DATA_LIMIT_GB,
        )
    }
}

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    use super::*;

    fn check<T: DeserializeOwned + Validate>(value: Value) -> Result<T, String> {
        let parsed: T = serde_json::from_value(value).map_err(|error| error.to_string())?;
        parsed.validate()?;
        Ok(parsed)
    }

    fn assert_refused<T: DeserializeOwned + Validate>(value: Value, expected: &str) {
        match check::<T>(value.clone()) {
            Ok(_) => panic!("{value} was accepted"),
            Err(message) => assert!(message.contains(expected), "{value} gave: {message}"),
        }
    }

    /// The same file is checked against the frontend adapter in `ipc-contract.test.ts`.
    #[test]
    fn accepts_every_request_the_frontend_sends() {
        let requests: Vec<Value> =
            serde_json::from_str(include_str!("../../tests/contract/ipc-requests.json")).unwrap();
        let mut with_input = 0;
        for entry in requests {
            let args = &entry["args"];
            let result = match entry["command"].as_str().unwrap() {
                "ml_get_snapshot" => check::<SnapshotRequest>(args["request"].clone()).map(drop),
                "ml_discover_adapters" | "ml_run_doctor" => {
                    check::<DiscoveryRequest>(args["request"].clone()).map(drop)
                }
                "ml_run_probes" => check::<ProbeRequest>(args["request"].clone()).map(drop),
                "ml_connect" => check::<ConnectRequest>(args["request"].clone()).map(drop),
                "ml_update_settings" => check::<SettingsPatch>(args["patch"].clone()).map(drop),
                "ml_set_path_preference" => {
                    check::<PathPreferencePatch>(args["patch"].clone()).map(drop)
                }
                other => {
                    assert_eq!(args, &json!({}), "{other} has input but no type here");
                    continue;
                }
            };
            assert_eq!(result, Ok(()), "{entry}");
            with_input += 1;
        }
        assert_eq!(with_input, 7);
    }

    #[test]
    fn refuses_unknown_fields() {
        assert_refused::<SnapshotRequest>(json!({ "windowSeconds": 60 }), "windowSeconds");
        assert_refused::<SettingsPatch>(json!({ "path_preferences": {} }), "path_preferences");
        assert_refused::<SettingsPatch>(
            json!({ "server": { "psk_configured": true } }),
            "psk_configured",
        );
    }

    #[test]
    fn connect_needs_a_plan_and_confirmation() {
        assert_refused::<ConnectRequest>(json!({ "plan_id": "", "confirmed": true }), "plan");
        assert_refused::<ConnectRequest>(json!({ "plan_id": "a", "confirmed": false }), "confirm");
    }

    #[test]
    fn refuses_values_out_of_range() {
        assert_refused::<SnapshotRequest>(json!({ "window_seconds": 0 }), "window_seconds");
        assert_refused::<ProbeRequest>(json!({ "timeout_ms": 0 }), "timeout_ms");
        assert_refused::<SettingsPatch>(json!({ "redundant_copies": 1 }), "redundant_copies");
        assert_refused::<SettingsPatch>(json!({ "reorder_timeout_ms": 65 }), "reorder_timeout_ms");
        assert_refused::<SettingsPatch>(json!({ "configured_inner_mtu": 575 }), "inner_mtu");
        assert_refused::<SettingsPatch>(json!({ "fallback_inner_mtu": 1401 }), "inner_mtu");
        assert_refused::<SettingsPatch>(json!({ "server": { "port": 0 } }), "port");
        assert_refused::<SettingsPatch>(
            json!({ "preferences": { "refresh_interval_ms": 499 } }),
            "refresh_interval_ms",
        );
        assert_refused::<SettingsPatch>(
            json!({ "preferences": { "refresh_interval_ms": 30001 } }),
            "refresh_interval_ms",
        );
        assert!(
            check::<SettingsPatch>(json!({ "preferences": { "refresh_interval_ms": 500 } }))
                .is_ok()
        );
        assert!(
            check::<SettingsPatch>(json!({ "preferences": { "refresh_interval_ms": 30000 } }))
                .is_ok()
        );
        assert_refused::<PathPreferencePatch>(
            json!({ "selector": "x", "data_limit_gb": 0 }),
            "data_limit_gb",
        );
        assert_refused::<PathPreferencePatch>(json!({ "selector": " " }), "selector");
    }

    #[test]
    fn detects_backend_versus_preference_only_patches() {
        let prefs_only: SettingsPatch = check(json!({
            "preferences": { "theme": "light", "refresh_interval_ms": 2000 }
        }))
        .unwrap();
        assert!(!prefs_only.touches_backend_settings());

        let with_backend: SettingsPatch = check(json!({
            "configured_inner_mtu": 1300,
            "preferences": { "theme": "light" }
        }))
        .unwrap();
        assert!(with_backend.touches_backend_settings());
    }

    #[test]
    fn checks_the_server_host_and_public_key() {
        assert_refused::<SettingsPatch>(json!({ "server": { "host": "a b" } }), "host");
        assert_refused::<SettingsPatch>(json!({ "server": { "host": "" } }), "host");
        let key = |text: String| json!({ "server": { "server_public_key": text } });
        assert_refused::<SettingsPatch>(key("abc".into()), "public key");
        assert_refused::<SettingsPatch>(key("g".repeat(64)), "public key");
        // Same length as a valid key, but its last character carries bits beyond 32 bytes.
        assert_refused::<SettingsPatch>(key(format!("{}B=", "A".repeat(42))), "public key");
        assert!(check::<SettingsPatch>(key("0f".repeat(32))).is_ok());
        assert!(check::<SettingsPatch>(key(format!("{}=", "A".repeat(43)))).is_ok());
    }

    #[test]
    fn a_null_data_cap_differs_from_an_omitted_one() {
        let kept: PathPreferencePatch = check(json!({ "selector": "x" })).unwrap();
        let removed: PathPreferencePatch =
            check(json!({ "selector": "x", "data_limit_gb": null })).unwrap();
        assert_eq!(kept.data_limit_gb, None);
        assert_eq!(removed.data_limit_gb, Some(None));
    }
}
