//! LDS accesses outside the program's own shared memory, as the console does them: a read
//! gives 0 and a write is dropped. The host's group-shared memory is undefined there (and
//! behind the program's dwords lie the translation's own: exchange and meeting words), so
//! unless `VICTORY_LDS_BOUNDS=0` each dword's place is checked against the title's size.
//!
//! Seen in `CS_SortRayTiles` (the cloud pass's sort of its ray tiles, 256 threads a group):
//! a counting sort over 256 bins in LDS, the bin a thread clears and reads addressed by its
//! number in the whole dispatch. Of the 32 groups dispatched only the first has entries of
//! its own to sort; the 31 others clear and read at up to 32 KiB behind their 2.5 KiB.
//!
//! From trustno1-coder 2be0a9f68 (GPL-3.0), on by default as in mandy 21633b328 (GPL-3.0; three game runs
//! there, no device removal); `VICTORY_LDS_BOUNDS=0` brings the unchecked shortcut back.
//!
//! Part of the translation: the shader cache keys on every `VICTORY_*` this crate reads
//! (`build.rs`). The switch is read once.

use super::*;

/// Whether the accesses are checked: unless `VICTORY_LDS_BOUNDS=0`.
pub(super) fn lds_bounds() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_BOUNDS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LDS_BOUNDS").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`lds_bounds`], for its thread only.
    pub(crate) static TEST_LDS_BOUNDS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// The LDS dword at byte `bytes` past the address `a`: its place, and whether that is
    /// inside the title's shared memory (`None` with the switch off: not asked, the place is
    /// taken as inside). A place outside is given as the last dword inside; the reader
    /// replaces what it reads there with 0 ([`Self::lds_read_inside`]) and the writer leaves
    /// it out.
    pub(super) fn lds_place(&mut self, a: V, bytes: u32) -> (V, Option<V>) {
        let limit = if lds_bounds() { self.s.title_lds_dwords } else { 0 };
        let c = self.cur;
        let o = self.s.m.i32(bytes);
        let at = self.s.m.bin(c, Bin::Add, a, o);
        let two = self.s.m.i32(2);
        let index = self.s.m.bin(c, Bin::LShr, at, two);
        let lds = self.s.lds();
        if limit == 0 {
            return (self.s.m.element(c, lds, index), None);
        }
        let end = self.s.m.i32(limit);
        let inside = self.s.m.cmp(c, pred::IULT, index, end);
        let last = self.s.m.i32(limit - 1);
        let index = self.s.m.select(c, inside, index, last);
        (self.s.m.element(c, lds, index), Some(inside))
    }

    /// A guard and "inside" together.
    pub(super) fn lds_both(&mut self, guard: Option<V>, inside: Option<V>) -> Option<V> {
        match (guard, inside) {
            (Some(g), Some(i)) => Some(self.s.m.bin(self.cur, Bin::And, g, i)),
            (g, None) => g,
            (None, i) => i,
        }
    }

    /// What a read of `x` gives: 0 where the place is outside.
    pub(super) fn lds_read_inside(&mut self, x: V, inside: Option<V>) -> V {
        match inside {
            Some(i) => {
                let zero = self.s.m.i32(0);
                self.s.m.select(self.cur, i, x, zero)
            }
            None => x,
        }
    }

    /// What an atomic gives back where its guard is off (`outside`), with the place's
    /// bounds: nothing is done outside the memory, and a lane that runs gets 0 back, as a
    /// read does.
    pub(super) fn lds_atomic_outside(&mut self, inside: Option<V>, guard: Option<V>, outside: V) -> V {
        let Some(i) = inside else { return outside };
        let zero = self.s.m.i32(0);
        let missed = match guard {
            Some(g) => self.s.m.select(self.cur, g, zero, outside),
            None => zero,
        };
        self.s.m.select(self.cur, i, outside, missed)
    }
}
