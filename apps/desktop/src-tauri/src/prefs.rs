//! Persistent local desktop preferences stored in the user's app config directory.
//!
//! Server, Noise key, PSK, scheduling, MTU, and per-path settings belong to the daemon's
//! `client.toml` and DPAPI secret files; `multilink-control` deliberately omits settings mutation,
//! so this module reads and writes UI-only preferences exclusively.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ipc::{MAX_REFRESH_INTERVAL_MS, MIN_REFRESH_INTERVAL_MS, PreferencesPatch, Theme};
use crate::model::{AppServerSettingsView, AppSettingsView, ContractError, DesktopPreferences};

pub(crate) const PREFERENCES_FILENAME: &str = "preferences.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PreferencesFile {
    version: u8,
    theme: Theme,
    refresh_interval_ms: u32,
    minimize_to_tray: bool,
    auto_refresh_discovery: bool,
}

impl PreferencesFile {
    fn from_prefs(prefs: &DesktopPreferences) -> Self {
        Self {
            version: 1,
            theme: prefs.theme,
            refresh_interval_ms: prefs.refresh_interval_ms,
            minimize_to_tray: prefs.minimize_to_tray,
            auto_refresh_discovery: prefs.auto_refresh_discovery,
        }
    }

    fn into_validated_prefs(self) -> Result<DesktopPreferences, String> {
        if self.version != 1 {
            return Err(format!(
                "Unsupported preferences file version {} (expected 1).",
                self.version
            ));
        }
        if !(MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&self.refresh_interval_ms)
        {
            return Err(format!(
                "Saved refresh_interval_ms {} is outside {}..={}.",
                self.refresh_interval_ms, MIN_REFRESH_INTERVAL_MS, MAX_REFRESH_INTERVAL_MS
            ));
        }
        Ok(DesktopPreferences {
            theme: self.theme,
            refresh_interval_ms: self.refresh_interval_ms,
            minimize_to_tray: self.minimize_to_tray,
            auto_refresh_discovery: self.auto_refresh_discovery,
        })
    }
}

pub(crate) fn preferences_path(dir: &Path) -> PathBuf {
    dir.join(PREFERENCES_FILENAME)
}

pub(crate) fn load_preferences(dir: Option<&Path>) -> Result<DesktopPreferences, ContractError> {
    let Some(dir) = dir else {
        return Ok(DesktopPreferences::default());
    };
    let path = preferences_path(dir);
    let raw = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(DesktopPreferences::default());
        }
        Err(err) => {
            return Err(ContractError {
                code: "CONFIG_ERROR",
                message: format!("Failed to read desktop preferences file: {err}"),
                action_hint: Some("Check user app config directory permissions.".into()),
                retryable: false,
            });
        }
    };
    let parsed: PreferencesFile = serde_json::from_str(&raw).map_err(|err| ContractError {
        code: "CONFIG_ERROR",
        message: format!("Saved desktop preferences file is invalid JSON: {err}"),
        action_hint: Some(
            "Repair or remove preferences.json in your MultiLink config folder.".into(),
        ),
        retryable: false,
    })?;
    parsed
        .into_validated_prefs()
        .map_err(|message| ContractError {
            code: "CONFIG_ERROR",
            message,
            action_hint: Some("Repair preferences.json or reset refresh_interval_ms.".into()),
            retryable: false,
        })
}

pub(crate) fn save_preferences(
    dir: Option<&Path>,
    prefs: &DesktopPreferences,
) -> Result<(), ContractError> {
    let Some(dir) = dir else {
        return Err(ContractError {
            code: "CONFIG_ERROR",
            message: "Desktop app configuration directory is unavailable on this host.".into(),
            action_hint: None,
            retryable: false,
        });
    };
    if !(MIN_REFRESH_INTERVAL_MS..=MAX_REFRESH_INTERVAL_MS).contains(&prefs.refresh_interval_ms) {
        return Err(ContractError {
            code: "VALIDATION_ERROR",
            message: format!(
                "refresh_interval_ms must be between {MIN_REFRESH_INTERVAL_MS} and {MAX_REFRESH_INTERVAL_MS}"
            ),
            action_hint: None,
            retryable: false,
        });
    }

    fs::create_dir_all(dir).map_err(|err| ContractError {
        code: "CONFIG_ERROR",
        message: format!("Failed to create desktop configuration directory: {err}"),
        action_hint: Some("Check user app config folder permissions.".into()),
        retryable: false,
    })?;

    let payload = PreferencesFile::from_prefs(prefs);
    let bytes = serde_json::to_vec_pretty(&payload).map_err(|err| ContractError {
        code: "INTERNAL_ERROR",
        message: format!("Failed to serialize desktop preferences: {err}"),
        action_hint: None,
        retryable: false,
    })?;

    let target = preferences_path(dir);
    let tmp = dir.join(format!("{PREFERENCES_FILENAME}.tmp.{}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(ContractError {
            code: "CONFIG_ERROR",
            message: format!("Failed to write temporary desktop preferences file: {err}"),
            action_hint: Some("Check free disk space and folder permissions.".into()),
            retryable: false,
        });
    }

    if let Err(err) = fs::rename(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(ContractError {
            code: "CONFIG_ERROR",
            message: format!("Failed to persist desktop preferences: {err}"),
            action_hint: Some("Check file locks or permissions in the config directory.".into()),
            retryable: false,
        });
    }

    Ok(())
}

