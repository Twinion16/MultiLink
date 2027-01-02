#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::reorder::{ReorderBuffer, ReorderConfig};

fuzz_target!(|data: &[u8]| {
    let config = ReorderConfig::new(5_000, 16, 1024).unwrap();
    let mut buf = ReorderBuffer::new(config).unwrap();
    let mut now = 0u64;

    for (i, &byte) in data.iter().enumerate() {
        let seq = (i as u64) * 2 + (byte as u64 % 3);
        let len = (byte % 10) as usize + 1;
        let payload = vec![byte; len];
        let _ = buf.push_data(seq, payload, now);
        now = now.saturating_add(100);
        if i % 7 == 0 {
            let _ = buf.poll(now);
        }
    }
    let _ = buf.poll(now + 10_000);
});
