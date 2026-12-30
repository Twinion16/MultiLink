//! `service.toml`: the settings that only the installation writes.

use anyhow::{Context, Result, bail};
use multilink_control::Sid;
use multilink_proto::key_text::file_mistake;
use serde::Deserialize;

pub const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    adapter_guid: String,
    allowed_user: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ServiceSettings {
    /// Identifies our network adapter for the life of this installation.
    pub adapter: u128,
    /// The account that installed MultiLink. It may connect, disconnect and
    /// see the status. Without it, only administrators can.
    pub allowed_user: Option<Sid>,
}

impl ServiceSettings {
    pub fn parse(text: &str) -> Result<Self> {
        let file: File = toml::from_str(text).map_err(|error| {
            let start = error.span().map(|span| span.start);
            anyhow::Error::msg(file_mistake(text, start, error.message()))
        })?;
        if file.version != VERSION {
            bail!(
                "version {} is not supported, expected {VERSION}",
                file.version
            );
        }
        let allowed_user = file
            .allowed_user
            .map(|sid| Sid::parse(&sid).context("allowed_user is not the SID of one user"))
            .transpose()?;
        Ok(Self {
            adapter: parse_guid(&file.adapter_guid)
                .context("adapter_guid must look like 01234567-89ab-cdef-0123-456789abcdef")?,
            allowed_user,
        })
    }
}

fn parse_guid(text: &str) -> Option<u128> {
    let groups: Vec<&str> = text.split('-').collect();
    let lengths: Vec<usize> = groups.iter().map(|group| group.len()).collect();
    let digits = groups.concat();
    if lengths != [8, 4, 4, 4, 12] || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(&digits, 16)
        .ok()
        .filter(|guid| *guid != 0)
}

/// Whom the service obeys besides administrators. A mistake in the settings
/// or a deleted account must not give anybody else access.
#[cfg(windows)]
pub fn access(
    user: Option<Sid>,
    is_user: impl FnOnce(&Sid) -> std::io::Result<bool>,
    log: &crate::log::Log,
) -> multilink_control::pipe::Access {
    let user = user.filter(|user| {
        let known = is_user(user);
        let found = matches!(known, Ok(true));
        if !found {
            let details = serde_json::json!({ "reason": match known {
                Ok(_) => "it is not a user".to_owned(),
                Err(error) => error.to_string(),
            }});
            log.event("warning", "allowed_user_ignored", details);
        }
        found
    });
    multilink_control::pipe::Access::Service { user }
}

/// Read `client.toml` and the key files next to it from the folder that only
/// administrators can change.
#[cfg(windows)]
pub fn client_settings(
    folder: &multilink_windows::PrivateFolder,
) -> Result<(String, multilink_client::config::Settings)> {
    use multilink_client::{config::Settings, keys::MAX_FILE_BYTES};
    const MAX_CONFIG_BYTES: u64 = 64 * 1024;
    let text = folder.read("client.toml", MAX_CONFIG_BYTES);
    let text = text.context("cannot read client.toml in the MultiLink folder")?;
    let text = String::from_utf8(text)
        .ok()
        .context("client.toml is not a text file")?;
    let settings = Settings::read(&text, |file| {
        // Never show the name: it could be a key by mistake.
        let name = file.to_str().context("the file name is not readable")?;
        folder
            .read(name, MAX_FILE_BYTES)
            .context("cannot read the key file")
    })
    .context("invalid client.toml")?;
    Ok((text, settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
version = 1
adapter_guid = "01234567-89ab-cdef-0123-456789ABCDEF"
allowed_user = "S-1-5-21-1-2-3-1001"
"#;

    #[test]
    fn the_adapter_and_the_user_are_read() {
        let settings = ServiceSettings::parse(VALID).unwrap();
        assert_eq!(settings.adapter, 0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
        let user = Sid::parse("S-1-5-21-1-2-3-1001");
        assert_eq!(settings.allowed_user, user);
        let without = VALID.replace("allowed_user", "# allowed_user");
        let settings = ServiceSettings::parse(&without).unwrap();
        assert_eq!(settings.allowed_user, None);
    }

    #[test]
    fn mistakes_are_refused() {
        for (from, to) in [
            ("version = 1", "version = 2"),
            ("version = 1", "version = 1\nserver = \"x\""),
            ("S-1-5-21-1-2-3-1001", "S-1-1-0"),
            ("S-1-5-21-1-2-3-1001", "S-1-5-32-545"),
            ("S-1-5-21-1-2-3-1001", "Alice"),
            ("S-1-5-21-1-2-3-1001", ""),
            ("01234567-", ""),
            ("01234567-", "0123456-7"),
            ("01234567-", "+1234567-"),
            ("01234567-", "{01234567-"),
            (
                "01234567-89ab-cdef-0123-456789ABCDEF",
                "00000000-0000-0000-0000-000000000000",
            ),
        ] {
            let text = VALID.replace(from, to);
            assert_ne!(text, VALID);
            ServiceSettings::parse(&text).unwrap_err();
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_a_known_user_gets_access() {
        use multilink_control::pipe::Access;
        let output = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = crate::log::Log::new(Shared(output.clone()));
        let sid = Sid::parse("S-1-5-21-1-2-3-1001");
        let allowed = |result| match access(sid.clone(), |_| result, &log) {
            Access::Service { user } => user,
            other => panic!("{other:?}"),
        };
        assert_eq!(allowed(Ok(true)), sid);
        assert!(output.lock().unwrap().is_empty());
        assert_eq!(allowed(Ok(false)), None);
        assert_eq!(allowed(Err(std::io::ErrorKind::NotFound.into())), None);
        let log = String::from_utf8(output.lock().unwrap().clone()).unwrap();
        assert_eq!(log.matches("allowed_user_ignored").count(), 2);
        assert!(!log.contains("S-1-5"));
    }

    #[cfg(windows)]
    struct Shared(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    #[cfg(windows)]
    impl std::io::Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_client_settings_come_from_the_private_folder_only() {
        use multilink_client::keys::{Secret, write_secret};
        use std::fs;
        let path = std::env::temp_dir().join(format!("multilinkd-folder-{}", std::process::id()));
        let me = multilink_control::pipe::current_user().unwrap();
        let folder = multilink_windows::PrivateFolder::open_for_test(&path, me.as_str()).unwrap();
        let file = path.join("client.toml");
        let example = include_str!("../../multilink-client/client.example.toml")
            .replace("REPLACE_WITH_SERVER_PUBLIC_KEY", &"11".repeat(32));
        let key = "5e".repeat(32);
        let load = |text: &str| {
            fs::write(&file, text).unwrap();
            client_settings(&folder).map(|(read, settings)| {
                assert_eq!(read, text);
                settings.paths.len()
            })
        };
        let missing = load(&example);
        write_secret(&path.join("client.key.dpapi"), Secret::PrivateKey, &[3; 32]).unwrap();
        write_secret(&path.join("psk.dpapi"), Secret::Psk, &[4; 32]).unwrap();
        let valid = load(&example);
        let outside = load(&example.replace("psk.dpapi", "../psk.dpapi"));
        let misplaced = load(&example.replace("psk.dpapi", &key));
        drop(folder);
        fs::remove_dir_all(&path).unwrap();

        assert_eq!(valid.unwrap(), 2);
        let error = format!("{:#}", missing.unwrap_err());
        assert!(error.contains("private_key_file"), "{error}");
        let error = format!("{:#}", outside.unwrap_err());
        assert!(error.contains("plain name"), "{error}");
        assert!(!format!("{:?}", misplaced.unwrap_err()).contains(&key));
    }
}
