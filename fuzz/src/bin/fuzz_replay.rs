#![no_main]
use libfuzzer_sys::fuzz_target;
use multilink_proto::replay::ReplayWindow;

fuzz_target!(|data: &[u8]| {
    let mut window = ReplayWindow::new();
    for i in 0..data.len().min(100) {
        let seq = u64::from_le_bytes([
            data[i],
            data.get(i + 1).unwrap_or(&0),
            data.get(i + 2).unwrap_or(&0),
            data.get(i + 3).unwrap_or(&0),
            data.get(i + 4).unwrap_or(&0),
            data.get(i + 5).unwrap_or(&0),
            data.get(i + 6).unwrap_or(&0),
            data.get(i + 7).unwrap_or(&0),
        ]);
        match window.check(seq) {
            multilink_proto::replay::ReplayDecision::Accept => {
                window.commit(seq);
            }
            _ => {},
        }
    }

    if !data.is_empty() {
        let seq = u64::from_le_bytes([
            data[0], data.get(1).unwrap_or(&0), data.get(2).unwrap_or(&0),
            data.get(3).unwrap_or(&0), data.get(4).unwrap_or(&0),
            data.get(5).unwrap_or(&0), data.get(6).unwrap_or(&0),
            data.get(7).unwrap_or(&0),
        ]);
        let decision = window.check(seq);
        let _ = window.accept(seq);
        let _ = decision;
    }
});