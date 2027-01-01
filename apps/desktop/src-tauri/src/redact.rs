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
            | "session_token"
            | "client_secret"
            | "password"
            | "passphrase"
            | "credential"
            | "credentials"
            | "authorization"
            | "authorization_header"
            | "auth_header"
            | "auth"
            | "api_key"
            | "x-api-key"
            | "x_api_key"
            | "ssh_key"
            | "server_public_key"
    ) || k.ends_with("_secret")
        || k.ends_with("_token")
        || k.ends_with("_psk")
        || k.ends_with("_password")
        || k.ends_with("_credential")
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
            | "pnp_device_id"
            | "pnp_parent_chain"
            | "device_guid"
            | "adapter_guid"
            | "interface_guid"
            | "device_id"
            | "interface_id"
            | "luid"
            | "adapter_luid"
            | "net_luid"
            | "serial"
            | "serial_number"
            | "ssid"
            | "bssid"
            | "hostname"
            | "computer_name"
            | "device_name"
            | "machine_name"
            | "username"
            | "user"
            | "personal_name"
            | "full_name"
            | "display_name"
            | "account"
            | "owner"
    )
}

fn sensitive_evidence_kind(kind: &str) -> Option<(&'static str, &'static str)> {
    match kind.to_ascii_lowercase().as_str() {
        "pnp_parent_chain" | "pnp_instance_id" | "pnp_device_id" | "serial" | "serial_number" => {
            Some(("device_and_host_identifiers", REDACTED_PNP))
        }
        "ssid" | "bssid" | "adapter_guid" | "interface_guid" | "luid" => {
            Some(("device_and_host_identifiers", REDACTED_ID))
        }
        _ => None,
    }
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
    let evidence_redaction = map
        .get("kind")
        .and_then(Value::as_str)
        .and_then(sensitive_evidence_kind);
    for (key, val) in map.iter_mut() {
        if val.is_null() {
            continue;
        }
        if key == "detail"
            && let Some((category, marker)) = evidence_redaction
        {
            categories.insert(category);
            *val = Value::String(marker.to_owned());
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
    let pass2 = scrub_url_credentials(&pass1, categories);
    let pass3 = scrub_key_assignments(&pass2, categories);
    let pass4 = scrub_embedded_addresses(&pass3, categories);
    scrub_network_and_key_tokens(&pass4, categories)
}

fn scrub_url_credentials(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while let Some(rel) = input[i..].find("://") {
        let scheme_end = i + rel + 3;
        out.push_str(&input[i..scheme_end]);
        let after = &input[scheme_end..];
        let auth_end = after
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\''))
            .unwrap_or(after.len());
        let after_user = if let Some(at_pos) = after[..auth_end].rfind('@') {
            out.push_str(REDACTED_SECRET);
            out.push('@');
            categories.insert("secrets_and_keys");
            scheme_end + at_pos + 1
        } else {
            scheme_end
        };
        let url_tail = &input[after_user..];
        let url_end = url_tail
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\'' | '>' | ')'))
            .unwrap_or(url_tail.len());
        let url_body = &url_tail[..url_end];
        if let Some(q_pos) = url_body.find(['?', '#']) {
            out.push_str(&url_body[..=q_pos]);
            out.push_str(&scrub_url_params(&url_body[q_pos + 1..], categories));
        } else {
            out.push_str(url_body);
        }
        i = after_user + url_end;
    }
    out.push_str(&input[i..]);
    out
}

fn scrub_url_params(query: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(query.len());
    let mut pos = 0;
    while pos < query.len() {
        let rest = &query[pos..];
        let next_sep = rest.find(['&', '#']).unwrap_or(rest.len());
        let segment = &rest[..next_sep];
        if let Some((k, _v)) = segment.split_once('=') {
            let lower_k = k.to_ascii_lowercase();
            let is_sensitive = is_secret_key(&lower_k)
                || lower_k.contains("token")
                || lower_k.contains("secret")
                || lower_k.contains("pass")
                || lower_k.contains("psk")
                || lower_k.contains("auth")
                || lower_k.contains("key");
            if is_sensitive {
                categories.insert("secrets_and_keys");
                out.push_str(k);
                out.push('=');
                out.push_str(REDACTED_SECRET);
            } else {
                out.push_str(segment);
            }
        } else {
            out.push_str(segment);
        }
        if next_sep < rest.len() {
            out.push_str(&rest[next_sep..=next_sep]);
            pos += next_sep + 1;
        } else {
            break;
        }
    }
    out
}

