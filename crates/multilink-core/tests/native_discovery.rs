use multilink_core::{AdapterClass, DiscoverySnapshot, InterfaceStatus, discover, discover_routes};

#[test]
fn native_discovery_returns_required_fields_and_roundtrips() {
    let snapshot = discover().expect("native discovery should succeed");
    assert_eq!(snapshot.os, "windows");
    assert!(snapshot.timestamp_utc.ends_with('Z'));
    assert!(
        snapshot
            .hostname
            .as_deref()
            .is_some_and(|name| !name.is_empty()),
        "native hostname should be populated"
    );
    assert!(!snapshot.adapters.is_empty());
    assert!(!snapshot.routes.is_empty());

    for adapter in &snapshot.adapters {
        assert!(!adapter.name.is_empty(), "adapter name missing");
        assert!(
            !adapter.description.is_empty(),
            "adapter description missing"
        );
        assert_ne!(adapter.if_index, 0);
        assert!(adapter.luid.starts_with("0x"));
        assert_eq!(adapter.luid.len(), 18);
        assert_ne!(adapter.luid, "0x0000000000000000");
        assert!(!adapter.adapter_type.is_empty());
        assert!(
            !adapter.classification.evidence.is_empty(),
            "classification evidence missing for {}",
            adapter.name
        );
        assert!(
            adapter
                .classification
                .evidence
                .iter()
                .any(|e| e.kind == "if_type")
        );
        assert!(
            adapter
                .classification
                .evidence
                .iter()
                .any(|e| e.kind == "media")
        );
    }

    assert!(
        snapshot
            .adapters
            .iter()
            .any(|adapter| adapter.status == InterfaceStatus::Up)
    );
    assert!(snapshot.adapters.iter().any(|adapter| {
        adapter.classification.class == AdapterClass::Loopback
            && adapter.status == InterfaceStatus::Up
    }));
    assert!(
        snapshot
            .adapters
            .iter()
            .any(|adapter| adapter.link_speed_bps.is_some())
    );
    assert!(snapshot.adapters.iter().any(|adapter| {
        adapter.counters.rx_bytes.is_some() && adapter.counters.tx_bytes.is_some()
    }));
    assert!(snapshot.default_routes.iter().all(|route| {
        matches!(route.address_family.as_str(), "ipv4" | "ipv6")
            && route.interface_index != 0
            && !route.gateway.is_empty()
            && route.interface_metric.is_some()
    }));

    let encoded = serde_json::to_string(&snapshot).expect("snapshot serializes");
    let decoded: DiscoverySnapshot = serde_json::from_str(&encoded).expect("snapshot deserializes");
    assert_eq!(snapshot, decoded);
}

#[test]
fn native_route_enumeration_matches_default_routes() {
    let snapshot = discover().expect("native discovery should succeed");
    let routes = discover_routes().expect("native route enumeration should succeed");
    assert!(!routes.is_empty());
    assert!(routes.iter().any(|route| route.address_family == "ipv4"));
    assert!(routes.iter().any(|route| route.address_family == "ipv6"));
    assert!(routes.iter().all(|route| {
        route.destination_prefix.contains('/')
            && !route.next_hop.is_empty()
            && route.interface_index != 0
    }));

    for default_route in &snapshot.default_routes {
        assert!(
            routes.iter().any(|route| {
                route.address_family == default_route.address_family
                    && route.interface_index == default_route.interface_index
            }),
            "default route family/interface missing from route table"
        );
    }
}

#[test]
fn native_discovery_excludes_ndis_filter_pseudo_interfaces() {
    let snapshot = discover().expect("native discovery should succeed");
    let adapters = &snapshot.adapters;
    let loopback = adapters
        .iter()
        .find(|adapter| adapter.classification.class == AdapterClass::Loopback)
        .expect("loopback adapter should be present");
    assert_ne!(loopback.if_index, 0);

    // Filter-layer pseudo-interfaces exposed by GAA_FLAG_INCLUDE_ALL_INTERFACES
    // are NDIS filter modules, not adapters, and must be skipped.
    for adapter in adapters {
        assert!(
            !adapter.name.contains("QoS Packet Scheduler-0000"),
            "NDIS QoS filter pseudo-interface leaked into discovery: {}",
            adapter.name
        );
        assert!(
            !adapter
                .name
                .contains("WFP Native MAC Layer LightWeight Filter-0000"),
            "NDIS WFP filter pseudo-interface leaked into discovery: {}",
            adapter.name
        );
    }
}
