//! Sliding replay window with tentative check and post-AEAD commit.
//!
//! The window covers the `REPLAY_WINDOW_BITS` most recent sequence numbers,
//! inclusive of `max_seq`:
//! `(max_seq - REPLAY_WINDOW_BITS, max_seq]` once initialized. Sequence numbers older than
//! that are rejected as too old. A packet is tentatively checked before
//! decryption; callers commit only after successful AEAD authentication.

use crate::REPLAY_WINDOW_BITS;

const WORDS: usize = REPLAY_WINDOW_BITS / 64;

/// Result of a replay-window check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayDecision {
    /// The sequence is fresh and may be decrypted.
    Accept,
    /// The sequence is already present in the window.
    Duplicate,
    /// The sequence is older than the window.
    TooOld,
}

/// Sliding replay window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayWindow {
    initialized: bool,
    max_seq: u64,
    bits: [u64; WORDS],
}

impl Default for ReplayWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl ReplayWindow {
    /// Create an empty window.
    pub fn new() -> Self {
        Self {
            initialized: false,
            max_seq: 0,
            bits: [0; WORDS],
        }
    }

    /// Number of sequence numbers covered by the window.
    pub const fn width(&self) -> usize {
        REPLAY_WINDOW_BITS
    }

    /// Highest committed sequence number, if any.
    pub fn max_seq(&self) -> Option<u64> {
        self.initialized.then_some(self.max_seq)
    }

    /// Whether no sequence has been committed yet.
    pub fn is_empty(&self) -> bool {
        !self.initialized
    }

    /// Tentatively check a sequence without modifying the window.
    pub fn check(&self, seq: u64) -> ReplayDecision {
        if !self.initialized || seq > self.max_seq {
            return ReplayDecision::Accept;
        }
        let age = self.max_seq - seq;
        if age >= REPLAY_WINDOW_BITS as u64 {
            return ReplayDecision::TooOld;
        }
        let word = (age / 64) as usize;
        let bit = (age % 64) as u32;
        if (self.bits[word] >> bit) & 1 == 0 {
            ReplayDecision::Accept
        } else {
            ReplayDecision::Duplicate
        }
    }

    /// Commit a previously accepted sequence after AEAD success.
    ///
    /// Returns `false` and leaves the window unchanged if the sequence is not
    /// acceptable.
    pub fn commit(&mut self, seq: u64) -> bool {
        match self.check(seq) {
            ReplayDecision::Accept => {
                self.apply_accepted(seq);
                true
            }
            ReplayDecision::Duplicate | ReplayDecision::TooOld => false,
        }
    }

    /// Atomically check and commit. Useful for tests and non-crypto callers;
    /// transport code must use [`check`](Self::check) before decryption and
    /// [`commit`](Self::commit) only after AEAD succeeds.
    pub fn accept(&mut self, seq: u64) -> ReplayDecision {
        match self.check(seq) {
            ReplayDecision::Accept => {
                self.apply_accepted(seq);
                ReplayDecision::Accept
            }
            other => other,
        }
    }

    fn apply_accepted(&mut self, seq: u64) {
        if !self.initialized {
            self.initialized = true;
            self.max_seq = seq;
            self.bits = [0; WORDS];
        } else if seq > self.max_seq {
            let delta = seq - self.max_seq;
            self.shift_left(delta);
            self.max_seq = seq;
        }
        let age = self.max_seq - seq;
        let word = (age / 64) as usize;
        let bit = (age % 64) as u32;
        self.bits[word] |= 1u64 << bit;
    }

