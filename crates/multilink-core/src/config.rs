//! Read-only configuration and manual adapter classification overrides.
//!
//! M1 does not write configuration files. It reads an optional JSON file and
//! applies profile overrides in memory for one CLI invocation. The only
//! supported setting is `adapter_overrides`, mapping an adapter selector
//! (case-insensitive alias, decimal ifIndex, or LUID) to an [`AdapterClass`].

use crate::model::{AdapterClass, AdapterInfo};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Environment variable that points to an explicit config file.
pub const CONFIG_ENV_VAR: &str = "MULTILINK_CONFIG";

/// Persisted configuration read by M1 CLI commands.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Map of adapter selector to manual class. Selectors are matched as an
    /// alias (case-insensitive), decimal ifIndex, or LUID.
    #[serde(default)]
    pub adapter_overrides: BTreeMap<String, AdapterClass>,
}

/// One in-memory override from either the config file or `--override`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassOverride {
    pub selector: String,
    pub class: AdapterClass,
}

/// Options passed to discovery, doctor, and probe operations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiscoveryOptions {
    /// Applied in order; later entries win when more than one matches.
    pub class_overrides: Vec<ClassOverride>,
}

impl Config {
    /// Parse and validate configuration JSON.
    pub fn parse(json: &str) -> Result<Self> {
        let config: Self =
            serde_json::from_str(json).context("invalid MultiLink configuration JSON")?;
        config.validate()?;
        Ok(config)
    }

    /// Validate semantic constraints that serde cannot express.
    pub fn validate(&self) -> Result<()> {
        for selector in self.adapter_overrides.keys() {
            validate_selector(selector).context("invalid adapter_overrides selector")?;
        }
        Ok(())
    }

    /// Read and validate a config file.
    pub fn from_path(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read config '{}'", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid config '{}'", path.display()))
    }

    /// Convert file overrides into deterministic application order.
    pub fn into_overrides(self) -> Vec<ClassOverride> {
        self.adapter_overrides
            .into_iter()
            .map(|(selector, class)| ClassOverride { selector, class })
            .collect()
    }

    /// Load configuration for a CLI invocation.
    ///
    /// Resolution order: explicit `--config` path, `MULTILINK_CONFIG`, then
    /// `%APPDATA%\MultiLink\config.json` if it exists. An explicit or
    /// environment-specified path must exist and be valid. A missing default
    /// file is not an error.
    pub fn load_effective(explicit: Option<&Path>) -> Result<Self> {
        let path = if let Some(path) = explicit {
            Some(path.to_path_buf())
        } else {
            match std::env::var_os(CONFIG_ENV_VAR) {
                Some(value) if !value.is_empty() => Some(PathBuf::from(value)),
                _ => default_config_path().filter(|path| path.is_file()),
            }
        };
        match path {
            Some(path) => Self::from_path(&path),
            None => Ok(Self::default()),
        }
    }
}

/// Default user config path (`%APPDATA%\MultiLink\config.json` on Windows).
pub fn default_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|profile| PathBuf::from(profile).join("AppData").join("Roaming"))
        })
        .map(|base| base.join("MultiLink").join("config.json"))
}

/// Parse a CLI override in `SELECTOR=CLASS` form.
pub fn parse_override(value: &str) -> Result<ClassOverride> {
    let (selector, class) = value
        .split_once('=')
        .with_context(|| format!("invalid override '{value}': expected SELECTOR=CLASS"))?;
    let selector = selector.trim();
    validate_selector(selector).with_context(|| format!("invalid override '{value}'"))?;
    let class = AdapterClass::from_str(class)
        .map_err(|error| anyhow::anyhow!("invalid override '{value}': {error}"))?;
    Ok(ClassOverride {
        selector: selector.to_string(),
        class,
    })
}

fn validate_selector(selector: &str) -> Result<()> {
    if selector.is_empty() {
        bail!("selector must not be empty");
    }
    if selector.trim() != selector {
        bail!("selector '{selector}' has leading or trailing whitespace");
    }
    if selector.contains('=')
        || selector.contains('\\')
        || selector.contains('/')
        || selector.chars().any(char::is_control)
    {
        bail!("selector '{selector}' contains unsupported characters");
    }
    Ok(())
}

