//! The structure builder's prefix sums on hosts of 32-lane waves (`VICTORY_BVH_SCANS=1`,
//! off by default). From fxceless 1170216fd and 1320dfd74 (GPL-3.0).
//!
//! - A first-lane read that is alike in every lane the console runs takes the first lane
//!   among the threads inside a DispatchX count: threads past it skipped the reads the
//!   value is made of and hold another one ([`Lower::bvh_scan_guard`]).
//!
use super::*;

/// Whether `VICTORY_BVH_SCANS=1`.
pub(super) fn bvh_scans() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_BVH_SCANS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_BVH_SCANS").is_some_and(|v| v == "1"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`bvh_scans`], for its thread only.
    pub(crate) static TEST_BVH_SCANS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// The EXEC condition of a first-lane read of a value alike in every lane the console
    /// runs (`alike` on two host waves that exchange), narrowed to the threads inside the
    /// DispatchX count when the program keeps the ones past it (`partial_active`).
    pub(super) fn bvh_scan_guard(&mut self, guard: Option<V>, alike: bool) -> Option<V> {
        match self.partial_active {
            Some(on) if bvh_scans() && alike => {
                Some(guard.map_or(on, |g| self.s.m.bin(self.cur, Bin::And, g, on)))
            }
            _ => guard,
        }
    }
}
