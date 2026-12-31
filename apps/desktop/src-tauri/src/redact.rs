//! Diagnostic bundle preview generation with mandatory scrubbing of secrets,
//! keys, PSKs, tokens, MAC addresses, IP addresses, PnP instance serials, and user paths.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4, SocketAddrV6};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::model::DiagnosticBundlePreview;

const REDACTED_SECRET: &str = "[REDACTED_SECRET]";
const REDACTED_MAC: &str = "[REDACTED_MAC]";
const REDACTED_IP: &str = "[REDACTED_IP]";
const REDACTED_PNP: &str = "[REDACTED_PNP]";
const REDACTED_USER: &str = "[REDACTED_USER]";
const REDACTED_ID: &str = "[REDACTED_ID]";

#[derive(Debug, Serialize)]
pub(crate) struct DiagnosticExportInput<'a, S, C, D, R, P, E, F> {
    pub exported_at_utc: &'a str,
    pub capabilities: &'a C,
    pub snapshot_summary: &'a S,
    pub discovery: Option<&'a D>,
    pub doctor: Option<&'a R>,
    pub probes: Option<&'a P>,
    pub events: &'a [E],
    pub preferences: &'a F,
}

pub(crate) fn build_diagnostic_preview<S, C, D, R, P, E, F>(
    exported_at_utc: &str,
    input: &DiagnosticExportInput<'_, S, C, D, R, P, E, F>,
) -> DiagnosticBundlePreview
where
    S: Serialize,
    C: Serialize,
    D: Serialize,
    R: Serialize,
    P: Serialize,
    E: Serialize,
    F: Serialize,
{
    let mut categories = BTreeSet::from([
        "private_keys_excluded_by_design",
        "psks_excluded_by_design",
        "raw_pnp_serials_excluded",
    ]);

    let mut value = serde_json::to_value(input).unwrap_or_else(|err| {
        serde_json::json!({
            "exported_at_utc": exported_at_utc,
            "serialization_error": err.to_string(),
        })
    });
    redact_value(&mut value, &mut categories);

    let json_preview = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned());

    DiagnosticBundlePreview {
        filename: format!(
            "multilink-diagnostics-{}.json",
            filename_timestamp(exported_at_utc)
        ),
        redacted_fields: categories.into_iter().map(str::to_owned).collect(),
        json_preview,
    }
}

fn filename_timestamp(utc: &str) -> String {
    let cleaned: String = utc
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(15)
        .collect();
    if cleaned.is_empty() {
        "preview".into()
    } else {
        cleaned
    }
}

fn is_secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "private_key"
            | "private_key_file"
            | "psk"
            | "psk_file"
            | "psk_material"
            | "secret"
            | "secrets"
            | "token"
            | "access_token"
            | "refresh_token"
            | "auth_token"
            | "password"
            | "passphrase"
            | "credential"
            | "server_public_key"
    ) || k.ends_with("_secret")
        || k.ends_with("_token")
        || k.ends_with("_psk")
        || k.ends_with("private_key")
}

fn is_mac_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    k == "mac" || k == "mac_address" || k.ends_with("_mac")
}

fn is_pnp_or_identity_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "pnp_instance_id"
            | "pnp_parent_chain"
            | "device_guid"
            | "adapter_guid"
            | "serial"
            | "serial_number"
            | "ssid"
            | "bssid"
            | "hostname"
            | "username"
    )
}

fn is_ip_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    matches!(
        k.as_str(),
        "ip" | "ip_address"
            | "address"
            | "ipv4_addresses"
            | "ipv6_addresses"
            | "gateways"
            | "dns_servers"
            | "destination_prefix"
            | "next_hop"
            | "network_identity"
            | "observed_endpoint"
            | "endpoint"
            | "local_ip"
            | "remote_ip"
            | "target"
            | "ipv4_target"
            | "ipv6_target"
            | "host"
            | "targets"
    )
}