/// Match one selector (case-insensitive alias, decimal ifIndex, or LUID) against
/// adapter identity fields. Used by both interface selection and class overrides.
pub fn selector_matches(selector: &str, alias: &str, if_index: u32, luid: &str) -> bool {
    let selector = selector.trim();
    if selector.is_empty() {
        return false;
    }
    if alias.eq_ignore_ascii_case(selector) {
        return true;
    }
    if selector.parse::<u32>().ok() == Some(if_index) {
        return true;
    }
    let selector_hex = selector
        .strip_prefix("0x")
        .or_else(|| selector.strip_prefix("0X"))
        .unwrap_or(selector);
    let luid_hex = luid
        .strip_prefix("0x")
        .or_else(|| luid.strip_prefix("0X"))
        .unwrap_or(luid);
    !selector_hex.is_empty()
        && selector_hex.len() == luid_hex.len()
        && selector_hex.bytes().all(|byte| byte.is_ascii_hexdigit())
        && selector_hex.eq_ignore_ascii_case(luid_hex)
}

/// Match a selector against a discovered adapter.
pub fn adapter_matches_selector(adapter: &AdapterInfo, selector: &str) -> bool {
    selector_matches(selector, &adapter.name, adapter.if_index, &adapter.luid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_empty_config_uses_defaults() {
        let config = Config::parse("{}").unwrap();
        assert!(config.adapter_overrides.is_empty());
        assert_eq!(config, Config::default());
    }

    #[test]
    fn parse_valid_overrides() {
        let config = Config::parse(
            r#"{"adapter_overrides":{"Ethernet 3":"usb_tether","10":"wifi","0x000000000000000A":"ethernet"}}"#,
        )
        .unwrap();
        assert_eq!(config.adapter_overrides.len(), 3);
        assert_eq!(
            config.adapter_overrides.get("Ethernet 3"),
            Some(&AdapterClass::UsbTether)
        );
        assert_eq!(
            config.adapter_overrides.get("10"),
            Some(&AdapterClass::Wifi)
        );
    }

    #[test]
    fn reject_unknown_config_field_and_bad_class() {
        assert!(Config::parse(r#"{"unknown":true}"#).is_err());
        assert!(Config::parse(r#"{"adapter_overrides":{"WiFi":"modem"}}"#).is_err());
        assert!(Config::parse(r#"{"adapter_overrides":{"":"wifi"}}"#).is_err());
        assert!(Config::parse(r#"{"adapter_overrides":{" WiFi ":"wifi"}}"#).is_err());
    }

    #[test]
    fn parse_override_accepts_class_names_case_insensitively() {
        let parsed = parse_override("  Ethernet 3 = USB_TETHER ").unwrap();
        assert_eq!(parsed.selector, "Ethernet 3");
        assert_eq!(parsed.class, AdapterClass::UsbTether);

        assert_eq!(parse_override("10=wifi").unwrap().class, AdapterClass::Wifi);
        assert_eq!(
            parse_override("0xA=virtual").unwrap().selector,
            "0xA",
            "0x prefix is a valid LUID selector"
        );
        let error = format!("{:#}", parse_override("10=0xA").unwrap_err());
        assert!(
            error.contains("unknown adapter class '0xa'"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn selector_matches_alias_ifindex_and_luid() {
        let luid = "0x000000000000000A";
        assert!(selector_matches("wifi", "WiFi", 10, luid));
        assert!(selector_matches("10", "WiFi", 10, luid));
        assert!(selector_matches("0x000000000000000A", "WiFi", 10, luid));
        assert!(selector_matches("0x000000000000000a", "WiFi", 10, luid));
        assert!(selector_matches("000000000000000A", "WiFi", 10, luid));
        assert!(!selector_matches("0xA", "WiFi", 10, luid));
        assert!(!selector_matches("11", "WiFi", 10, luid));
        assert!(!selector_matches("WiFi 2", "WiFi", 10, luid));
        assert!(!selector_matches("", "WiFi", 10, luid));
        assert!(!selector_matches("0x", "WiFi", 10, luid));
        assert!(!selector_matches("0x000000000000000B", "WiFi", 10, luid));
    }

    #[test]
    fn parse_override_rejects_malformed_input() {
        assert!(parse_override("WiFi").is_err());
        assert!(parse_override("=wifi").is_err());
        assert!(parse_override("WiFi=").is_err());
        assert!(parse_override("a=b=c").is_err());
        assert!(parse_override("WiFi=modem").is_err());
        assert!(parse_override("C:\\bad=wifi").is_err());
    }

    #[test]
    fn adapter_class_roundtrips_string_form() {
        for class in [
            AdapterClass::Wifi,
            AdapterClass::Ethernet,
            AdapterClass::UsbTether,
            AdapterClass::Bluetooth,
            AdapterClass::Virtual,
            AdapterClass::Loopback,
            AdapterClass::Tunnel,
            AdapterClass::Other,
        ] {
            assert_eq!(AdapterClass::from_str(class.as_str()).unwrap(), class);
            assert_eq!(class.to_string(), class.as_str());
        }
        assert!(AdapterClass::from_str("unknown").is_err());
    }
}
