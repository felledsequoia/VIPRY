//! Which readers a fresh table was brought up to date for, as a 256-slot
//! bitmask (`VICTORY_FRESH_BITS=1`). Reimplemented from a public description.
//!
//! A reader is the tuple `(plan, direct count, stores, tested depth)`. Each
//! distinct reader gets a small id (< 256) the first time it is seen; a table
//! then holds two `[u64; 4]` masks: readers that had it brought up to date at
//! its epoch, and of those the ones whose read touched the tested depth
//! target. A check is one shift and one AND, instead of a scan of a
//! 16-entry list, and the cap is 256 readers instead of 16. Past 256 distinct
//! readers a reader has no id and takes the old list. Off: the old list only.

use std::collections::HashMap;
use std::sync::Mutex;

pub(super) type Reader = (usize, usize, bool, usize);

const SLOTS: usize = 256;

/// The readers a table is up to date for (see [`super::FreshTable`]).
#[derive(Default)]
pub(super) struct Ready {
    list: Vec<(Reader, bool)>,
    ready: [u64; 4],
    depth: [u64; 4],
}

pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_FRESH_BITS").is_none_or(|v| v != "0"))
}

static IDS: Mutex<Option<HashMap<Reader, u8>>> = Mutex::new(None);

/// The id of a reader, made on first sight; `None` once all 256 are taken.
fn id_of(reader: Reader) -> Option<usize> {
    let mut guard = IDS.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(&id) = map.get(&reader) {
        return Some(usize::from(id));
    }
    if map.len() >= SLOTS {
        return None;
    }
    let id = map.len();
    map.insert(reader, id as u8);
    Some(id)
}

impl Ready {
    /// Whether the reader had the table brought up to date, and whether that
    /// read the tested depth target.
    pub(super) fn find(&self, reader: Reader, bits: bool) -> Option<bool> {
        if bits && let Some(id) = id_of(reader) {
            return self.find_id(id);
        }
        self.list.iter().find(|(r, _)| *r == reader).map(|(_, d)| *d)
    }

    fn find_id(&self, id: usize) -> Option<bool> {
        let (w, b) = (id / 64, 1u64 << (id % 64));
        (self.ready[w] & b != 0).then_some(self.depth[w] & b != 0)
    }

    /// Forget every reader (the list changed).
    pub(super) fn clear(&mut self) {
        self.list.clear();
        self.ready = [0; 4];
        self.depth = [0; 4];
    }

    /// The reader brought the table up to date.
    pub(super) fn note(&mut self, reader: Reader, depth: bool, bits: bool) {
        if bits && let Some(id) = id_of(reader) {
            self.note_id(id, depth);
        } else if self.list.len() < 16 {
            self.list.push((reader, depth));
        }
    }

    fn note_id(&mut self, id: usize, depth: bool) {
        let (w, b) = (id / 64, 1u64 << (id % 64));
        self.ready[w] |= b;
        if depth {
            self.depth[w] |= b;
        } else {
            self.depth[w] &= !b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_set_find_clear() {
        let mut r = Ready::default();
        assert_eq!(r.find_id(0), None);
        r.note_id(0, false);
        r.note_id(255, true);
        r.note_id(64, true);
        assert_eq!(r.find_id(0), Some(false));
        assert_eq!(r.find_id(255), Some(true));
        assert_eq!(r.find_id(64), Some(true));
        assert_eq!(r.find_id(1), None);
        r.note_id(64, false);
        assert_eq!(r.find_id(64), Some(false));
        r.clear();
        assert_eq!(r.find_id(0), None);
        assert_eq!(r.find_id(255), None);
    }

    #[test]
    fn matches_list_path() {
        let mut bits = Ready::default();
        let mut list = Ready::default();
        let readers: Vec<Reader> = (0..40).map(|i| (0xfeed_0000 + i, i, i % 2 == 0, i % 3)).collect();
        for (i, r) in readers.iter().enumerate().filter(|(i, _)| i % 3 != 1) {
            bits.note(*r, i % 5 == 0, true);
            list.note(*r, i % 5 == 0, false);
        }
        for r in readers.iter().take(16) {
            assert_eq!(bits.find(*r, true), list.find(*r, false));
        }
    }

    #[test]
    fn list_caps_at_sixteen() {
        let mut r = Ready::default();
        for i in 0..20 {
            r.note((0xbeef_0000 + i, 0, false, 0), false, false);
        }
        assert_eq!(r.list.len(), 16);
        assert_eq!(r.find((0xbeef_0000 + 19, 0, false, 0), false), None);
    }
}
