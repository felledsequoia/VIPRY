//! Placeholder reservations the runtime made for the title.
//!
//! `VICTORY_PLACEHOLDER_MAP=1` (off by default): where the host cannot name a
//! placeholder reservation, answer guard-hole questions from these notes
//! instead of asking the host for every hole. The host is still asked first;
//! a failed answer falls back to this map.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::OnceLock;

/// Start (in bytes) → end (exclusive, in bytes) of each live reservation.
static RESERVED: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// Whether the notes are kept and used. Read once at the first call.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLACEHOLDER_MAP").is_some_and(|v| v == "1"))
}

fn map() -> std::sync::MutexGuard<'static, BTreeMap<usize, usize>> {
    RESERVED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The runtime reserved `[at, at + len)` as a placeholder for the title.
pub(crate) fn reserved(at: usize, len: usize) {
    if on() && len != 0 {
        insert(at, len);
    }
}

fn insert(at: usize, len: usize) {
    map().insert(at, at.saturating_add(len));
}

/// The title freed `[at, at + len)`, or the allocation beginning at `at` when
/// `len` is zero: that reservation is no longer known to be a placeholder.
pub(crate) fn freed(at: usize, len: usize) {
    if on() {
        remove(at, len);
    }
}

fn remove(at: usize, len: usize) {
    let end = if len == 0 { at.saturating_add(1) } else { at.saturating_add(len) };
    let mut reserved = map();
    let gone: Vec<usize> = reserved.range(..end).filter(|(_, end)| **end > at).map(|(&start, _)| start).collect();
    for start in gone {
        reserved.remove(&start);
    }
}

/// Whether byte `at` lies in a reservation the runtime noted.
pub(crate) fn holds(at: usize) -> bool {
    on() && contains(at)
}

fn contains(at: usize) -> bool {
    map().range(..=at).next_back().is_some_and(|(_, end)| at < *end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reservation_answers_only_for_its_own_range() {
        let start = 0x1_0000_0000;
        insert(start, 0x2_0000);
        assert!(contains(start));
        assert!(contains(start + 0x1_ffff));
        assert!(!contains(start - 1));
        assert!(!contains(start + 0x2_0000));
        remove(start, 0x2_0000);
        assert!(!contains(start));
    }

    #[test]
    fn a_free_without_length_drops_the_reservation_at_that_address() {
        let start = 0x2_0000_0000;
        insert(start, 0x2_0000);
        remove(start, 0);
        assert!(!contains(start));
    }
}
