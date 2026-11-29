//! Keeps the refresh helpers awake through a submission
//! (`VICTORY_PASSES_HOT=<microseconds>`; 0, the default, off).
//!
//! Reimplemented from an external GPL-3.0 fork (commit `db418cc`). Taking the
//! guard at the start of preparing wakes the idle helpers once, and they stay
//! awake until preparing ends, so each of the submission's passes finds them
//! awake instead of waking them again for every pass.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use super::Workers;

/// How long an idle helper stays awake after the last job or hot mark.
fn us() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("VICTORY_PASSES_HOT")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0)
    })
}

/// A clock shared by the submit thread and the helpers.
pub(crate) fn now_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// The pure part of [`stay_awake`].
fn awake(hot: usize, since: u64, most: u64) -> bool {
    most != 0 && hot > 0 && since < most
}

/// Whether an idle helper is to stay awake now.
pub(crate) fn stay_awake(workers: &Workers) -> bool {
    !crate::no_spin::on()
        && awake(
            workers.hot.load(Ordering::Acquire),
            now_us().saturating_sub(workers.busy_at.load(Ordering::Relaxed)),
            us(),
        )
}

/// While held, the helpers of [`super::wide`] are kept awake.
pub(crate) struct Hot(bool);

/// Wakes the helpers and keeps them awake until the guard is dropped.
pub(crate) fn hot(workers: &Workers) -> Hot {
    let most = us();
    if most == 0 {
        return Hot(false);
    }
    workers.busy_at.store(now_us(), Ordering::Relaxed);
    if workers.hot.fetch_add(1, Ordering::AcqRel) == 0 {
        // Waking under the queue's lock means they see the first job.
        let _jobs = workers.jobs.lock().unwrap_or_else(|e| e.into_inner());
        workers.more.notify_all();
    }
    Hot(true)
}

impl Drop for Hot {
    fn drop(&mut self) {
        if self.0 {
            super::workers().hot.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::awake;

    #[test]
    fn helpers_stay_awake_only_while_hot_and_recent() {
        assert!(!awake(0, 0, 2000));
        assert!(!awake(1, 0, 0));
        assert!(!awake(1, 2001, 2000));
        assert!(awake(1, 1999, 2000));
    }
}
