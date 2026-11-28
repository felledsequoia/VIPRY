//! A read-back lands only where title memory still holds the bytes the list
//! was prepared over, or the bytes our last landing left there. The title can
//! take that allocation for something else while the list runs; a landing
//! then overwrites a record the title needs ([`VICTORY_TEXBACK_SAFE_LAND`]).
//!
//! The guard is off by default. With it off, [`land`](super::land) writes the
//! whole range as before.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Whether a landing checks the range before writing it. Off unless asked;
/// flippable while the title runs when built with diagnostics.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_TEXBACK_SAFE_LAND")
}

/// The bytes of `[at, at + size)` while the list is prepared. The caller
/// holds the title-memory reading guard, so the range stays mapped.
pub(crate) fn snapshot(at: usize, size: usize) -> Option<Vec<u8>> {
    let mut before = vec![0u8; size];
    crate::host::read_into(at as *const u8, &mut before).then_some(before)
}

/// What our last landing left at each range's start, for the next landing's
/// check. Few ranges are ever copied back; past [`MOST`] the record starts
/// over so it cannot grow without bound.
static LANDED: Mutex<Option<HashMap<usize, Vec<u8>>>> = Mutex::new(None);
const MOST: usize = 256;

/// Whether title memory (`now`) holds, in every eight-byte piece, what it
/// held while the list was prepared (`before`) or what our last landing there
/// left (`ours`). A piece-by-piece check lets the title's writes to other
/// parts of a big texture pass, but not a write to the range we overwrite.
pub(crate) fn untouched(now: &[u8], before: &[u8], ours: Option<&[u8]>) -> bool {
    now == before
        || now.chunks(8).zip(before.chunks(8)).enumerate().all(|(i, (n, b))| {
            n == b || ours.is_some_and(|o| o.get(i * 8..i * 8 + n.len()) == Some(n))
        })
}

/// Whether a landing may go to `at`: the title wrote nothing there since the
/// snapshot, except what an earlier landing of ours left. Counts skips so a
/// run with the guard on can be checked afterwards.
pub(crate) fn may_land(at: usize, now: &[u8], before: &[u8]) -> bool {
    let mut landed = LANDED.lock().unwrap_or_else(|e| e.into_inner());
    let landed = landed.get_or_insert_with(HashMap::new);
    let ours = landed.get(&at).map(Vec::as_slice).filter(|o| o.len() == now.len());
    if before.len() == now.len() && untouched(now, before, ours) {
        return true;
    }
    let skipped = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
    if skipped.is_power_of_two() {
        tracing::warn!(
            skipped,
            at = format_args!("{at:#x}"),
            bytes = now.len(),
            "a texture readback left out: the title wrote its memory after the list was prepared"
        );
    }
    false
}

/// Notes the bytes the landing left, so the next one can tell them from a
/// write of the title's.
pub(crate) fn landed(at: usize, bytes: Vec<u8>) {
    let mut kept = LANDED.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(HashMap::new);
    if kept.len() >= MOST && !kept.contains_key(&at) {
        kept.clear();
    }
    if kept.insert(at, bytes).is_none() {
        tracing::info!(at = format_args!("{at:#x}"), "a texture readback range");
    }
}

static SKIPPED: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
mod tests {
    use super::untouched;

    /// Memory the title took for something else after the list was prepared
    /// is not landed on; what our own last landing left is not a write of
    /// the title's.
    #[test]
    fn a_landing_goes_only_where_no_one_else_wrote() {
        let before = vec![1u8; 64];
        let mut now = before.clone();
        assert!(untouched(&now, &before, None));
        now[8..16].fill(7);
        let ours = now.clone();
        assert!(untouched(&now, &before, Some(&ours)));
        assert!(!untouched(&now, &before, None));
        now[56..64].fill(0);
        assert!(!untouched(&now, &before, Some(&ours)));
    }
}
