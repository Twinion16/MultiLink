//! Offline documentation-only topology. No device creation or discovery.
use multilink_windows::plan::{Config, DnsPolicy, Key, Path, Plan, Snapshot, Value};

fn main() -> std::io::Result<()> {
    let cfg = Config {
        client: [192, 0, 2, 13].into(),
        prefix: 24,
        adapter: 101,
        mtu: 1400,
        paths: vec![
            Path {
                interface: 20,
                gateway: [198, 51, 100, 1].into(),
            },
            Path {
                interface: 40,
                gateway: [203, 0, 113, 1].into(),
            },
        ],
        server: [203, 0, 113, 90].into(),
        dns: DnsPolicy::Tunnel([192, 0, 2, 1].into()),
        ipv6_consent: true,
    };
    let mut before = Snapshot::new();
    before.insert(Key::Dns(cfg.adapter), Value::Automatic);
    before.insert(Key::Mtu(cfg.adapter), Value::Mtu(1500));
    let plan =
        Plan::connect(&cfg, &before).map_err(|_| std::io::Error::other("invalid example"))?;
    plan.dry_run(std::io::stdout().lock())
}