fn redact_value(value: &mut Value, categories: &mut BTreeSet<&'static str>) {
    match value {
        Value::Object(map) => redact_object(map, categories),
        Value::Array(items) => {
            for item in items {
                redact_value(item, categories);
            }
        }
        Value::String(text) => {
            let scrubbed = scrub_text(text, categories);
            *text = scrubbed;
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn redact_object(map: &mut Map<String, Value>, categories: &mut BTreeSet<&'static str>) {
    for (key, val) in map.iter_mut() {
        if val.is_null() {
            continue;
        }
        if is_secret_key(key) {
            categories.insert("secrets_and_keys");
            *val = Value::String(REDACTED_SECRET.to_owned());
            continue;
        }
        if is_mac_key(key) {
            categories.insert("mac_addresses");
            *val = Value::String(REDACTED_MAC.to_owned());
            continue;
        }
        if is_pnp_or_identity_key(key) {
            categories.insert("device_and_host_identifiers");
            *val = if key.eq_ignore_ascii_case("pnp_parent_chain") {
                Value::Array(vec![Value::String(REDACTED_PNP.to_owned())])
            } else {
                Value::String(if key.to_ascii_lowercase().contains("pnp") {
                    REDACTED_PNP.to_owned()
                } else {
                    REDACTED_ID.to_owned()
                })
            };
            continue;
        }
        if is_ip_key(key) {
            redact_ip_field(val, categories);
            continue;
        }
        redact_value(val, categories);
    }
}

fn redact_ip_field(val: &mut Value, categories: &mut BTreeSet<&'static str>) {
    match val {
        Value::String(s) => {
            let scrubbed = scrub_text(s, categories);
            if scrubbed == *s && !s.is_empty() {
                categories.insert("ip_addresses");
                *s = REDACTED_IP.to_owned();
            } else {
                *s = scrubbed;
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_ip_field(item, categories);
            }
        }
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if k == "address" {
                    redact_ip_field(v, categories);
                } else {
                    redact_value(v, categories);
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

pub(crate) fn scrub_text(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let pass1 = scrub_user_paths(input, categories);
    let pass2 = scrub_key_assignments(&pass1, categories);
    scrub_network_and_key_tokens(&pass2, categories)
}

fn scrub_user_paths(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let rest = &input[i..];
        let lower_match = if rest.len() >= 7
            && (rest[..7].eq_ignore_ascii_case("\\users\\")
                || rest[..7].eq_ignore_ascii_case("/users/"))
        {
            Some(7usize)
        } else if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("/home/") {
            Some(6usize)
        } else {
            None
        };

        if let Some(prefix_len) = lower_match {
            let prefix = &rest[..prefix_len];
            let after = &rest[prefix_len..];
            let user_len = after
                .bytes()
                .take_while(|&b| !matches!(b, b'\\' | b'/' | b' ' | b'"' | b'\'' | b',' | b';'))
                .count();
            if user_len > 0 {
                out.push_str(prefix);
                out.push_str(REDACTED_USER);
                categories.insert("user_paths");
                i += prefix_len + user_len;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_key_assignments(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let lower = input.to_ascii_lowercase();
    let needles = [
        "private_key=",
        "psk=",
        "secret=",
        "token=",
        "password=",
        "authorization=",
        "bearer ",
    ];

    while i < input.len() {
        let matched = needles.iter().find(|n| lower[i..].starts_with(*n)).copied();
        if let Some(needle) = matched {
            let boundary_ok = i == 0 || !input.as_bytes()[i - 1].is_ascii_alphanumeric();
            if boundary_ok {
                out.push_str(&input[i..i + needle.len()]);
                out.push_str(REDACTED_SECRET);
                categories.insert("secrets_and_keys");
                let mut end = i + needle.len();
                let bytes = input.as_bytes();
                while end < bytes.len()
                    && !matches!(
                        bytes[end],
                        b' ' | b'\t' | b'\r' | b'\n' | b',' | b';' | b'"' | b'\''
                    )
                {
                    end += 1;
                }
                i = end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_network_and_key_tokens(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        // Tokenize non-whitespace run while keeping trailing sentence punctuation separate.
        let mut end = i;
        while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        let token = &input[i..end];
        if let Some((lhs, rhs)) = token.split_once('=')
            && !lhs.is_empty()
            && !rhs.is_empty()
            && let Some(replaced) = redact_token(rhs, categories)
        {
            out.push_str(lhs);
            out.push('=');
            out.push_str(&replaced);
        } else if let Some(replaced) = redact_token(token, categories) {
            out.push_str(&replaced);
        } else {
            out.push_str(token);
        }
        i = end;
    }
    out
}

fn redact_token(token: &str, categories: &mut BTreeSet<&'static str>) -> Option<String> {
    let (prefix, core, suffix) = trim_wrapping_punct(token);
    if core.is_empty() {
        return None;
    }

    if is_mac_literal(core) {
        categories.insert("mac_addresses");
        return Some(format!("{prefix}{REDACTED_MAC}{suffix}"));
    }

    if looks_like_32byte_key(core) {
        categories.insert("secrets_and_keys");
        return Some(format!("{prefix}{REDACTED_SECRET}{suffix}"));
    }

    if let Some((ip_part, rest)) = split_cidr_or_port(core)
        && (ip_part.parse::<Ipv4Addr>().is_ok() || parse_ipv6_candidate(ip_part).is_some())
    {
        categories.insert("ip_addresses");
        return Some(format!("{prefix}{REDACTED_IP}{rest}{suffix}"));
    }

    if core.parse::<SocketAddrV4>().is_ok() {
        let port = core.rsplit_once(':').map(|(_, p)| p).unwrap_or("");
        categories.insert("ip_addresses");
        return Some(format!("{prefix}{REDACTED_IP}:{port}{suffix}"));
    }

    if core.parse::<SocketAddrV6>().is_ok() {
        let port = core.rsplit_once(':').map(|(_, p)| p).unwrap_or("");
        categories.insert("ip_addresses");
        return Some(format!("{prefix}{REDACTED_IP}:{port}{suffix}"));
    }

    if core.parse::<Ipv4Addr>().is_ok() || parse_ipv6_candidate(core).is_some() {
        categories.insert("ip_addresses");
        return Some(format!("{prefix}{REDACTED_IP}{suffix}"));
    }

    None
}

fn trim_wrapping_punct(token: &str) -> (&str, &str, &str) {
    let start = token
        .char_indices()
        .find(|&(_, c)| !matches!(c, '(' | '"' | '\'' | '<' | '{'))
        .map(|(idx, _)| idx)
        .unwrap_or(token.len());
    let tail = &token[start..];
    let end = tail
        .char_indices()
        .rev()
        .find(|&(_, c)| !matches!(c, '.' | ',' | ';' | ')' | '"' | '\'' | '>' | '}' | ':'))
        .map(|(idx, c)| idx + c.len_utf8())
        .unwrap_or(0);
    // Keep trailing `]` only if part of IPv6 bracketed literal or suffix.
    (&token[..start], &tail[..end], &tail[end..])
}

fn split_cidr_or_port(core: &str) -> Option<(&str, &str)> {
    if let Some(pos) = core.find('/') {
        let (addr, mask) = core.split_at(pos);
        let bits = mask.strip_prefix('/')?;
        if !bits.is_empty() && bits.len() <= 3 && bits.bytes().all(|b| b.is_ascii_digit()) {
            return Some((addr, mask));
        }
    }
    None
}

fn parse_ipv6_candidate(s: &str) -> Option<Ipv6Addr> {
    let trimmed = s
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .unwrap_or(s);
    // Strip optional zone ID (e.g. `%12` or `%eth0`) before parsing.
    let without_zone = trimmed.split('%').next().unwrap_or(trimmed);
    if !without_zone.contains(':') || without_zone.matches(':').count() < 2 {
        return None;
    }
    without_zone.parse::<Ipv6Addr>().ok()
}

fn is_mac_literal(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 17 {
        return false;
    }
    let sep = bytes[2];
    if sep != b':' && sep != b'-' {
        return false;
    }
    bytes.chunks(3).enumerate().all(|(idx, chunk)| match idx {
        5 => chunk.len() == 2 && chunk[0].is_ascii_hexdigit() && chunk[1].is_ascii_hexdigit(),
        _ => {
            chunk.len() == 3
                && chunk[0].is_ascii_hexdigit()
                && chunk[1].is_ascii_hexdigit()
                && chunk[2] == sep
        }
    })
}

fn looks_like_32byte_key(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() == 64 && bytes.iter().all(u8::is_ascii_hexdigit) {
        return true;
    }
    bytes.len() == 44
        && bytes[43] == b'='
        && bytes[..43]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
        && b"AEIMQUYcgkosw048".contains(&bytes[42])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn redacts_secrets_macs_ips_pnp_and_user_paths_while_preserving_versions() {
        let fake_hex_priv = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let fake_b64_psk = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        let fake_mac_colon = "aa:bb:cc:dd:ee:ff";
        let fake_mac_dash = "11-22-33-44-55-66";
        let fake_pub_v4 = "203.0.113.45";
        let fake_priv_v4 = "192.168.55.10";
        let fake_v6 = "2001:db8:85a3::8a2e:370:7334";

        let input = DiagnosticExportInput {
            exported_at_utc: "2026-12-31T14:00:00Z",
            capabilities: &json!({
                "adapter_id": "multilinkd-pipe",
                "backend_version": "0.1.0",
                "rustc_version": "1.100.0"
            }),
            snapshot_summary: &json!({
                "server": { "endpoint": format!("{fake_pub_v4}:51820"), "psk_configured": true },
                "paths": [{
                    "name": "Wi-Fi",
                    "network_identity": format!("{fake_priv_v4}/24"),
                    "observed_endpoint": format!("[{fake_v6}]:443")
                }]
            }),
            discovery: Some(&json!({
                "adapters": [{
                    "name": "Wi-Fi",
                    "mac_address": fake_mac_colon,
                    "pnp_instance_id": "PCI\\VEN_8086&DEV_2725\\SERIAL998877",
                    "pnp_parent_chain": ["ACPI\\PNP0A08\\0"],
                    "ipv4_addresses": [{ "address": fake_priv_v4, "prefix_length": 24 }],
                    "ipv6_addresses": [{ "address": format!("{fake_v6}%12"), "prefix_length": 64 }]
                }],
                "default_routes": [{ "destination_prefix": "0.0.0.0/0", "next_hop": "198.51.100.1" }]
            })),
            doctor: Some(&json!({
                "checks": [{
                    "id": "config",
                    "summary": format!("Loaded C:\\Users\\AliceExample\\AppData\\client.toml psk={fake_b64_psk} Bearer secret_tok_999")
                }]
            })),
            probes: Some(&json!({
                "targets": [{ "family": "ipv4", "address": "198.51.100.9", "port": 443 }],
                "results": [{ "interface_index": 7, "latency_us": 12400 }]
            })),
            events: &[json!({
                "message": format!("Key leak test {fake_hex_priv} on mac={fake_mac_dash} peer={fake_pub_v4}:51820 [{fake_v6}]:51820")
            })],
            preferences: &json!({
                "theme": "dark",
                "psk_material": "should-never-appear",
                "custom_token": "abc-xyz-secret",
                "ssid": "PrivateHomeWiFi"
            }),
        };

        let preview = build_diagnostic_preview("2026-12-31T14:00:00Z", &input);
        assert_eq!(
            preview.filename,
            "multilink-diagnostics-20261231T140000.json"
        );
        for sensitive in [
            fake_hex_priv,
            fake_b64_psk,
            fake_mac_colon,
            fake_mac_dash,
            fake_pub_v4,
            fake_priv_v4,
            fake_v6,
            "198.51.100.1",
            "198.51.100.9",
            "SERIAL998877",
            "AliceExample",
            "secret_tok_999",
            "should-never-appear",
            "abc-xyz-secret",
            "PrivateHomeWiFi",
        ] {
            assert!(
                !preview.json_preview.contains(sensitive),
                "leaked sensitive string `{sensitive}` in:\n{}",
                preview.json_preview
            );
        }

        // Preserve useful diagnostics metadata such as semver, timestamp, and probe latency.
        assert!(preview.json_preview.contains("1.100.0"));
        assert!(preview.json_preview.contains("2026-12-31T14:00:00Z"));
        assert!(preview.json_preview.contains("12400"));
        assert!(preview.redacted_fields.iter().any(|f| f == "mac_addresses"));
        assert!(preview.redacted_fields.iter().any(|f| f == "ip_addresses"));
        assert!(
            preview
                .redacted_fields
                .iter()
                .any(|f| f == "secrets_and_keys")
        );
    }
}
