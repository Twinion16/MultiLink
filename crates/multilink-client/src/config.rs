//! Client configuration file (TOML). Secrets are in separate files.

use std::collections::HashSet;
use std::fs;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};

use anyhow::{Context, Error, Result, bail};
use multilink_engine::{
    ClientConfig, ClientEngine, ClientPathConfig, DEFAULT_SERVER_PATH_CAPACITY_BPS,
    DEFAULT_SERVER_PATH_MAX_CAPACITY_BPS, DEFAULT_SERVER_PATH_RTT_US,
};
use multilink_proto::handshake::StaticKeypair;
use multilink_proto::key_text::{decode_key, file_mistake};
use multilink_proto::{
    DEFAULT_INNER_MTU, InitiatorConfig, MAX_PATHS, MIN_INNER_MTU, PrivateKey, Psk, PublicKey,
};
use serde::Deserialize;

use crate::keys::{Secret, open_secret, read_file};

pub const CONFIG_VERSION: u32 = 1;
const BPS_PER_MBPS: u64 = 1_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    version: u32,
    server: SocketAddrV4,
    server_public_key: String,
    private_key_file: PathBuf,
    psk_file: PathBuf,
    #[serde(default = "default_label")]
    label: String,
    tunnel: TunnelSection,
    #[serde(default, rename = "path")]
    paths: Vec<PathSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TunnelSection {
    address: String,
    #[serde(default = "default_mtu")]
    mtu: u16,
    dns: Ipv4Addr,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PathSection {
    name: String,
    adapter: String,
    #[serde(default)]
    backup: bool,
    max_upload_mbps: Option<u32>,
}

fn default_label() -> String {
    "multilink-client".to_owned()
}

fn default_mtu() -> u16 {
    DEFAULT_INNER_MTU
}

/// The tunnel network of this client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tunnel {
    /// Fixed address. The server configuration gives it to our public key.
    pub address: Ipv4Addr,
    pub prefix_len: u8,
    /// Largest MTU. Smaller networks lower it while they are in use.
    pub mtu: u16,
    /// The only DNS server while connected, reached through the tunnel. The
    /// client never replaces it by another one.
    pub dns: Ipv4Addr,
}

/// One network that carries the tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSettings {
    pub name: String,
    /// Windows name or LUID of the adapter.
    pub adapter: String,
    pub backup: bool,
    pub max_upload_bps: u64,
}

/// A valid configuration without the secrets. It has no debug output: a file
/// name could be a key that somebody pasted there.
#[derive(Clone)]
pub struct Config {
    pub server: SocketAddrV4,
    server_key: PublicKey,
    private_key_file: PathBuf,
    psk_file: PathBuf,
    label: String,
    tunnel: Tunnel,
    paths: Vec<PathSettings>,
}

/// Validated settings, including the secrets.
#[derive(Debug, Clone)]
pub struct Settings {
    pub server: SocketAddrV4,
    pub tunnel: Tunnel,
    /// The position is the path ID.
    pub paths: Vec<PathSettings>,
    identity: InitiatorConfig,
    label: String,
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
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
        let server_address = *file.server.ip();
        if server_address.is_unspecified()
            || server_address.is_multicast()
            || server_address.is_broadcast()
            || file.server.port() == 0
        {
            bail!("'{}' cannot be the address of a server", file.server);
        }
        if file.server.port() == 53 {
            // The filters that keep DNS inside the tunnel would block it.
            bail!("the server cannot use port 53, which is only for DNS");
        }
        let key = decode_key(&file.server_public_key).context("server_public_key")?;
        let tunnel = parse_tunnel(&file.tunnel, server_address)?;
        Ok(Self {
            server: file.server,
            server_key: PublicKey::from_bytes(*key),
            private_key_file: file.private_key_file,
            psk_file: file.psk_file,
            label: file.label,
            tunnel,
            paths: parse_paths(file.paths)?,
        })
    }

    pub fn with_keys(self, private_key: PrivateKey, psk: Psk) -> Result<Settings> {
        let pair = StaticKeypair::from_private(private_key)?;
        if pair.public == self.server_key {
            bail!("server_public_key is the public key of this client");
        }
        let settings = Settings {
            server: self.server,
            tunnel: self.tunnel,
            paths: self.paths,
            identity: InitiatorConfig::new(&pair, self.server_key, psk),
            label: self.label,
        };
        settings.engine()?;
        Ok(settings)
    }
}

