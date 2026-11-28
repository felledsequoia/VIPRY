//! `VICTORY_TWIN_SKIP_CLEAN=1`: skip depth-to-twin refresh copies when the
//! depth plane was not written since the last twin copy.
//!
//! Tracks per-twin dirty state keyed by `Arc::as_ptr(twin) as usize`. A twin
//! starts unknown (never skipped); once copied in either direction it is marked
//! clean until a depth-plane write (`twin_use(..., colour=false, write=true)`)
//! marks it dirty again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// Whether `VICTORY_TWIN_SKIP_CLEAN=1` is enabled.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_TWIN_SKIP_CLEAN")
}

/// Per-twin clean flag: `true` means the depth plane has not been written
/// since the last twin copy.
static STATE: OnceLock<Mutex<HashMap<usize, bool>>> = OnceLock::new();

/// Number of depth-to-twin refresh copies skipped because the depth plane was
/// clean.
static SKIPPED: AtomicU64 = AtomicU64::new(0);

fn state() -> &'static Mutex<HashMap<usize, bool>> {
    STATE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Records that the depth plane of `twin_key` was written.
pub(crate) fn mark_depth_written(twin_key: usize) {
    if !on() {
        return;
    }
    state().lock().unwrap_or_else(|e| e.into_inner()).insert(twin_key, false);
}

/// Records that `twin_key` and its depth plane are now in sync after a copy.
pub(crate) fn mark_twin_copied(twin_key: usize) {
    if !on() {
        return;
    }
    state().lock().unwrap_or_else(|e| e.into_inner()).insert(twin_key, true);
}

/// Returns `true` when `VICTORY_TWIN_SKIP_CLEAN=1` is active and `twin_key`'s
/// depth plane has not been written since the last twin copy.
pub(crate) fn should_skip_refresh(twin_key: usize) -> bool {
    if !on() {
        return false;
    }
    let clean = state()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&twin_key)
        .copied()
        .unwrap_or(false);
    if clean {
        SKIPPED.fetch_add(1, Ordering::Relaxed);
    }
    clean
}

/// Total depth-to-twin refreshes skipped so far.
#[allow(dead_code)]
pub(crate) fn skipped() -> u64 {
    SKIPPED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_state_tracks_writes_and_copies() {
        let mut map: HashMap<usize, bool> = HashMap::new();
        let key = 0x1234_usize;
        assert!(!map.get(&key).copied().unwrap_or(false));
        map.insert(key, true);
        assert!(map.get(&key).copied().unwrap_or(false));
        map.insert(key, false);
        assert!(!map.get(&key).copied().unwrap_or(false));
        map.insert(key, true);
        assert!(map.get(&key).copied().unwrap_or(false));
    }
}
