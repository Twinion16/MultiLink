//! These only fill structures. Nothing is given to Windows.
use super::*;
use crate::{
    filters,
    native::{ipv4, luid},
    plan::Value,
};
use std::ptr::null;

const IP: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 9);

#[test]
fn an_address_is_filled_in_completely() {
    let row = address_row(77, IP, 32);
    assert_eq!((luid(row.InterfaceLuid), row.InterfaceIndex), (77, 0));
    assert_eq!(ipv4(&row.Address).unwrap(), IP);
    assert_eq!(row.OnLinkPrefixLength, 32);
    assert_eq!(row.DadState, IpDadStatePreferred);
    assert_eq!(
        (row.ValidLifetime, row.PreferredLifetime),
        (u32::MAX, u32::MAX)
    );
    assert!(!row.SkipAsSource);
}

#[test]
fn a_route_is_filled_in_completely() {
    let gateway = Ipv4Addr::new(192, 0, 2, 1);
    let row = route_row(
        Route {
            interface: 77,
            destination: IP,
            prefix: 32,
            gateway,
        },
        5,
    );
    assert_eq!((luid(row.InterfaceLuid), row.InterfaceIndex), (77, 0));
    assert_eq!(ipv4(&row.DestinationPrefix.Prefix).unwrap(), IP);
    assert_eq!(row.DestinationPrefix.PrefixLength, 32);
    assert_eq!(ipv4(&row.NextHop).unwrap(), gateway);
    assert_eq!(row.Metric, 5);
    assert_eq!(
        (row.ValidLifetime, row.PreferredLifetime),
        (u32::MAX, u32::MAX)
    );
}

#[test]
fn dns_servers_are_a_list_that_windows_reads_back() {
    let list = [IP, Ipv4Addr::new(192, 0, 2, 53)];
    let text = |servers: &[Ipv4Addr]| {
        let units = dns_list(servers);
        assert_eq!(units.last(), Some(&0));
        crate::system::text(&units)
    };
    assert_eq!(text(&list), "203.0.113.9,192.0.2.53");
    assert_eq!(text(&[]), "");
    for servers in [&list[..], &[]] {
        let expected = match servers {
            [] => Value::Automatic,
            _ => Value::Servers(servers.to_vec()),
        };
        assert_eq!(crate::native::servers(&text(servers)).unwrap(), expected);
    }
}

/// Read back what Windows would be told, in the words of the rule.
fn condition_text(condition: &FWPM_FILTER_CONDITION0) -> String {
    let value = &condition.conditionValue;
    // SAFETY: the type decides which field is valid, and all pointers are to
    // variables of the test.
    unsafe {
        let is = |key: GUID, kind, matching| {
            crate::system::guid_value(&condition.fieldKey) == crate::system::guid_value(&key)
                && value.r#type == kind
                && condition.matchType == matching
        };
        if is(FWPM_CONDITION_FLAGS, FWP_UINT32, FWP_MATCH_FLAGS_ALL_SET) {
            assert_eq!(value.Anonymous.uint32, FWP_CONDITION_FLAG_IS_LOOPBACK);
            "Loopback".into()
        } else if is(
            FWPM_CONDITION_IP_LOCAL_INTERFACE,
            FWP_UINT64,
            FWP_MATCH_EQUAL,
        ) {
            assert_eq!(*value.Anonymous.uint64, 77);
            "OurAdapter".into()
        } else if is(FWPM_CONDITION_IP_PROTOCOL, FWP_UINT8, FWP_MATCH_EQUAL) {
            format!("Protocol({})", value.Anonymous.uint8)
        } else if is(FWPM_CONDITION_IP_REMOTE_PORT, FWP_UINT16, FWP_MATCH_EQUAL) {
            format!("RemotePort({})", value.Anonymous.uint16)
        } else if is(
            FWPM_CONDITION_IP_REMOTE_ADDRESS,
            FWP_V6_ADDR_MASK,
            FWP_MATCH_EQUAL,
        ) {
            let network = *value.Anonymous.v6AddrMask;
            format!(
                "RemoteNetwork({:?}, {})",
                network.addr, network.prefixLength
            )
        } else {
            panic!("unknown condition")
        }
    }
}

#[test]
fn windows_is_told_every_rule() {
    let guid = |guid: &GUID| crate::system::guid_value(guid);
    for dns in [false, true] {
        for rule in filters::rules(dns) {
            let mut adapter = 77;
            let mut network = FWP_V6_ADDR_AND_MASK::default();
            let mut conditions = conditions(&rule, &raw mut adapter, &raw mut network);
            let filter = filter(&rule, &mut conditions);
            let layer = match rule.ipv6 {
                true => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
                false => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            };
            assert_eq!(guid(&filter.layerKey), guid(&layer));
            assert_eq!(guid(&filter.subLayerKey), guid(&SUBLAYER));
            let (action, weight) = match rule.allow {
                true => (FWP_ACTION_PERMIT, 15),
                false => (FWP_ACTION_BLOCK, 0),
            };
            assert_eq!(filter.action.r#type, action);
            assert_eq!(filter.weight.r#type, FWP_UINT8);
            // SAFETY: the type above says that this field is valid.
            assert_eq!(unsafe { filter.weight.Anonymous.uint8 }, weight);
            // Neither permanent nor active while Windows starts.
            assert_eq!(filter.flags, 0);
            assert_ne!(filter.displayData.name.cast_const(), null());
            assert_eq!(filter.numFilterConditions as usize, rule.when.len());
            let expected = match rule.when.is_empty() {
                true => null(),
                false => conditions.as_ptr(),
            };
            assert_eq!(filter.filterCondition.cast_const(), expected);
            let told: Vec<_> = conditions.iter().map(condition_text).collect();
            let expected: Vec<_> = rule.when.iter().map(|one| format!("{one:?}")).collect();
            assert_eq!(told, expected);
        }
    }
}