impl Settings {
    /// Read a configuration file and the key files it names. Relative paths
    /// start at the folder of the configuration file.
    pub fn load(path: &Path) -> Result<Self> {
        let shown = path.display();
        let text = fs::read_to_string(path)
            .with_context(|| format!("cannot read configuration '{shown}'"))?;
        let folder = path.parent().unwrap_or(Path::new("."));
        let load = || Self::read(&text, |file| read_file(&folder.join(file)));
        load().with_context(|| format!("invalid configuration '{shown}'"))
    }

    /// Use the text of a configuration file. `file` returns the content of a
    /// key file that it names. Its errors must not contain this name: somebody
    /// could have written the key itself there.
    pub fn read(text: &str, mut file: impl FnMut(&Path) -> Result<Vec<u8>>) -> Result<Self> {
        let config = Config::parse(text)?;
        let mut secret = |name, kind| open_secret(&file(name)?, kind);
        let key =
            secret(&config.private_key_file, Secret::PrivateKey).context("private_key_file")?;
        let psk = secret(&config.psk_file, Secret::Psk).context("psk_file")?;
        config.with_keys(PrivateKey::from_bytes(*key), Psk::from_bytes(*psk))
    }

    /// Our public key, which the server configuration has to list.
    pub fn public_key(&self) -> PublicKey {
        self.identity.local_public_key
    }

    /// An engine without a session.
    pub(crate) fn engine(&self) -> Result<ClientEngine> {
        let paths = self.paths.iter().enumerate().map(|(index, path)| {
            let start = DEFAULT_SERVER_PATH_CAPACITY_BPS.min(path.max_upload_bps);
            let id = index as u8;
            let mut config =
                ClientPathConfig::new(id, path.max_upload_bps, DEFAULT_SERVER_PATH_RTT_US)
                    .starting_at(start)
                    .as_backup(path.backup);
            config.mtu = self.tunnel.mtu;
            config.label.clone_from(&path.name);
            config
        });
        let config = ClientConfig::new(self.identity.clone(), self.label.clone(), paths.collect());
        Ok(ClientEngine::new(config)?)
    }
}

fn parse_tunnel(section: &TunnelSection, server: Ipv4Addr) -> Result<Tunnel> {
    let parsed = section
        .address
        .split_once('/')
        .and_then(|(address, prefix)| {
            let address: Ipv4Addr = address.parse().ok()?;
            let prefix: u8 = prefix.parse().ok()?;
            (8..=30).contains(&prefix).then_some((address, prefix))
        });
    let Some((address, prefix_len)) = parsed else {
        bail!("the tunnel address must look like 10.77.0.2/24");
    };
    let host_mask = u32::MAX >> prefix_len;
    let host = |ip: Ipv4Addr| ip.to_bits() & host_mask;
    let inside = |ip: Ipv4Addr| ip.to_bits() & !host_mask == address.to_bits() & !host_mask;
    let is_edge = |ip: Ipv4Addr| host(ip) == 0 || host(ip) == host_mask;
    if !is_unicast(address) || is_edge(address) {
        bail!("tunnel address {address}/{prefix_len} is not a host address");
    }
    if inside(server) {
        bail!("the server address {server} is inside the tunnel network, use its outer address");
    }
    if !(MIN_INNER_MTU..=DEFAULT_INNER_MTU).contains(&section.mtu) {
        bail!("tunnel mtu must be {MIN_INNER_MTU} to {DEFAULT_INNER_MTU}");
    }
    let dns = section.dns;
    if !is_unicast(dns) || (inside(dns) && is_edge(dns)) {
        bail!("dns {dns} is not the address of a DNS server");
    }
    if dns == address {
        bail!("dns {dns} is the address of this client");
    }
    if dns == server {
        // Packets to the server take the routes outside of the tunnel.
        bail!("dns {dns} is the outer server address, which is not reached through the tunnel");
    }
    Ok(Tunnel {
        address,
        prefix_len,
        mtu: section.mtu,
        dns,
    })
}

fn is_unicast(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && (1..224).contains(&ip.octets()[0])
}