pub(crate) fn apply_preferences_patch(
    current: &DesktopPreferences,
    patch: Option<&PreferencesPatch>,
) -> DesktopPreferences {
    let mut next = current.clone();
    if let Some(patch) = patch {
        if let Some(theme) = patch.theme {
            next.theme = theme;
        }
        if let Some(interval) = patch.refresh_interval_ms {
            next.refresh_interval_ms = interval;
        }
        if let Some(minimize) = patch.minimize_to_tray {
            next.minimize_to_tray = minimize;
        }
        if let Some(auto_refresh) = patch.auto_refresh_discovery {
            next.auto_refresh_discovery = auto_refresh;
        }
    }
    next
}

pub(crate) fn build_settings_view(prefs: DesktopPreferences) -> AppSettingsView {
    AppSettingsView {
        local_preferences_only: true,
        backend_config_reason: Some(
            "The MultiLink service pipe (multilink-control) deliberately exposes only Status, Plan, Connect, and Disconnect. Server endpoint, Noise keys/PSK, scheduling policy, MTU, IPv6 policy, and path priorities/limits are managed in client.toml / DPAPI secret storage and cannot be viewed or edited until a backend settings IPC decision is implemented."
                .into(),
        ),
        bonding_mode: None,
        policy: None,
        redundant_copies: None,
        reorder_timeout_ms: None,
        configured_inner_mtu: None,
        fallback_inner_mtu: None,
        ipv6_policy: None,
        server: AppServerSettingsView {
            host: None,
            port: None,
            server_public_key: None,
            psk_configured: None,
        },
        adapter_overrides: BTreeMap::new(),
        path_preferences: BTreeMap::new(),
        preferences: prefs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "multilink-prefs-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn missing_preferences_file_returns_defaults() {
        let dir = temp_dir("missing");
        let loaded = load_preferences(Some(&dir)).expect("missing file should yield defaults");
        assert_eq!(loaded, DesktopPreferences::default());
        assert!(!dir.exists(), "load must not create directories or files");
    }

    #[test]
    fn save_and_reload_roundtrip_and_overwrites_atomically() {
        let dir = temp_dir("roundtrip");
        let first = DesktopPreferences {
            theme: Theme::Light,
            refresh_interval_ms: 2500,
            minimize_to_tray: true,
            auto_refresh_discovery: false,
        };
        save_preferences(Some(&dir), &first).expect("save first");
        assert_eq!(load_preferences(Some(&dir)).unwrap(), first);

        let second = apply_preferences_patch(
            &first,
            Some(&PreferencesPatch {
                theme: Some(Theme::Dark),
                refresh_interval_ms: Some(1500),
                minimize_to_tray: None,
                auto_refresh_discovery: Some(true),
            }),
        );
        save_preferences(Some(&dir), &second).expect("overwrite second");
        assert_eq!(load_preferences(Some(&dir)).unwrap(), second);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_or_out_of_range_file_is_rejected_not_silently_ignored() {
        let dir = temp_dir("corrupt");
        fs::create_dir_all(&dir).unwrap();
        fs::write(preferences_path(&dir), "{ not valid json").unwrap();
        let err = load_preferences(Some(&dir)).unwrap_err();
        assert_eq!(err.code, "CONFIG_ERROR");

        fs::write(
            preferences_path(&dir),
            r#"{"version":1,"theme":"dark","refresh_interval_ms":100,"minimize_to_tray":false,"auto_refresh_discovery":true}"#,
        )
        .unwrap();
        let err = load_preferences(Some(&dir)).unwrap_err();
        assert_eq!(err.code, "CONFIG_ERROR");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_view_marks_backend_fields_null_and_local_only() {
        let view = build_settings_view(DesktopPreferences {
            theme: Theme::Light,
            refresh_interval_ms: 2000,
            minimize_to_tray: true,
            auto_refresh_discovery: false,
        });
        assert!(view.local_preferences_only);
        assert!(view.backend_config_reason.is_some());
        assert_eq!(view.configured_inner_mtu, None);
        assert_eq!(view.policy, None);
        assert_eq!(view.server.host, None);
        assert_eq!(view.server.port, None);
        assert_eq!(view.server.psk_configured, None);
        assert_eq!(view.preferences.theme, Theme::Light);
        assert_eq!(view.preferences.refresh_interval_ms, 2000);
    }
}
