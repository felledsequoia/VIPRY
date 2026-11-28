//! Per-slot cooldown on repeat re-uploads (`VICTORY_TEXTURE_DELTA=1`; off by default).
//!
//! When `draw::heap_textures` finds a slot's memory changed after upload with
//! nothing to tell of it, the default `recheck_soon` path schedules the next
//! recheck 1 frame later. A slot repainted every frame then re-uploads every
//! frame. This module tracks consecutive repeat re-uploads per slot and backs
//! off the recheck interval (2, 4, 8, 16, 32 frames) while the slot stays hot,
//! resetting as soon as a recheck finds the slot unchanged.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub(crate) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(v) = crate::ab::pick("VICTORY_TEXTURE_DELTA") {
        return v;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TEXTURE_DELTA").is_some_and(|v| v == "1"))
}

#[derive(Clone, Copy)]
struct SlotState {
    streak: u8,
    last_frame: u64,
}

static STATE: Mutex<Option<HashMap<u32, SlotState>>> = Mutex::new(None);
static COOLED: AtomicU64 = AtomicU64::new(0);

/// Maximum frame gap between consecutive re-uploads to still count as a hot streak.
const HOT_WINDOW: u64 = 32;
/// Maximum exponent for cooldown (1 << 5 = 32 frames).
const MAX_SHIFT: u8 = 5;

fn compute_cooldown(map: &mut HashMap<u32, SlotState>, slot: u32, frame: u64, default_again_in: u64) -> u64 {
    let entry = map.entry(slot).or_insert(SlotState { streak: 0, last_frame: 0 });
    if entry.streak > 0 && frame.saturating_sub(entry.last_frame) <= HOT_WINDOW {
        entry.streak = entry.streak.saturating_add(1).min(MAX_SHIFT);
    } else {
        entry.streak = 1;
    }
    entry.last_frame = frame;
    let cooldown = 1u64 << entry.streak;
    cooldown.max(default_again_in)
}

/// Record that `slot` changed after its upload at `frame`, returning the
/// frames to wait before the next recheck.
pub(crate) fn on_changed(slot: u32, frame: u64, default_again_in: u64) -> u64 {
    if !on() {
        return default_again_in;
    }
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    let wait = compute_cooldown(map, slot, frame, default_again_in);
    if wait > default_again_in {
        COOLED.fetch_add(1, Relaxed);
    }
    wait
}

/// Reset `slot`'s hot streak when a recheck finds its bytes unchanged.
pub(crate) fn on_unchanged(slot: u32) {
    if !on() {
        return;
    }
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.remove(&slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_grows_on_consecutive_changes_and_resets_after_gap() {
        let mut map = HashMap::new();
        assert_eq!(compute_cooldown(&mut map, 7, 100, 1), 2);
        assert_eq!(compute_cooldown(&mut map, 7, 102, 1), 4);
        assert_eq!(compute_cooldown(&mut map, 7, 106, 1), 8);
        assert_eq!(compute_cooldown(&mut map, 7, 114, 1), 16);
        assert_eq!(compute_cooldown(&mut map, 7, 130, 1), 32);
        assert_eq!(compute_cooldown(&mut map, 7, 162, 1), 32);
        // Gap > HOT_WINDOW resets streak to 1 (2 frames).
        assert_eq!(compute_cooldown(&mut map, 7, 200, 1), 2);
    }
}