fn parse_paths(sections: Vec<PathSection>) -> Result<Vec<PathSettings>> {
    if sections.is_empty() {
        bail!("no [[path]] is configured, so there is no network to use");
    }
    if sections.len() > MAX_PATHS {
        bail!("the protocol allows at most {MAX_PATHS} paths");
    }
    let mut names = HashSet::new();
    let mut adapters = HashSet::new();
    let mut paths = Vec::new();
    // A name could be a key by mistake, so errors only show the number.
    for (section, number) in sections.into_iter().zip(1..) {
        let readable = |text: &str| {
            !text.is_empty() && text.trim() == text && !text.chars().any(char::is_control)
        };
        let name = section.name;
        if !readable(&name) {
            bail!("path {number} needs a readable name");
        }
        if !names.insert(name.clone()) {
            bail!("path {number} has the same name as another path");
        }
        if !readable(&section.adapter) {
            bail!("path {number} needs the name or LUID of an adapter");
        }
        if !adapters.insert(section.adapter.to_lowercase()) {
            bail!("path {number} uses the same adapter as another path");
        }
        let max_upload_bps = match section.max_upload_mbps {
            None => DEFAULT_SERVER_PATH_MAX_CAPACITY_BPS,
            Some(0) => bail!("max_upload_mbps of path {number} must not be 0"),
            Some(mbps) => u64::from(mbps) * BPS_PER_MBPS,
        };
        paths.push(PathSettings {
            name,
            adapter: section.adapter,
            backup: section.backup,
            max_upload_bps,
        });
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid() -> String {
        include_str!("../client.example.toml")
            .replace("REPLACE_WITH_SERVER_PUBLIC_KEY", &"11".repeat(32))
    }

    fn settings(text: &str) -> Result<Settings> {
        Config::parse(text)?.with_keys(PrivateKey::from_bytes([3; 32]), Psk::from_bytes([4; 32]))
    }

    #[test]
    fn the_example_file_is_valid() {
        let settings = settings(&valid()).unwrap();
        assert_eq!(settings.server.to_string(), "203.0.113.10:51820");
        assert_eq!(settings.tunnel.address, Ipv4Addr::new(10, 77, 0, 2));
        assert_eq!(settings.tunnel.prefix_len, 24);
        assert_eq!(settings.tunnel.dns, Ipv4Addr::new(9, 9, 9, 9));
        assert_eq!(settings.paths.len(), 2);
        assert_eq!(settings.paths[0].max_upload_bps, 1_000_000_000);
        assert!(settings.paths[1].backup);
        assert_eq!(settings.paths[1].max_upload_bps, 40_000_000);
    }

    #[test]
    fn mistakes_are_refused_with_a_reason() {
        let own_key = StaticKeypair::from_private(PrivateKey::from_bytes([3; 32])).unwrap();
        let own_key = multilink_proto::key_text::encode_key(own_key.public.as_bytes());
        let key = "11".repeat(32);
        let long = "x".repeat(65);
        let cases = [
            ("version = 1", "version = 2", "version 2"),
            ("version = 1", "version = 1\npsk = \"x\"", "unknown"),
            ("203.0.113.10:51820", "vpn.example.com:51820", "line 10"),
            ("203.0.113.10:51820", "0.0.0.0:51820", "address of a server"),
            (
                "203.0.113.10:51820",
                "203.0.113.10:0",
                "address of a server",
            ),
            ("203.0.113.10:51820", "10.77.0.1:51820", "outer address"),
            ("203.0.113.10:51820", "203.0.113.10:53", "port 53"),
            (&key, "11", "server_public_key"),
            (&key, &own_key, "public key of this client"),
            ("10.77.0.2/24", "10.77.0.2", "must look like"),
            ("10.77.0.2/24", "10.77.0.0/24", "not a host"),
            ("10.77.0.2/24", "10.77.0.255/24", "not a host"),
            ("10.77.0.2/24", "127.0.0.2/24", "not a host"),
            ("mtu = 1400", "mtu = 1500", "mtu"),
            ("mtu = 1400", "mtu = 100", "mtu"),
            ("dns = \"9.9.9.9\"", "", "dns"),
            ("9.9.9.9", "dns.example.com", "IPv4 address"),
            ("9.9.9.9", "0.0.0.0", "DNS server"),
            ("9.9.9.9", "127.0.0.1", "DNS server"),
            ("9.9.9.9", "224.0.0.251", "DNS server"),
            ("9.9.9.9", "169.254.0.1", "DNS server"),
            ("9.9.9.9", "10.77.0.255", "DNS server"),
            ("9.9.9.9", "10.77.0.2", "address of this client"),
            ("9.9.9.9", "203.0.113.10", "through the tunnel"),
            ("\"Home Wi-Fi\"", "\"Phone 1\"", "same name"),
            ("\"Home Wi-Fi\"", "\"\"", "readable name"),
            ("\"Wi-Fi\"", "\"ethernet 3\"", "same adapter"),
            ("\"Wi-Fi\"", "\" \"", "name or LUID"),
            ("max_upload_mbps = 40", "max_upload_mbps = 0", "not be 0"),
            ("\"Phone 1\"", &format!("\"{long}\""), "label"),
        ];
        for (from, to, reason) in cases {
            let text = valid().replacen(from, to, 1);
            assert_ne!(text, valid(), "{from}");
            let error = format!("{:#}", settings(&text).unwrap_err());
            assert!(error.contains(reason), "'{error}' does not say '{reason}'");
        }
        let start = valid();
        let start = &start[..start.find("[[path]]").unwrap()];
        assert!(settings(start).is_err(), "no path");
        let path = |n: usize| format!("[[path]]\nname = \"{n}\"\nadapter = \"{n}\"\n");
        let with_paths = |count| start.to_owned() + &(0..count).map(path).collect::<String>();
        settings(&with_paths(MAX_PATHS)).unwrap();
        assert!(settings(&with_paths(MAX_PATHS + 1)).is_err());
    }

    #[test]
    fn an_error_never_repeats_a_secret_from_the_file() {
        let secret = "5e".repeat(32);
        for mistake in [format!("psk = \"{secret}\""), format!("psk = {secret}")] {
            let text = valid().replacen("version = 1", &format!("version = 1\n{mistake}"), 1);
            let error = format!("{:?}", settings(&text).unwrap_err());
            assert!(!error.contains(&secret), "{error}");
            assert!(error.contains("line 8"), "{error}");
        }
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
        let folder =
            std::env::temp_dir().join(format!("multilink-client-misplaced-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("client.toml");
        let mut shown = Vec::new();
        for key in ["5e".repeat(32), "a1b2c3d4".repeat(8), "12345678".repeat(8)] {
            for file in with_misplaced_key(&valid(), &key) {
                fs::write(&path, &file).unwrap();
                let error = format!("{:?}", Settings::load(&path).unwrap_err());
                if error.contains(&key[..8]) {
                    shown.push(error);
                }
            }
        }
        fs::remove_dir_all(&folder).unwrap();
        assert!(shown.is_empty(), "{}: {shown:#?}", shown.len());
    }

    #[test]
    fn debug_output_contains_no_secret() {
        let shown = format!("{:?}", settings(&valid()).unwrap());
        assert!(!shown.contains(&"03".repeat(32)) && !shown.contains("3, 3, 3"));
        assert!(!shown.contains(&"04".repeat(32)) && !shown.contains("4, 4, 4"));
    }

    #[cfg(windows)]
    #[test]
    fn the_key_files_next_to_the_configuration_are_used() {
        use crate::keys::write_secret;
        let folder =
            std::env::temp_dir().join(format!("multilink-client-config-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("client.toml");
        fs::write(&file, valid()).unwrap();
        let missing = format!("{:#}", Settings::load(&file).unwrap_err());
        let key = folder.join("client.key.dpapi");
        write_secret(&key, Secret::PrivateKey, &[3; 32]).unwrap();
        write_secret(&folder.join("psk.dpapi"), Secret::Psk, &[4; 32]).unwrap();
        let loaded = Settings::load(&file).map(|settings| settings.public_key());
        fs::remove_dir_all(&folder).unwrap();

        assert!(missing.contains("private_key_file"), "{missing}");
        let expected = StaticKeypair::from_private(PrivateKey::from_bytes([3; 32])).unwrap();
        assert_eq!(loaded.unwrap(), expected.public);
    }
}
