//! Idle host lists nobody took for a while are destroyed, with their command
//! allocators: `VICTORY_LIST_POOL_IDLE_S=<seconds>`, or with
//! `VICTORY_ALLOCATOR_TRIM=1` its age (`crate::host::allocator_trim`); neither:
//! never (off by default).
//!
//! Ported from neverresetbr/ICONIC-GDK-NVIDIA ebf709a5a
//! (`crates/victory-gpu/src/list.rs`, `idle_trim`, `stale`; GPL-3.0; from the
//! VIctory team's memory stack 57fb136), reimplemented in a module of its own.
//!
//! The pool is last in, first out, so the oldest entries (the front) are the
//! surplus of a spike, and an allocator keeps the memory of the biggest
//! recording it ever held.

use std::sync::atomic::{AtomicU64, Ordering};

/// Idle lists destroyed since the start.
static TRIMMED: AtomicU64 = AtomicU64::new(0);

/// How many were destroyed, for the frame-rate line.
pub(crate) fn trimmed() -> u64 {
    TRIMMED.load(Ordering::Relaxed)
}

/// The age in seconds past which an idle list goes, if asked for.
pub(super) fn seconds() -> Option<u64> {
    static S: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        std::env::var("VICTORY_LIST_POOL_IDLE_S")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .filter(|&s| s > 0)
            .or_else(crate::host::allocator_trim::seconds)
    })
}

/// How many of the first of `pushed_at` (oldest first) are older than
/// `max_age` at `now`.
pub(super) fn stale(pushed_at: impl Iterator<Item = u64>, now: u64, max_age: u64) -> usize {
    pushed_at.take_while(|&t| now.saturating_sub(t) > max_age).count()
}

/// Counts `n` more destroyed.
pub(super) fn counted(n: usize) {
    TRIMMED.fetch_add(n as u64, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::stale;

    #[test]
    fn only_the_oldest_idle_lists_are_stale() {
        assert_eq!(stale([10, 20, 900, 950].into_iter(), 1000, 500), 2);
        assert_eq!(stale([900].into_iter(), 1000, 500), 0);
        assert_eq!(stale([10, 900, 20].into_iter(), 1000, 500), 1, "stops at the first young one");
        assert_eq!(stale(std::iter::empty(), 1000, 500), 0);
    }
}