fn scrub_user_paths(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let rest = &input[i..];
        let lower_match = if rest.get(..7).is_some_and(|prefix| {
            prefix.eq_ignore_ascii_case("\\users\\") || prefix.eq_ignore_ascii_case("/users/")
        }) {
            Some(7usize)
        } else if rest
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("/home/"))
        {
            Some(6usize)
        } else {
            None
        };

        if lower_match.is_none()
            && let Some(secret_prefix_len) = [
                "\\secrets\\",
                "/secrets/",
                "\\keys\\",
                "/keys/",
                "\\etc\\multilink\\",
                "/etc/multilink/",
            ]
            .into_iter()
            .find_map(|prefix| {
                rest.get(..prefix.len())
                    .is_some_and(|slice| slice.eq_ignore_ascii_case(prefix))
                    .then_some(prefix.len())
            })
        {
            let mut target_start = i + secret_prefix_len;
            while target_start < bytes.len() && matches!(bytes[target_start], b'\\' | b'/') {
                target_start += 1;
            }
            let mut target_end = target_start;
            while target_end < bytes.len() {
                let ch = input[target_end..].chars().next().unwrap();
                if matches!(ch, ' ' | '\t' | '"' | '\'' | '\n' | '\r') {
                    break;
                }
                target_end += ch.len_utf8();
            }
            if target_end > target_start {
                out.push_str(&input[i..target_start]);
                out.push_str(REDACTED_SECRET);
                categories.insert("secrets_and_keys");
                i = target_end;
                continue;
            }
        }

        if let Some(prefix_len) = lower_match {
            let mut name_start = i + prefix_len;
            // Escaped Windows paths (`C:\\Users\\Name`) leave an extra separator.
            while name_start < bytes.len() && matches!(bytes[name_start], b'\\' | b'/') {
                name_start += 1;
            }
            let mut name_end = name_start;
            while name_end < bytes.len() {
                let ch = input[name_end..].chars().next().unwrap();
                if matches!(ch, '\\' | '/' | '"' | '\'' | '\n' | '\r') {
                    break;
                }
                name_end += ch.len_utf8();
            }
            if name_end > name_start {
                out.push_str(&input[i..name_start]);
                out.push_str(REDACTED_USER);
                categories.insert("user_paths");
                i = name_end;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn match_key_assignment(input: &str, lower: &str, i: usize) -> Option<(usize, bool)> {
    let bytes = input.as_bytes();
    let mut pos = i;
    let mut escaped_quote = false;
    let quote = if bytes.get(pos) == Some(&b'\\')
        && matches!(bytes.get(pos + 1).copied(), Some(b'"' | b'\''))
    {
        escaped_quote = true;
        let q = bytes[pos + 1];
        pos += 2;
        Some(q)
    } else {
        match bytes.get(pos).copied() {
            Some(q @ (b'"' | b'\'')) => {
                pos += 1;
                Some(q)
            }
            _ => None,
        }
    };
    let rest_lower = lower.get(pos..)?;
    const SECRET_KEYS: [&str; 24] = [
        "authorization_header",
        "private_key_file",
        "client_secret",
        "session_token",
        "refresh_token",
        "access_token",
        "bearer_token",
        "psk_material",
        "private_key",
        "credentials",
        "passphrase",
        "auth_header",
        "auth_token",
        "secret_key",
        "credential",
        "x-api-key",
        "x_api_key",
        "password",
        "psk_file",
        "ssh_key",
        "api_key",
        "secret",
        "token",
        "psk",
    ];
    const IDENTITY_KEYS: [&str; 23] = [
        "pnp_instance_id",
        "pnp_device_id",
        "interface_guid",
        "adapter_guid",
        "device_guid",
        "serial_number",
        "machine_name",
        "computer_name",
        "personal_name",
        "display_name",
        "adapter_luid",
        "device_name",
        "full_name",
        "hostname",
        "username",
        "net_luid",
        "account",
        "bssid",
        "owner",
        "luid",
        "guid",
        "ssid",
        "user",
    ];
    let (key_len, is_secret) =
        if let Some(key) = SECRET_KEYS.iter().find(|key| rest_lower.starts_with(**key)) {
            (key.len(), true)
        } else {
            let key = IDENTITY_KEYS
                .iter()
                .find(|key| rest_lower.starts_with(**key))?;
            (key.len(), false)
        };
    let mut after_key = pos + key_len;
    if let Some(q) = quote {
        if escaped_quote {
            if bytes.get(after_key) != Some(&b'\\') || bytes.get(after_key + 1) != Some(&q) {
                return None;
            }
            after_key += 2;
        } else {
            if bytes.get(after_key) != Some(&q) {
                return None;
            }
            after_key += 1;
        }
    }
    let mut sep = after_key;
    while sep < bytes.len() && matches!(bytes[sep], b' ' | b'\t') {
        sep += 1;
    }
    if !matches!(bytes.get(sep), Some(b'=') | Some(b':')) {
        return None;
    }
    let mut value_start = sep + 1;
    while value_start < bytes.len() && matches!(bytes[value_start], b' ' | b'\t') {
        value_start += 1;
    }
    if is_secret {
        let rest_lower_value = lower.get(value_start..)?;
        let scheme_len = if rest_lower_value.starts_with("bearer ") {
            Some(7)
        } else if rest_lower_value.starts_with("basic ") {
            Some(6)
        } else {
            None
        };
        if let Some(scheme_len) = scheme_len {
            value_start += scheme_len;
            while value_start < bytes.len() && matches!(bytes[value_start], b' ' | b'\t') {
                value_start += 1;
            }
        }
    }
    Some((value_start, is_secret))
}

fn redact_value_at(input: &str, start: usize, token: &str) -> (usize, String) {
    let bytes = input.as_bytes();
    if bytes.get(start) == Some(&b'\\')
        && matches!(bytes.get(start + 1).copied(), Some(b'"' | b'\''))
    {
        let quote = bytes[start + 1];
        let delim = format!("\\{}", quote as char);
        let mut j = start + 2;
        let mut escaped = false;
        loop {
            if j >= input.len() {
                return (j, format!("{delim}{token}{delim}"));
            }
            let ch = input[j..].chars().next().unwrap();
            let len = ch.len_utf8();
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                if bytes.get(j + 1) == Some(&quote) {
                    return (j + 2, format!("{delim}{token}{delim}"));
                }
                escaped = true;
            } else if ch == '\n' || ch == '\r' || bytes[j] == quote {
                return (j, format!("{delim}{token}{delim}"));
            }
            j += len;
        }
    }
    if start < bytes.len() && matches!(bytes[start], b'"' | b'\'') {
        let quote = bytes[start] as char;
        let mut j = start + 1;
        let mut escaped = false;
        loop {
            if j >= input.len() {
                return (j, format!("{quote}{token}{quote}"));
            }
            let ch = input[j..].chars().next().unwrap();
            let len = ch.len_utf8();
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == quote {
                return (j + len, format!("{quote}{token}{quote}"));
            } else if ch == '\n' || ch == '\r' {
                return (j, format!("{quote}{token}{quote}"));
            }
            j += len;
        }
    }
    let mut end = start;
    while end < bytes.len()
        && !matches!(
            bytes[end],
            b' ' | b'\t' | b'\r' | b'\n' | b',' | b';' | b'"' | b'\'' | b'}' | b')' | b']'
        )
    {
        end += 1;
    }
    (end, token.to_owned())
}

fn scrub_key_assignments(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();

    while i < input.len() {
        let boundary_ok = i == 0
            || !bytes[i - 1].is_ascii_alphanumeric()
            || matches!(bytes[i], b'"' | b'\'' | b'\\');
        if boundary_ok {
            if let Some((value_start, is_secret)) = match_key_assignment(input, &lower, i) {
                out.push_str(&input[i..value_start]);
                let token = if is_secret {
                    REDACTED_SECRET
                } else {
                    REDACTED_ID
                };
                let (end, replacement) = redact_value_at(input, value_start, token);
                out.push_str(&replacement);
                categories.insert(if is_secret {
                    "secrets_and_keys"
                } else {
                    "device_and_host_identifiers"
                });
                i = end;
                continue;
            }
            let rest_lower = &lower[i..];
            let scheme_len = if rest_lower.starts_with("bearer ") {
                Some(7)
            } else if rest_lower.starts_with("basic ") {
                Some(6)
            } else {
                None
            };
            if let Some(scheme_len) = scheme_len {
                let mut end = i + scheme_len;
                while end < bytes.len() && bytes[end] == b' ' {
                    end += 1;
                }
                out.push_str(&input[i..end]);
                let (value_end, replacement) = redact_value_at(input, end, REDACTED_SECRET);
                out.push_str(&replacement);
                categories.insert("secrets_and_keys");
                i = value_end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn scrub_embedded_addresses(input: &str, categories: &mut BTreeSet<&'static str>) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < input.len() {
        let prev_ok = i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.');
        if bytes[i] == b'['
            && let Some(close_rel) = input[i + 1..].find(']')
        {
            let close = i + 1 + close_rel;
            let inner = &input[i + 1..close];
            if inner.contains(':') && parse_ipv6_candidate(inner).is_some() {
                categories.insert("ip_addresses");
                out.push('[');
                out.push_str(REDACTED_IP);
                out.push(']');
                i = close + 1;
                continue;
            }
        }
        if prev_ok
            && bytes[i].is_ascii_hexdigit()
            && i + 17 <= bytes.len()
            && let Some(candidate) = input.get(i..i + 17)
            && is_mac_literal(candidate)
        {
            categories.insert("mac_addresses");
            out.push_str(REDACTED_MAC);
            i += 17;
            continue;
        }
        if prev_ok && bytes[i].is_ascii_digit() {
            let mut end = i;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            let raw = &input[i..end];
            let core = raw.trim_end_matches('.');
            if !core.is_empty() && core.parse::<Ipv4Addr>().is_ok() {
                categories.insert("ip_addresses");
                out.push_str(REDACTED_IP);
                out.push_str(&raw[core.len()..]);
                i = end;
                continue;
            }
        }
        if prev_ok && (bytes[i].is_ascii_hexdigit() || bytes[i] == b':') {
            let mut end = i;
            while end < bytes.len()
                && (bytes[end].is_ascii_hexdigit() || matches!(bytes[end], b':' | b'.'))
            {
                end += 1;
            }
            let raw = &input[i..end];
            let core_len = raw.trim_end_matches('.').len();
            let core_end = i + core_len;
            let mut zone_end = core_end;
            if core_end < bytes.len() && bytes[core_end] == b'%' {
                let mut z = core_end + 1;
                while z < bytes.len()
                    && (bytes[z].is_ascii_alphanumeric() || matches!(bytes[z], b'_' | b'-' | b'.'))
                {
                    z += 1;
                }
                if z > core_end + 1 {
                    zone_end = z;
                }
            }
            let candidate = &input[i..zone_end];
            if parse_ipv6_candidate(candidate).is_some() {
                categories.insert("ip_addresses");
                out.push_str(REDACTED_IP);
                if zone_end == core_end {
                    out.push_str(&input[core_end..end]);
                }
                i = if zone_end > core_end { zone_end } else { end };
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

    if is_braced_guid(core) {
        categories.insert("device_and_host_identifiers");
        return Some(format!("{prefix}{REDACTED_ID}{suffix}"));
    }

    if is_pnp_instance_token(core) {
        categories.insert("device_and_host_identifiers");
        return Some(format!("{prefix}{REDACTED_PNP}{suffix}"));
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

fn is_braced_guid(s: &str) -> bool {
    let inner = s
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .unwrap_or(s);
    let hex = inner.as_bytes();
    hex.len() == 36
        && hex[8] == b'-'
        && hex[13] == b'-'
        && hex[18] == b'-'
        && hex[23] == b'-'
        && hex
            .iter()
            .enumerate()
            .all(|(idx, b)| matches!(idx, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}

fn is_pnp_instance_token(s: &str) -> bool {
    let upper = s.to_ascii_uppercase();
    const BUSES: [&str; 6] = ["PCI\\", "USB\\", "ACPI\\", "BTH\\", "SWD\\", "HID\\"];
    BUSES.iter().any(|bus| upper.starts_with(bus)) && s.matches('\\').count() >= 2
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

    #[test]
    fn redacts_auth_headers_url_creds_hostnames_usernames_and_malformed_errors() {
        let input = DiagnosticExportInput {
            exported_at_utc: "2026-12-31T15:00:00Z",
            capabilities: &json!({ "adapter_id": "multilinkd-pipe" }),
            snapshot_summary: &json!({
                "last_error": {
                    "code": "HANDSHAKE_FAILED",
                    "message": "POST https://alice:super_url_pw@vpn.example.invalid failed with Authorization: Basic dXNlcjpzZWNyZXQ= and X-Api-Key: secret_api_val_42 on hostname=WORKSTATION-ALICE.local user=AlicePersonal"
                }
            }),
            discovery: Some(&json!({
                "hostname": "CORP-LAPTOP-99",
                "computer_name": "LAPTOP-99",
                "malformed_nested": {
                    "raw_blob": "{\"Authorization\":\"Bearer nested_jwt_tok_77\", \"unclosed",
                    "embedded_v6": "::ffff:192.0.2.88",
                    "username": "BobPersonal"
                }
            })),
            doctor: None::<&serde_json::Value>,
            probes: None::<&serde_json::Value>,
            events: &[json!({
                "message": "private_key: 1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef from /home/carol/config"
            })],
            preferences: &json!({
                "authorization": "Bearer obj_auth_header_99",
                "user": "DanaOwner"
            }),
        };

        let preview = build_diagnostic_preview("2026-12-31T15:00:00Z", &input);
        for sensitive in [
            "super_url_pw",
            "dXNlcjpzZWNyZXQ=",
            "secret_api_val_42",
            "WORKSTATION-ALICE.local",
            "AlicePersonal",
            "CORP-LAPTOP-99",
            "LAPTOP-99",
            "nested_jwt_tok_77",
            "192.0.2.88",
            "BobPersonal",
            "1234567890abcdef",
            "carol",
            "obj_auth_header_99",
            "DanaOwner",
        ] {
            assert!(
                !preview.json_preview.contains(sensitive),
                "leaked `{sensitive}` in:\n{}",
                preview.json_preview
            );
        }
        assert!(preview.json_preview.contains("HANDSHAKE_FAILED"));
    }

    fn export_event_messages(messages: &[&str]) -> DiagnosticBundlePreview {
        let capabilities = json!({});
        let snapshot_summary = json!({});
        let preferences = json!({});
        let events: Vec<Value> = messages
            .iter()
            .map(|message| json!({ "message": message }))
            .collect();
        let input = DiagnosticExportInput {
            exported_at_utc: "2026-12-31T16:00:00Z",
            capabilities: &capabilities,
            snapshot_summary: &snapshot_summary,
            discovery: None::<&Value>,
            doctor: None::<&Value>,
            probes: None::<&Value>,
            events: &events,
            preferences: &preferences,
        };
        build_diagnostic_preview("2026-12-31T16:00:00Z", &input)
    }

    #[test]
    fn unicode_text_never_panics_and_readable_names_are_preserved() {
        let readable = [
            "Aradhy\u{2019}s iPhone",
            "Conexión de red",
            "以太网 2",
            "हॉटस्पॉट नेटवर्क",
            "Local — path not ready",
        ];
        for text in readable {
            let mut categories = BTreeSet::new();
            assert_eq!(scrub_text(text, &mut categories), text);
            assert!(categories.is_empty(), "unexpected redaction for {text}");
            let preview = export_event_messages(&[text]);
            assert!(
                preview.json_preview.contains(text),
                "lost readable text `{text}` in:\n{}",
                preview.json_preview
            );
        }

        let mut categories = BTreeSet::new();
        let scrubbed = scrub_text(
            "以太网 2 C:\\Users\\PersonExample\\AppData",
            &mut categories,
        );
        assert!(!scrubbed.contains("PersonExample"), "leaked in: {scrubbed}");
        assert!(scrubbed.contains("以太网 2"));
        assert!(categories.contains("user_paths"));

        for sample in [
            "éééé",
            "é/Users/TestPerson/x",
            "x/home/TestPerson",
            "以\\Users\\TestPerson\\AppData",
            "a/Users/é",
        ] {
            let mut categories = BTreeSet::new();
            let _ = scrub_text(sample, &mut categories);
        }
    }

    #[test]
    fn redacts_private_data_embedded_in_free_text_and_quoted_assignments() {
        let cases: [(&str, &[&str]); 14] = [
            (
                r"C:\Users\Test Person\AppData\x.toml",
                &["Test Person", "Person"],
            ),
            (
                r"C:\\Users\\Test Person\\AppData",
                &["Test Person", "Person"],
            ),
            ("C:/Users/Test Person/AppData", &["Test Person", "Person"]),
            (r"C:\Users\Test Person", &["Test Person", "Person"]),
            ("192.168.1.5,192.168.1.6", &["192.168.1.5", "192.168.1.6"]),
            ("addr:192.168.1.5", &["192.168.1.5"]),
            ("192.168.1.5->10.0.0.1", &["192.168.1.5", "10.0.0.1"]),
            ("https://203.0.113.9:443/x", &["203.0.113.9"]),
            (r#""psk":"abc""#, &["abc"]),
            (r#""psk": "abc""#, &["abc"]),
            ("addr:aa:bb:cc:dd:ee:ff", &["aa:bb:cc:dd:ee:ff"]),
            ("2001:db8::1,fe80::1%12", &["2001:db8::1", "fe80::1"]),
            ("https://[2001:db8::1]:443/x", &["2001:db8::1"]),
            ("addr:2001:db8::1", &["2001:db8::1"]),
        ];

        for (input, forbidden) in cases {
            let mut categories = BTreeSet::new();
            let scrubbed = scrub_text(input, &mut categories);
            for needle in forbidden {
                assert!(
                    !scrubbed.contains(needle),
                    "scrub_text leaked `{needle}` from `{input}`: {scrubbed}"
                );
            }
            let preview = export_event_messages(&[input]);
            for needle in forbidden {
                assert!(
                    !preview.json_preview.contains(needle),
                    "preview leaked `{needle}` from `{input}` in:\n{}",
                    preview.json_preview
                );
            }
        }

        let mut categories = BTreeSet::new();
        let scrubbed = scrub_text("https://203.0.113.9:443/x", &mut categories);
        assert!(
            scrubbed.contains(":443"),
            "dropped readable port: {scrubbed}"
        );
        assert!(categories.contains("ip_addresses"));

        for readable in [
            "1.100.0",
            "2026-12-31T14:00:00Z",
            "12400",
            "port 443",
            "Wi-Fi",
            "Ethernet 2",
        ] {
            let mut categories = BTreeSet::new();
            assert_eq!(
                scrub_text(readable, &mut categories),
                readable,
                "altered readable text `{readable}`"
            );
            let preview = export_event_messages(&[readable]);
            assert!(
                preview.json_preview.contains(readable),
                "redacted readable `{readable}` in:\n{}",
                preview.json_preview
            );
        }
    }

    #[test]
    fn redacts_adapter_identifiers_pnp_evidence_guids_secret_paths_and_deep_adversarial_json() {
        let secret_guid = "{3F2504E0-4F89-41D3-9A0C-0305E82C3301}";
        let standalone_guid = "{7B9C1122-3344-5566-7788-99AABBCCDDEE}";
        let input = DiagnosticExportInput {
            exported_at_utc: "2027-01-01T11:00:00Z",
            capabilities: &json!({ "adapter_id": "multilinkd-pipe" }),
            snapshot_summary: &json!({
                "paths": [{
                    "name": "Ethernet 2",
                    "adapter_luid": "0x0047008000000000",
                    "interface_guid": secret_guid,
                }]
            }),
            discovery: Some(&json!({
                "adapters": [{
                    "name": "USB Tether",
                    "luid": "0x0006008001000000",
                    "classification": {
                        "class": "usb_tether",
                        "confidence": "high",
                        "evidence": [
                            { "kind": "pnp_bus", "detail": "USB" },
                            { "kind": "pnp_service", "detail": "rndismp6" },
                            { "kind": "pnp_parent_chain", "detail": "USB\\VID_18D1&PID_4EE3\\SERIAL009911" },
                            { "kind": "ssid", "detail": "HomePrivate5G" }
                        ]
                    }
                }]
            })),
            doctor: Some(&json!({
                "nested": [{
                    "deep": {
                        "summary": r"Loaded C:\ProgramData\MultiLink\secrets\psk.bin for personal_name='Arav Test' on BTH\DEV_AABBCCDDEEFF\998877"
                    }
                }]
            })),
            probes: None::<&Value>,
            events: &[json!({
                "message": format!("bad assignment ssid=\"OfficeHiddenNet\" luid=0x0011223344556677 guid={secret_guid} iface={standalone_guid} standalone {standalone_guid} err=\"unterminated\0value")
            })],
            preferences: &json!({
                "theme": "system",
                "display_name": "Personal Account",
                "personal_name": "Full Private Name"
            }),
        };

        let preview = build_diagnostic_preview("2027-01-01T11:00:00Z", &input);
        for sensitive in [
            "0x0047008000000000",
            "0x0006008001000000",
            "0x0011223344556677",
            secret_guid,
            standalone_guid,
            "7B9C1122-3344-5566-7788-99AABBCCDDEE",
            "SERIAL009911",
            "HomePrivate5G",
            "psk.bin",
            "Arav Test",
            "DEV_AABBCCDDEEFF",
            "OfficeHiddenNet",
            "Personal Account",
            "Full Private Name",
        ] {
            assert!(
                !preview.json_preview.contains(sensitive),
                "leaked `{sensitive}` in:\n{}",
                preview.json_preview
            );
        }

        // Safe non-identifying classification evidence stays readable for troubleshooting.
        assert!(preview.json_preview.contains("\"detail\": \"USB\""));
        assert!(preview.json_preview.contains("\"detail\": \"rndismp6\""));
        assert!(preview.json_preview.contains("[REDACTED_PNP]"));
        assert!(preview.json_preview.contains("[REDACTED_ID]"));
        assert!(preview.json_preview.contains("[REDACTED_SECRET]"));
    }

    #[test]
    fn redacts_escaped_json_compound_keys_url_query_secrets_and_key_paths() {
        let escaped_msg = r#"parse failure near {\"token\":\"escaped_jwt_tok_88\",\"ssid\":\"HomeHidden6\",\"psk\":\"escaped_psk_val\"} while fetching https://auth.example.invalid/cb?access_token=q_secret_1&passphrase=q_pass_2#refresh_token=frag_3 and reading secret_key=raw_secret_4 passphrase='quoted phrase secret' pnp_instance_id=USB\VID_18D1&PID_4EE3\SERIAL778899 from C:\ProgramData\MultiLink\keys\server.key"#;
        let preview = export_event_messages(&[escaped_msg]);

        for sensitive in [
            "escaped_jwt_tok_88",
            "HomeHidden6",
            "escaped_psk_val",
            "q_secret_1",
            "q_pass_2",
            "frag_3",
            "raw_secret_4",
            "quoted phrase secret",
            "SERIAL778899",
            "PID_4EE3",
            "server.key",
        ] {
            assert!(
                !preview.json_preview.contains(sensitive),
                "leaked `{sensitive}` in:\n{}",
                preview.json_preview
            );
        }
        assert!(preview.json_preview.contains("parse failure near"));
    }
}
