//! Yield background `GetWriteWatch` / `VirtualQuery` callers briefly when a
//! title write fault is waiting (`VICTORY_FAULT_FIRST=1`, off by default).
//!
//! On Wine/Proton, `GetWriteWatch`, `VirtualQuery`, and `VirtualProtect` all
//! contend on `virtual_mutex`. When a title thread is handling a write fault,
//! background watch queries yield for up to 200 us so the title fault does not
//! queue behind them.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

/// Number of title write faults currently in progress.
static FAULTS_WAITING: AtomicU32 = AtomicU32::new(0);

/// Maximum time a background caller yields to a waiting title fault.
const MAX_YIELD_US: u128 = 200;

/// Whether `VICTORY_FAULT_FIRST=1` is enabled (off by default).
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_FAULT_FIRST")
}

/// RAII guard that increments `FAULTS_WAITING` while a title fault is active.
pub(super) struct FaultGuard {
    active: bool,
}

/// Mark a title write fault as active on this thread.
pub(super) fn enter_fault(is_title: bool) -> FaultGuard {
    if is_title && on() {
        FAULTS_WAITING.fetch_add(1, Ordering::AcqRel);
        FaultGuard { active: true }
    } else {
        FaultGuard { active: false }
    }
}

impl Drop for FaultGuard {
    fn drop(&mut self) {
        if self.active {
            FAULTS_WAITING.fetch_sub(1, Ordering::Release);
        }
    }
}

/// Yield briefly (<=200 us) if a title write fault is currently waiting.
pub(super) fn yield_to_fault() {
    if !on() || FAULTS_WAITING.load(Ordering::Acquire) == 0 {
        return;
    }
    let start = Instant::now();
    while FAULTS_WAITING.load(Ordering::Acquire) > 0 && start.elapsed().as_micros() < MAX_YIELD_US {
        std::thread::yield_now();
    }
}

#[cfg(test)]
mod tests {
    use super::{FAULTS_WAITING, Ordering};

    #[test]
    fn counter_starts_at_zero() {
        assert_eq!(FAULTS_WAITING.load(Ordering::Acquire), 0);
    }
}
