//! LDS atomics in loops get no meeting of the host waves (`VICTORY_LDS_LOOP_ATOMICS=1`).
//!
//! A meeting is a group barrier, and the host waves take a loop each on its own
//! (`crate::structure::structure_wide_host`, or lane by lane): one that makes fewer rounds
//! stands at the barrier behind the loop while the others stand at the one inside it, the
//! host lets them all go on, and the first reads what the others have not written yet.
//! Seen in `CS_SortRayTiles` (the cloud pass, 256 threads): its counting and its scattering
//! loop take 15 entries a thread, the last threads none; the host waves of those read the
//! bins' counts while the others still counted, the places they worked out overlapped, and of
//! the 1,068 tiles of the sorted class 971 were left (644: 605), the others written over or
//! never moved. A tile that is not in the list gets no ray.
//!
//! Without the meeting the atomic's order against the accesses around the loop is kept by
//! their own meetings and the title's barriers: what comes before the loop is asked for
//! (nothing but atomics, back to a barrier), and what comes behind it meets first, which
//! every thread does only once its loop is done ([`LdsOrder::looped`]).
//!
//! From trustno1-coder 2be0a9f68 (GPL-3.0), behind a switch that is off by default. Part of
//! the translation: the shader cache keys on every `VICTORY_*` this crate reads
//! (`build.rs`); the switch is read once.

use super::*;

/// Whether `VICTORY_LDS_LOOP_ATOMICS=1`.
pub(super) fn loop_atomics_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LDS_LOOP_ATOMICS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LDS_LOOP_ATOMICS").is_some_and(|v| v == "1"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`loop_atomics_on`], for its thread only.
    pub(crate) static TEST_LDS_LOOP_ATOMICS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// [`lds_order`] of `p` as the lowering uses it: whole with the pair meetings
/// (`pair_meetings`), and only [`LdsOrder::looped`] without them; nothing with the switch off
/// and no pair meetings.
pub(super) fn lds_order_for(p: &crate::ir::Program, st: &Structured, pair_meetings: bool) -> LdsOrder {
    let on = loop_atomics_on();
    if !pair_meetings && !on {
        return LdsOrder::default();
    }
    let all = lds_order(p, st);
    let looped = if on { all.looped } else { HashSet::new() };
    if pair_meetings {
        LdsOrder { looped, unordered: all.unordered, unstable: all.unstable }
    } else {
        LdsOrder { looped, ..LdsOrder::default() }
    }
}

impl Lower<'_> {
    /// Before the LDS access `i` of block `b`: the host waves meet, or (an atomic in a loop,
    /// [`LdsOrder::looped`]) only a fence and no wait.
    pub(super) fn lds_meet_or_fence(&mut self, b: usize, i: usize) {
        if self.lds_looped.contains(&(b, i)) {
            let (fence, void) = (self.s.m.i32(8), self.s.t.void);
            self.s.op(self.cur, "barrier", Attr::NoDuplicate, void, 80, &[fence]);
        } else {
            self.meet();
        }
    }
}
