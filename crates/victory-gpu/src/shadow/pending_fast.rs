//! Atomic `has_pending` mirror + thread-local scratch `Vec` for
//! `Shadow::update` (`VICTORY_PENDING_FAST=1`, off by default).
//!
//! Avoids allocating a `Vec` and taking `Shadow::pending.lock()` on the ~21.7k
//! refreshes/frame where no shader writes are pending, and reuses a
//! thread-local scratch buffer when shader writes are pending.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    static SCRATCH: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

/// Whether `VICTORY_PENDING_FAST=1` is enabled (off by default; AB-flippable).
#[cfg(windows)]
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_PENDING_FAST")
}

#[cfg(not(windows))]
pub(super) fn on() -> bool {
    false
}

/// Fast-path check: returns `true` if `has_pending` is false (no shader writes
/// pending) and `VICTORY_PENDING_FAST=1` is enabled, so the caller can skip
/// `pending.lock()`.
#[inline]
pub(super) fn none_pending(has_pending: &AtomicBool) -> bool {
    on() && !has_pending.load(Ordering::Acquire)
}

/// Collects ranges in `pending` overlapping `[from, to)` into a thread-local
/// scratch `Vec`, sorts them if non-empty, and passes the slice to `f`.
pub(super) fn with_busy<R>(
    pending: &Mutex<Vec<(usize, usize)>>,
    from: usize,
    to: usize,
    f: impl FnOnce(&[(usize, usize)]) -> R,
) -> R {
    SCRATCH.with(|cell| {
        if let Ok(mut buf) = cell.try_borrow_mut() {
            buf.clear();
            {
                let guard = pending.lock().unwrap_or_else(|e| e.into_inner());
                for &(a, e) in guard.iter() {
                    if a < to && e > from {
                        buf.push((a, e));
                    }
                }
            }
            if buf.len() > 1 {
                buf.sort_unstable();
            }
            let res = f(&buf);
            buf.clear();
            res
        } else {
            let mut buf: Vec<(usize, usize)> = pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .copied()
                .filter(|&(a, e)| a < to && e > from)
                .collect();
            if buf.len() > 1 {
                buf.sort_unstable();
            }
            f(&buf)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_busy_filters_and_sorts() {
        let m = Mutex::new(vec![(30, 40), (5, 15), (100, 110), (12, 25)]);
        let got = with_busy(&m, 10, 50, |s| s.to_vec());
        assert_eq!(got, vec![(5, 15), (12, 25), (30, 40)]);
        let empty = with_busy(&m, 200, 300, |s| s.to_vec());
        assert!(empty.is_empty());
    }
}
