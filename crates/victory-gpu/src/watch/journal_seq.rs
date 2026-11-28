//! Global atomic journal sequence (`VICTORY_JOURNAL_SEQ=1`, off by default).
//!
//! Bumped whenever journal writes/notes or published clean bits change.
//! Each [`crate::shadow::Shadow`] keeps a [`Stamp`] recording the sequence at
//! which a range `[from, to)` was last verified clean in `nothing_new`. When
//! nothing in the journal changed since then, `nothing_new` answers with
//! atomic compares and skips both `copied.lock()` and the journal lock.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};

/// Global sequence counter; starts at 1 so 0 means "never stamped".
static SEQ: AtomicU64 = AtomicU64::new(1);

/// Whether `VICTORY_JOURNAL_SEQ=1` is enabled (off by default; AB-flippable).
#[cfg(windows)]
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_JOURNAL_SEQ")
}

#[cfg(not(windows))]
pub(crate) fn on() -> bool {
    false
}

/// Current journal sequence.
#[inline]
pub(crate) fn current() -> u64 {
    SEQ.load(Ordering::Acquire)
}

/// Advance the global journal sequence after a journal write/note or
/// clean-bit invalidation.
#[inline]
pub(crate) fn bump() {
    SEQ.fetch_add(1, Ordering::Release);
}

/// Per-copy lock-free stamp of the last range verified clean by `nothing_new`.
///
/// `seq` stores `global_seq << 1`, with bit 0 acting as a non-blocking
/// writer-in-progress flag so concurrent readers never see a torn `(from, to)`.
pub(crate) struct Stamp {
    seq: AtomicU64,
    from: AtomicUsize,
    to: AtomicUsize,
}

impl Default for Stamp {
    fn default() -> Self {
        Self::new()
    }
}

impl Stamp {
    pub(crate) const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            from: AtomicUsize::new(0),
            to: AtomicUsize::new(0),
        }
    }

    /// Returns `true` if `[from, to)` is covered by a clean verification at
    /// `cur` (the current global journal sequence).
    #[inline]
    pub(crate) fn is_clean(&self, cur: u64, from: usize, to: usize) -> bool {
        let want = cur << 1;
        if self.seq.load(Ordering::Acquire) != want {
            return false;
        }
        let cf = self.from.load(Ordering::Relaxed);
        let ct = self.to.load(Ordering::Relaxed);
        fence(Ordering::Acquire);
        self.seq.load(Ordering::Relaxed) == want && cf <= from && to <= ct
    }

    /// Records that `[from, to)` was verified clean at `seq`.
    /// Contended writers simply skip updating rather than spinning.
    #[inline]
    pub(crate) fn record(&self, seq: u64, from: usize, to: usize) {
        let old = self.seq.load(Ordering::Relaxed);
        if old & 1 != 0 {
            return;
        }
        if self.seq.compare_exchange(old, old | 1, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return;
        }
        self.from.store(from, Ordering::Relaxed);
        self.to.store(to, Ordering::Relaxed);
        self.seq.store(seq << 1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_hits_until_bumped_and_checks_range() {
        let s = Stamp::new();
        let seq = current();
        assert!(!s.is_clean(seq, 0x1000, 0x2000));
        s.record(seq, 0x1000, 0x4000);
        assert!(s.is_clean(seq, 0x1000, 0x4000));
        assert!(s.is_clean(seq, 0x2000, 0x3000));
        assert!(!s.is_clean(seq, 0x0800, 0x2000));
        assert!(!s.is_clean(seq, 0x2000, 0x5000));
        bump();
        let next = current();
        assert_ne!(seq, next);
        assert!(!s.is_clean(next, 0x1000, 0x4000));
    }
}
