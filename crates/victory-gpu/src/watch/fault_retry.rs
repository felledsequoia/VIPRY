//! Skip `VirtualQuery` (`writable()`) on the first two guard-fault repeats of
//! the same `(rip, addr)` on a thread (`VICTORY_FAULT_RETRY=1`, off by default).
//!
//! When a thread faults on a block whose `PROTECTED` bit is already clear,
//! another thread almost always opened the page concurrently. Calling
//! `VirtualQuery` to confirm writability acquires Wine's `virtual_mutex`.
//! Instead, return `EXCEPTION_CONTINUE_EXECUTION` and let the CPU retry; only
//! fall back to `VirtualQuery` on the 3rd repeat of the same `(rip, addr)` on
//! that thread.

use std::cell::Cell;

thread_local! {
    /// Last `(rip, addr, repeat_count)` seen by `should_retry` on this thread.
    static LAST: Cell<(usize, usize, u8)> = const { Cell::new((0, 0, 0)) };
}

/// Whether `VICTORY_FAULT_RETRY=1` is enabled (off by default).
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_FAULT_RETRY")
}

/// Returns `true` if the caller should skip `VirtualQuery` and retry the
/// instruction directly, or `false` if this is the 3rd+ repeat of `(rip, addr)`
/// on this thread and `VirtualQuery` must be called.
pub(super) fn should_retry(rip: usize, addr: usize) -> bool {
    if !on() {
        return false;
    }
    record_retry(rip, addr)
}

/// Pure per-thread repeat tracker, split out for unit testing.
fn record_retry(rip: usize, addr: usize) -> bool {
    LAST.with(|cell| {
        let (last_rip, last_addr, count) = cell.get();
        let next = if last_rip == rip && last_addr == addr {
            count.saturating_add(1)
        } else {
            1
        };
        cell.set((rip, addr, next));
        next < 3
    })
}

/// Clear the per-thread repeat tracker after a fault is handled.
pub(super) fn clear() {
    LAST.with(|cell| cell.set((0, 0, 0)));
}

#[cfg(test)]
mod tests {
    use super::{clear, record_retry};

    #[test]
    fn retries_twice_then_queries() {
        clear();
        assert!(record_retry(0x1000, 0x2000));
        assert!(record_retry(0x1000, 0x2000));
        assert!(!record_retry(0x1000, 0x2000));
        assert!(!record_retry(0x1000, 0x2000));
        // A different address resets the counter.
        assert!(record_retry(0x1000, 0x3000));
        // A different rip resets the counter.
        assert!(record_retry(0x1004, 0x3000));
        clear();
    }
}
