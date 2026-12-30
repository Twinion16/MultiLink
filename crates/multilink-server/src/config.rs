//! Server configuration file (TOML). Secrets are in separate files.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{Context, Error, Result, bail};
use multilink_engine::{InnerAddressing, ServerConfig, ServerEngine};
use multilink_proto::key_text::file_mistake;
use multilink_proto::{
    DEFAULT_INNER_MTU, MIN_INNER_MTU, PrivateKey, Psk, PublicKey, ResponderConfig,
};
use serde::Deserialize;

use crate::keys::{decode_key, read_secret};

pub const CONFIG_VERSION: u32 = 1;
/// Longest Linux interface name.
const MAX_INTERFACE_LEN: usize = 15;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    version: u32,
    listen: SocketAddr,
    private_key_file: PathBuf,
    psk_file: PathBuf,
    status_file: Option<PathBuf>,
    #[serde(default = "default_label")]
    label: String,
    tunnel: TunnelSection,
    #[serde(default)]
    limits: LimitsSection,
    #[serde(default, rename = "client")]
    clients: Vec<ClientSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TunnelSection {
    #[serde(default = "default_interface")]
    interface: String,
    address: String,
    #[serde(default = "default_mtu")]
    mtu: u16,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsSection {
    max_sessions: Option<usize>,
    max_paths: Option<usize>,
    handshakes_per_ip_per_second: Option<u32>,
    handshakes_per_second: Option<u32>,
    idle_timeout_seconds: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientSection {
    name: String,
    public_key: String,
    address: Ipv4Addr,
}

fn default_label() -> String {
    "multilink-server".to_owned()
}

fn default_interface() -> String {
    "multilink0".to_owned()
}

fn default_mtu() -> u16 {
    DEFAULT_INNER_MTU
}

/// The tunnel network of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tunnel {
    pub interface: String,
    pub address: Ipv4Addr,
    pub prefix_len: u8,
    pub mtu: u16,
}

impl Tunnel {
    pub fn netmask(&self) -> Ipv4Addr {
        Ipv4Addr::from(u32::MAX << (32 - u32::from(self.prefix_len)))
    }

    /// Whether a client can have this address.
    fn is_host(&self, address: Ipv4Addr) -> bool {
        let mask = u32::from(self.netmask());
        let (own, other) = (u32::from(self.address), u32::from(address));
        let host = other & !mask;
        own & mask == other & mask && host != 0 && host != !mask
    }
}

/// Validated settings, including the secrets.
#[derive(Debug, Clone)]
pub struct Settings {
    pub listen: SocketAddr,
    pub status_file: Option<PathBuf>,
    pub tunnel: Tunnel,
    pub client_names: BTreeMap<Ipv4Addr, String>,
    engine: ServerConfig,
}

impl Settings {
    /// Read a configuration file and the key files it names. Relative paths
    /// start at the folder of the configuration file.
    pub fn load(path: &Path) -> Result<Self> {
        let shown = path.display();
        let text = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration '{shown}'"))?;
        let folder = path.parent().unwrap_or(Path::new("."));
        Self::parse(&text, folder).with_context(|| format!("invalid configuration '{shown}'"))
    }

    fn parse(text: &str, folder: &Path) -> Result<Self> {
        let file: ConfigFile = toml::from_str(text).map_err(|error| {
            let start = error.span().map(|span| span.start);
            Error::msg(file_mistake(text, start, error.message()))
        })?;
        if file.version != CONFIG_VERSION {
            bail!(
                "version {} is not supported, expected {CONFIG_VERSION}",
                file.version
            );
        }
        let tunnel = parse_tunnel(file.tunnel)?;
        let mut client_names = BTreeMap::new();
        let mut addresses = Vec::new();
        let mut keys = HashSet::new();
        // A name could be a key by mistake, so errors only show the number.
        for (client, number) in file.clients.into_iter().zip(1..) {
            let name = client.name;
            if name.is_empty() || name.chars().any(char::is_control) {
                bail!("client {number} needs a readable name");
            }
            let key = decode_key(&client.public_key)
                .with_context(|| format!("public key of client {number}"))?;
            let key = PublicKey::from_bytes(*key);
            if !keys.insert(key) {
                bail!("client {number} has the same public key as another client");
            }
            if !tunnel.is_host(client.address) || client.address == tunnel.address {
                bail!(
                    "address {} of client {number} is not a free address in {}/{}",
                    client.address,
                    tunnel.address,
                    tunnel.prefix_len
                );
            }
            if client_names.insert(client.address, name).is_some() {
                bail!("client {number} has the same address as another client");
            }
            addresses.push((key, client.address));
        }
        if addresses.is_empty() {
            bail!("no [[client]] is configured, so nobody could connect");
        }

        let private_key = folder.join(file.private_key_file);
        let private_key = read_secret(&private_key).context("private_key_file")?;
        let psk = read_secret(&folder.join(file.psk_file)).context("psk_file")?;
        let responder = ResponderConfig {
            local_private_key: PrivateKey::from_bytes(*private_key),
            allowed_clients: addresses.iter().map(|(key, _)| *key).collect(),
            psk: Psk::from_bytes(*psk),
        };
        let addressing = InnerAddressing::assigned(tunnel.address, addresses);
        let mut engine = ServerConfig::new(responder, addressing, file.label);
        engine.accepted_mtu = tunnel.mtu;
        let limits = file.limits;
        if let Some(value) = limits.max_sessions {
            engine.max_sessions = value;
        }
        if let Some(value) = limits.max_paths {
            engine.max_paths = value;
        }
        if let Some(value) = limits.handshakes_per_ip_per_second {
            engine.handshake_rate_per_ip_per_sec = value;
        }
        if let Some(value) = limits.handshakes_per_second {
            engine.handshake_rate_global_per_sec = value;
        }
        if let Some(value) = limits.idle_timeout_seconds {
            engine.idle_timeout_us = u64::from(value) * 1_000_000;
        }
        let settings = Self {
            listen: file.listen,
            status_file: file.status_file.map(|path| folder.join(path)),
            tunnel,
            client_names,
            engine,
        };
        settings.new_engine()?;
        Ok(settings)
    }

    /// An engine without sessions.
    pub fn new_engine(&self) -> Result<ServerEngine> {
        Ok(ServerEngine::new(self.engine.clone())?)
    }
}

fn parse_tunnel(section: TunnelSection) -> Result<Tunnel> {
    let name = &section.interface;
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if name.is_empty() || name.len() > MAX_INTERFACE_LEN || !name.chars().all(allowed) {
        bail!("tunnel interface needs 1 to {MAX_INTERFACE_LEN} letters, digits, '-' or '_'");
    }
    let parsed = section
        .address
        .split_once('/')
        .and_then(|(address, prefix)| {
            let address: Ipv4Addr = address.parse().ok()?;
            let prefix: u8 = prefix.parse().ok()?;
            (8..=30).contains(&prefix).then_some((address, prefix))
        });
    let Some((address, prefix_len)) = parsed else {
        bail!("the tunnel address must look like 10.77.0.1/24");
    };
    if !(MIN_INNER_MTU..=DEFAULT_INNER_MTU).contains(&section.mtu) {
        bail!("tunnel mtu must be {MIN_INNER_MTU} to {DEFAULT_INNER_MTU}");
    }
    let tunnel = Tunnel {
        interface: section.interface,
        address,
        prefix_len,
        mtu: section.mtu,
    };
    if !tunnel.is_host(address) {
        bail!("tunnel address {address}/{prefix_len} is not a host address");
    }
    Ok(tunnel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::write_secret;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("multilink-config-{}-{name}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            write_secret(&path.join("server.key"), &[3; 32]).unwrap();
            write_secret(&path.join("psk.key"), &[4; 32]).unwrap();
            Self(path)
        }

        fn parse(&self, text: &str) -> Result<Settings> {
            Settings::parse(text, &self.0)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn valid() -> String {
        format!(
            r#"
version = 1
listen = "0.0.0.0:51820"
private_key_file = "server.key"
psk_file = "psk.key"
status_file = "status.json"

[tunnel]
address = "10.77.0.1/24"

[limits]
max_sessions = 2

[[client]]
name = "laptop"
public_key = "{}"
address = "10.77.0.2"

[[client]]
name = "spare"
public_key = "{}"
address = "10.77.0.3"
"#,
            "11".repeat(32),
            "22".repeat(32)
        )
    }

    #[test]
    fn a_valid_file_gives_settings_with_defaults() {
        let folder = Folder::new("valid");
        let settings = folder.parse(&valid()).unwrap();
        assert_eq!(settings.tunnel.interface, "multilink0");
        assert_eq!(settings.tunnel.mtu, 1400);
        assert_eq!(settings.tunnel.netmask(), Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(settings.engine.max_sessions, 2);

        let small = valid().replace("[tunnel]", "[tunnel]\nmtu = 1300");
        let settings = folder.parse(&small).unwrap();
        assert_eq!(settings.tunnel.mtu, 1_300);
        assert_eq!(settings.engine.accepted_mtu, 1_300, "told to the clients");
        assert_eq!(settings.status_file, Some(folder.0.join("status.json")));
        assert_eq!(
            settings.client_names[&Ipv4Addr::new(10, 77, 0, 2)],
            "laptop"
        );
    }

    #[test]
    fn the_example_file_is_valid() {
        let folder = Folder::new("example");
        let example = include_str!("../server.example.toml");
        let example = example.replace("REPLACE_WITH_CLIENT_PUBLIC_KEY", &"11".repeat(32));
        folder.parse(&example).unwrap();
    }

    #[test]
    fn mistakes_are_refused_with_a_reason() {
        let folder = Folder::new("mistakes");
        let cases = [
            ("version = 1", "version = 2", "version 2"),
            ("version = 1", "version = 1\nprivate_key = \"x\"", "unknown"),
            ("10.77.0.1/24", "10.77.0.1", "must look like"),
            ("10.77.0.1/24", "10.77.0.0/24", "not a host"),
            ("10.77.0.1/24", "10.77.0.1/31", "must look like"),
            ("\"10.77.0.3\"", "\"10.77.0.2\"", "same address"),
            ("\"10.77.0.3\"", "\"10.77.0.1\"", "not a free"),
            ("\"10.77.0.3\"", "\"10.78.0.3\"", "not a free"),
            ("\"10.77.0.3\"", "\"10.77.0.255\"", "not a free"),
            (&"22".repeat(32), &"11".repeat(32), "same public key"),
            (&"22".repeat(32), "22", "public key of client 2"),
            ("max_sessions = 2", "max_sessions = 0", "max_sessions"),
            ("[tunnel]", "[tunnel]\ninterface = \"a/b\"", "interface"),
            ("[tunnel]", "[tunnel]\nmtu = 1500", "mtu"),
            ("psk.key", "missing.key", "psk_file"),
        ];
        for (from, to, reason) in cases {
            let text = valid().replacen(from, to, 1);
            assert_ne!(text, valid());
            let error = format!("{:#}", folder.parse(&text).unwrap_err());
            assert!(error.contains(reason), "'{error}' does not say '{reason}'");
        }
        let nobody = valid();
        let nobody = &nobody[..nobody.find("[[client]]").unwrap()];
        assert!(folder.parse(nobody).is_err());
    }

    /// The file with the key in every place where it can be pasted.
    fn with_misplaced_key(file: &str, key: &str) -> Vec<String> {
        let mut files = Vec::new();
        for line in file.lines().filter(|line| !line.starts_with('#')) {
            let places = match line.split_once(" = ") {
                Some((name, value)) => vec![
                    format!("{name} = \"{key}\""),
                    format!("{name} = \"{key}/24\""),
                    format!("{name} = {key}"),
                    format!("{name} = [\"{key}\"]"),
                    format!("{key} = {value}"),
                    format!("\"{key}, expected a\" = {value}"),
                    format!("{line}\n{line}\n{key} = 1"),
                ],
                None if line.starts_with('[') => {
                    vec![format!("[{key}]"), format!("[[{key}]]"), key.to_owned()]
                }
                None => continue,
            };
            // All places at once, so that two sections get the same name.
            files.extend(places.iter().map(|place| file.replace(line, place)));
            files.extend(places.iter().map(|place| file.replacen(line, place, 1)));
        }
        files
    }

    #[test]
    fn a_key_in_the_wrong_place_is_never_shown() {
        let folder = Folder::new("misplaced");
        let mut shown = Vec::new();
        for key in ["5e".repeat(32), "a1b2c3d4".repeat(8), "12345678".repeat(8)] {
            for file in with_misplaced_key(&valid(), &key) {
                // A name or label can be any text, so that is no mistake.
                let Err(error) = folder.parse(&file) else {
                    continue;
                };
                let error = format!("{error:?}");
                if error.contains(&key[..8]) {
                    shown.push(error);
                }
            }
        }
        assert!(shown.is_empty(), "{}: {shown:#?}", shown.len());
    }

    #[test]
    fn a_mistake_is_found_by_its_line() {
        let folder = Folder::new("line");
        let text = valid().replace("max_sessions = 2", "max_sessions = \"two\"");
        let error = format!("{:#}", folder.parse(&text).unwrap_err());
        assert_eq!(error, "line 12: wrong value, expected usize");
    }

    #[test]
    fn debug_output_contains_no_secret() {
        let folder = Folder::new("debug");
        let shown = format!("{:?}", folder.parse(&valid()).unwrap());
        assert!(!shown.contains(&"03".repeat(32)) && !shown.contains("3, 3, 3"));
        assert!(!shown.contains(&"04".repeat(32)) && !shown.contains("4, 4, 4"));
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_that_others_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("mode");
        let key = folder.0.join("psk.key");
        fs::set_permissions(&key, fs::Permissions::from_mode(0o640)).unwrap();
        let error = format!("{:#}", folder.parse(&valid()).unwrap_err());
        assert!(error.contains("chmod 600"), "{error}");
    }

    #[test]
    fn an_existing_key_is_never_replaced() {
        let folder = Folder::new("replace");
        assert!(write_secret(&folder.0.join("psk.key"), &[9; 32]).is_err());
        assert_eq!(*read_secret(&folder.0.join("psk.key")).unwrap(), [4; 32]);
    }
}
