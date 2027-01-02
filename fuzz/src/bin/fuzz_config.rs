#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_client::config::Config;

fuzz_target!(|data: &str| {
    // Parse only. Never open paths, load credentials or inspect adapters.
    let _ = Config::parse(data);
});
