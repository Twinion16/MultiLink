//! Property-based tests for configuration parsing (TEST_STRATEGY.md §5).
//!
//! Uses the same bounded, deterministic default configuration as the protocol
//! property tests; `PROPTEST_CASES` and `PROPTEST_RNG_SEED` can override it.

use multilink_core::{AdapterClass, Config, parse_override, selector_matches};
use proptest::collection::{btree_map, vec as prop_vec};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const DEFAULT_SEED: u64 = 0x4D75_6C74_694C_696E;
const DEFAULT_CASES: u32 = 64;

fn test_config() -> ProptestConfig {
    let mut cfg = ProptestConfig::default();
    if matches!(cfg.rng_seed, RngSeed::Random) {
        cfg.rng_seed = RngSeed::Fixed(DEFAULT_SEED);
    }
    if std::env::var_os("PROPTEST_CASES").is_none() {
        cfg.cases = DEFAULT_CASES;
    }
    // Keep test runs from writing regression files into the working tree;
    // failures still print the seed and minimal failing input.
    cfg.failure_persistence = None;
    cfg
}

fn adapter_class_strategy() -> impl Strategy<Value = AdapterClass> {
    prop_oneof![
        Just(AdapterClass::Wifi),
        Just(AdapterClass::Ethernet),
        Just(AdapterClass::UsbTether),
        Just(AdapterClass::Bluetooth),
        Just(AdapterClass::Virtual),
        Just(AdapterClass::Loopback),
        Just(AdapterClass::Tunnel),
        Just(AdapterClass::Other),
    ]
}

fn alnum_char_strategy() -> impl Strategy<Value = char> {
    prop_oneof![
        proptest::char::range('a', 'z'),
        proptest::char::range('A', 'Z'),
        proptest::char::range('0', '9'),
    ]
}

fn safe_selector_char_strategy() -> impl Strategy<Value = char> {
    prop_oneof![
        alnum_char_strategy(),
        Just(' '),
        Just('_'),
        Just('-'),
        Just('.'),
    ]
}

// Valid selectors: 1..=16 ASCII chars, no leading/trailing whitespace, and no
// '=', '\\', '/' or control characters.
fn selector_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        alnum_char_strategy().prop_map(|c| c.to_string()),
        (
            alnum_char_strategy(),
            prop_vec(safe_selector_char_strategy(), 0..=14),
            alnum_char_strategy(),
        )
            .prop_map(|(first, middle, last)| {
                let mut chars = Vec::with_capacity(middle.len() + 2);
                chars.push(first);
                chars.extend(middle);
                chars.push(last);
                chars.into_iter().collect()
            }),
    ]
}

fn valid_config_strategy() -> impl Strategy<Value = Config> {
    btree_map(selector_strategy(), adapter_class_strategy(), 0..=6)
        .prop_map(|adapter_overrides| Config { adapter_overrides })
}

proptest! {
    #![proptest_config(test_config())]

    // PROP-CONFIG-001: valid configs round-trip; invalid configs never panic.

    #[test]
    fn prop_config_001_valid_configs_roundtrip(cfg in valid_config_strategy()) {
        let json = serde_json::to_string(&cfg).expect("serialize valid config");
        let parsed = Config::parse(&json).expect("parse serialized valid config");
        prop_assert_eq!(&parsed, &cfg);
        let reserialized = serde_json::to_string(&parsed).expect("reserialize parsed config");
        prop_assert_eq!(reserialized, json);

        for (selector, class) in &cfg.adapter_overrides {
            let canonical = format!("{selector}={}", class.as_str());
            let parsed_override = parse_override(&canonical).expect("canonical override parses");
            prop_assert_eq!(&parsed_override.selector, selector);
            prop_assert_eq!(parsed_override.class, *class);
        }
    }

    #[test]
    fn prop_config_001_arbitrary_text_never_panics(
        text in prop_vec(any::<char>(), 0..=48)
            .prop_map(|chars| chars.into_iter().collect::<String>()),
        if_index in any::<u32>(),
    ) {
        if let Ok(cfg) = Config::parse(&text) {
            cfg.validate().expect("accepted config validates");
            let json = serde_json::to_string(&cfg).expect("accepted config serializes");
            let reparsed = Config::parse(&json).expect("serialized accepted config reparses");
            prop_assert_eq!(&reparsed, &cfg);
        }
        if let Ok(parsed) = parse_override(&text) {
            prop_assert!(!parsed.selector.is_empty());
            prop_assert_eq!(parsed.selector.trim(), parsed.selector.as_str());
            let canonical = format!("{}={}", parsed.selector, parsed.class.as_str());
            let reparsed = parse_override(&canonical).expect("canonical override reparses");
            prop_assert_eq!(&reparsed, &parsed);
        }
        // Arbitrary selector/alias/LUID inputs must never panic either.
        let _matches = selector_matches(&text, &text, if_index, &text);
    }
}