    /// Shift bit positions toward larger age (left in our bit numbering).
    fn shift_left(&mut self, delta: u64) {
        if delta >= REPLAY_WINDOW_BITS as u64 {
            self.bits = [0; WORDS];
            return;
        }
        let delta = delta as usize;
        let word_shift = delta / 64;
        let bit_shift = (delta % 64) as u32;
        for word_index in (0..WORDS).rev() {
            let mut value = 0u64;
            if word_index >= word_shift {
                let source = word_index - word_shift;
                value = self.bits[source] << bit_shift;
                if bit_shift > 0 && source > 0 {
                    value |= self.bits[source - 1] >> (64 - bit_shift);
                }
            }
            self.bits[word_index] = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: u64 = REPLAY_WINDOW_BITS as u64;

    #[test]
    fn empty_window_accepts_any_first_sequence() {
        for seq in [0u64, 1, 42, u64::MAX] {
            let mut window = ReplayWindow::new();
            assert_eq!(window.check(seq), ReplayDecision::Accept);
            assert!(window.commit(seq));
            assert_eq!(window.check(seq), ReplayDecision::Duplicate);
            assert_eq!(window.max_seq(), Some(seq));
        }
    }

    #[test]
    fn boundary_sequences_around_the_window() {
        let mut window = ReplayWindow::new();
        assert_eq!(window.accept(0), ReplayDecision::Accept);
        assert_eq!(window.accept(1), ReplayDecision::Accept);
        assert_eq!(window.accept(WIDTH - 1), ReplayDecision::Accept);
        assert_eq!(window.accept(WIDTH), ReplayDecision::Accept);
        assert_eq!(window.accept(WIDTH + 1), ReplayDecision::Accept);
        assert_eq!(window.max_seq(), Some(WIDTH + 1));

        // Window is [2, WIDTH + 1]. Seq 2 is still valid, seq 1 too old.
        assert_eq!(window.check(2), ReplayDecision::Accept);
        assert_eq!(window.accept(2), ReplayDecision::Accept);
        assert_eq!(window.check(1), ReplayDecision::TooOld);
        assert_eq!(window.accept(1), ReplayDecision::TooOld);
        assert_eq!(window.check(0), ReplayDecision::TooOld);

        // Existing entries are duplicates, while never-received seq 3 is
        // still fresh inside the window, then becomes a duplicate.
        for seq in [2, WIDTH - 1, WIDTH, WIDTH + 1] {
            assert_eq!(window.check(seq), ReplayDecision::Duplicate);
        }
        assert_eq!(window.accept(3), ReplayDecision::Accept);
        assert_eq!(window.check(3), ReplayDecision::Duplicate);
        for seq in 4..WIDTH - 1 {
            assert_eq!(window.check(seq), ReplayDecision::Accept);
        }
    }

    #[test]
    fn last_age_inside_and_first_age_outside() {
        let mut window = ReplayWindow::new();
        assert_eq!(window.accept(10_000), ReplayDecision::Accept);
        assert_eq!(window.check(10_000 - (WIDTH - 1)), ReplayDecision::Accept);
        assert_eq!(window.check(10_000 - WIDTH), ReplayDecision::TooOld);
        assert_eq!(window.check(10_000 - (WIDTH + 1)), ReplayDecision::TooOld);
        assert_eq!(window.accept(10_000 - (WIDTH - 1)), ReplayDecision::Accept);
        assert_eq!(
            window.accept(10_000 - (WIDTH - 1)),
            ReplayDecision::Duplicate
        );
    }

    #[test]
    fn large_forward_jump_clears_old_window() {
        let mut window = ReplayWindow::new();
        assert_eq!(window.accept(7), ReplayDecision::Accept);
        assert_eq!(window.accept(7 + 5000), ReplayDecision::Accept);
        assert_eq!(window.check(7), ReplayDecision::TooOld);
        assert_eq!(window.check(7 + 5000), ReplayDecision::Duplicate);
        assert_eq!(window.max_seq(), Some(5007));
    }

    #[test]
    fn shift_preserves_neighboring_bits_across_words() {
        let mut window = ReplayWindow::new();
        assert_eq!(window.accept(1023), ReplayDecision::Accept);
        assert_eq!(window.accept(0), ReplayDecision::Accept);
        // Shift by 63 across the 64-bit word boundary.
        assert_eq!(window.accept(1023 + WIDTH - 14), ReplayDecision::Accept);
        // 1023 is still inside, 0 is not.
        assert_eq!(window.check(1023), ReplayDecision::Duplicate);
        assert_eq!(window.check(0), ReplayDecision::TooOld);
    }

    #[test]
    fn commit_only_advances_on_accept() {
        let mut window = ReplayWindow::new();
        assert_eq!(window.check(100), ReplayDecision::Accept);
        // Simulate failed AEAD: no commit.
        assert_eq!(window.max_seq(), None);
        assert!(window.commit(100));
        assert!(!window.commit(100));
        assert_eq!(window.max_seq(), Some(100));
        // A fresh in-window old sequence can commit; one beyond the window
        // age cannot.
        assert!(window.commit(5));
        assert_eq!(window.max_seq(), Some(100));
        assert!(window.commit(1000 + WIDTH));
        assert!(!window.commit(900));
        assert_eq!(window.max_seq(), Some(1000 + WIDTH));
    }

    #[test]
    fn sequence_tracks_out_of_order_delivery() {
        let mut window = ReplayWindow::new();
        for seq in [50u64, 60, 55, 70, 51] {
            assert_eq!(window.accept(seq), ReplayDecision::Accept);
        }
        for seq in [50u64, 60, 55, 70, 51] {
            assert_eq!(window.accept(seq), ReplayDecision::Duplicate);
        }
    }
}
