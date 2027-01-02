#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::{Body, InnerType};

fuzz_target!(|data: &[u8]| {
    let Some((&tag, payload)) = data.split_first() else {
        return;
    };
    let Ok(kind) = InnerType::from_u8(tag) else {
        return;
    };
    if kind != InnerType::Data {
        let _ = Body::decode_payload(kind, payload);
    }
});
