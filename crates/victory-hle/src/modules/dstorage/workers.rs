//! Worker count and priority for the DirectStorage pool
//! (`VICTORY_DSTORAGE_WORKERS=<n>`, `VICTORY_DSTORAGE_PRIORITY=<-2..2>`;
//! both unset: as before).
//!
//! Reimplemented from `Kemerd/VIctory-NVIDIA-RT` commit `2be0a9f68`
//! (GPL-3.0-or-later). While a scene streams in, every worker unpacks at
//! once. Fewer workers leave processors to the threads the frame waits for;
//! a priority below normal makes the workers take the processors those
//! threads do not want. The source commit measured 9.5 ms per frame of
//! frame-chain threads standing woken but not running in a crowded scene.
//! On Wine the priority below normal may not take effect; the count always
//! does.

use std::sync::OnceLock;

/// Worker settings, read once.
#[derive(Clone, Copy)]
pub(crate) struct Settings {
    pub(crate) count: usize,
    pub(crate) priority: i32,
}

fn number(name: &str) -> Option<i32> {
    std::env::var(name).ok()?.trim().parse().ok()
}

fn count_of(value: Option<i32>, fallback: usize) -> usize {
    match value {
        Some(n) if n > 0 => n as usize,
        _ => fallback,
    }
}

fn priority_of(value: Option<i32>) -> i32 {
    value.map_or(0, |p| p.clamp(-2, 2))
}

pub(crate) fn settings() -> Settings {
    static SETTINGS: OnceLock<Settings> = OnceLock::new();
    *SETTINGS.get_or_init(|| {
        let fallback = std::thread::available_parallelism().map_or(4, |n| n.get());
        Settings {
            count: count_of(number("VICTORY_DSTORAGE_WORKERS"), fallback),
            priority: priority_of(number("VICTORY_DSTORAGE_PRIORITY")),
        }
    })
}

/// Set the calling worker's priority. No call with the switches unset: the
/// threads are left at the priority they had before.
pub(crate) fn apply_priority(priority: i32) {
    #[cfg(windows)]
    if priority != 0 {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        // SAFETY: this thread's own priority.
        unsafe {
            SetThreadPriority(GetCurrentThread(), priority);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_positive_worker_count_is_used() {
        assert_eq!(count_of(Some(4), 16), 4);
        assert_eq!(count_of(Some(0), 16), 16);
        assert_eq!(count_of(Some(-1), 16), 16);
        assert_eq!(count_of(None, 16), 16);
    }

    #[test]
    fn priority_is_bounded_and_unset_means_normal() {
        assert_eq!(priority_of(None), 0);
        assert_eq!(priority_of(Some(-1)), -1);
        assert_eq!(priority_of(Some(-9)), -2);
        assert_eq!(priority_of(Some(9)), 2);
    }
}
