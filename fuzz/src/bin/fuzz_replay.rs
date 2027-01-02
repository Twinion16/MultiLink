#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::{ReplayDecision, ReplayWindow};

fuzz_target!(|data: &[u8]| {
    let mut window = ReplayWindow::new();
    for chunk in data.chunks(8).take(100) {
        let mut bytes = [0; 8];
        bytes[..chunk.len()].copy_from_slice(chunk);
        let seq = u64::from_le_bytes(bytes);
        if window.check(seq) == ReplayDecision::Accept {
            assert!(window.commit(seq));
            assert_eq!(window.accept(seq), ReplayDecision::Duplicate);
        }
    }
});
