//! Atomic `fetch_add` work claim + short spin (75 us) for `land::Pool`
//! (`VICTORY_LAND_SPIN=1`, off by default).
//!
//! Replaces the per-item `Mutex<State>` lock and `Condvar::notify_all()` on
//! every batch with an atomic generation counter, atomic `next.fetch_add(1)`
//! work claiming, and a brief spin before helpers park on a condvar.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Instant;

use super::Work;

/// How long an idle helper spins before parking on the condvar.
const SPIN_US: u128 = 75;

/// Whether `VICTORY_LAND_SPIN=1` is enabled (off by default).
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_LAND_SPIN")
}

/// Lock-free work queue + short-spin parking for `Pool`.
pub(super) struct Fast {
    /// Even = idle, odd = batch active. Incremented on batch start and end.
    epoch: AtomicU64,
    next: AtomicUsize,
    count: AtomicUsize,
    active: AtomicUsize,
    panicked: AtomicBool,
    work: UnsafeCell<Option<Work>>,
    sleepers: AtomicUsize,
    sleep_lock: Mutex<()>,
    wake: Condvar,
    was_on: AtomicBool,
}

// SAFETY: `work` is written only by the `Pool::each` caller (serialized by
// `Pool::turn`) while `gen` is even and `active == 0`, and read by helpers
// only while `gen` is odd and they hold an `active` increment.
unsafe impl Sync for Fast {}

impl Fast {
    pub(super) fn new() -> Self {
        Self {
            epoch: AtomicU64::new(0),
            next: AtomicUsize::new(0),
            count: AtomicUsize::new(0),
            active: AtomicUsize::new(0),
            panicked: AtomicBool::new(false),
            work: UnsafeCell::new(None),
            sleepers: AtomicUsize::new(0),
            sleep_lock: Mutex::new(()),
            wake: Condvar::new(),
            was_on: AtomicBool::new(false),
        }
    }

    /// Returns `true` if spin mode just transitioned from off to on.
    pub(super) fn enter_spin_mode(&self) -> bool {
        !self.was_on.swap(true, Ordering::AcqRel)
    }

    /// Returns `true` if spin mode just transitioned from on to off.
    pub(super) fn leave_spin_mode(&self) -> bool {
        self.was_on.swap(false, Ordering::AcqRel)
    }

    /// Wake any helpers parked in `Fast` (used when `VICTORY_LAND_SPIN` is
    /// toggled off at runtime).
    pub(super) fn wake_sleepers(&self) {
        if self.sleepers.load(Ordering::Acquire) > 0 {
            let _g = self.sleep_lock.lock().unwrap_or_else(|e| e.into_inner());
            self.wake.notify_all();
        }
    }

    /// Run one batch of `count` items using atomic `fetch_add` claiming.
    pub(super) fn each(&self, count: usize, work: Work, f: &(dyn Fn(usize) + Sync)) {
        // SAFETY: `Pool::turn` serializes `each`, and `active == 0` here.
        unsafe { *self.work.get() = Some(work) };
        self.next.store(0, Ordering::Relaxed);
        self.count.store(count, Ordering::Relaxed);
        self.panicked.store(false, Ordering::Relaxed);
        // Publish batch (odd generation).
        self.epoch.fetch_add(1, Ordering::AcqRel);
        self.wake_sleepers();

        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            loop {
                let i = self.next.fetch_add(1, Ordering::Relaxed);
                if i >= count {
                    break;
                }
                f(i);
            }
        }));

        // Close batch (even generation) so no new helper can enter.
        self.epoch.fetch_add(1, Ordering::AcqRel);
        while self.active.load(Ordering::Acquire) > 0 {
            std::hint::spin_loop();
        }
        // SAFETY: `gen` is even and `active == 0`, so no helper reads `work`.
        unsafe { *self.work.get() = None };
        let panicked = self.panicked.load(Ordering::Acquire);
        if let Err(panic) = ran {
            std::panic::resume_unwind(panic);
        }
        assert!(!panicked, "a job of landing panicked");
    }

    /// Helper loop while `VICTORY_LAND_SPIN=1` is enabled. Returns when
    /// `on()` becomes `false` so the helper can return to the mutex path.
    pub(super) fn help(&self, priority: &mut crate::cores::Priority) {
        let mut last_gen = 0u64;
        while on() {
            if let Some(g) = self.try_claim_batch(last_gen, priority) {
                last_gen = g;
                continue;
            }
            if self.spin_for_batch(last_gen) {
                continue;
            }
            if !on() {
                break;
            }
            self.park(last_gen);
        }
    }

    fn try_claim_batch(&self, last_gen: u64, priority: &mut crate::cores::Priority) -> Option<u64> {
        let g = self.epoch.load(Ordering::Acquire);
        if g & 1 == 0 || g == last_gen {
            return None;
        }
        self.active.fetch_add(1, Ordering::AcqRel);
        if self.epoch.load(Ordering::Acquire) != g {
            self.active.fetch_sub(1, Ordering::Release);
            return None;
        }
        // SAFETY: `gen == g` (odd) and `active > 0`, so `each` cannot clear `work`.
        let work = unsafe { (*self.work.get()).unwrap() };
        let count = self.count.load(Ordering::Relaxed);
        loop {
            let i = self.next.fetch_add(1, Ordering::Relaxed);
            if i >= count {
                break;
            }
            let working = crate::timeline::span("a landing's job");
            // SAFETY: `active > 0` keeps `work` alive for this call.
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { (*work.0)(i) }));
            working.end();
            priority.keep();
            if ran.is_err() {
                self.panicked.store(true, Ordering::Release);
            }
        }
        self.active.fetch_sub(1, Ordering::Release);
        Some(g)
    }

    fn spin_for_batch(&self, last_gen: u64) -> bool {
        if crate::no_spin::on() {
            return false;
        }
        let start = Instant::now();
        while start.elapsed().as_micros() < SPIN_US {
            let g = self.epoch.load(Ordering::Acquire);
            if g & 1 == 1 && g != last_gen {
                return true;
            }
            if !on() {
                return false;
            }
            for _ in 0..32 {
                std::hint::spin_loop();
            }
        }
        false
    }

    fn park(&self, last_gen: u64) {
        self.sleepers.fetch_add(1, Ordering::AcqRel);
        let guard = self.sleep_lock.lock().unwrap_or_else(|e| e.into_inner());
        let g = self.epoch.load(Ordering::Acquire);
        if (g & 1 == 0 || g == last_gen) && on() {
            drop(self.wake.wait(guard).unwrap_or_else(|e| e.into_inner()));
        }
        self.sleepers.fetch_sub(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::Fast;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn single_thread_each_runs_all_items() {
        let fast = Fast::new();
        let sum = AtomicUsize::new(0);
        let f: &(dyn Fn(usize) + Sync) = &|i| {
            sum.fetch_add(i + 1, Ordering::Relaxed);
        };
        // SAFETY: `each` finishes before `f` is dropped.
        let work = super::Work(unsafe {
            std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync + 'static)>(f)
        });
        fast.each(10, work, f);
        assert_eq!(sum.load(Ordering::Relaxed), 55);
    }
}
