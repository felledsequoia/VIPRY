//! Pauses thin-list translation while dynamic descriptor slots are short
//! (`VICTORY_THIN_GATE=1`, off by default, flippable via `VICTORY_AB`).
//!
//! Ported from `CHECK6960/Victory-Nvidia-optimized` (`f299fba`, GPL-3.0).

/// A submitted recording is held back no longer than this (250 ms) whatever
/// the free dynamic slots.
pub(super) const HELD_BACK_MOST_US: u64 = 250_000;

/// Whether translation pauses when dynamic descriptor slots are short.
#[inline]
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_THIN_GATE")
}

/// Whether a recording should be held back: `first` means it belongs to the
/// lists sent next (never held back); `free` of `all` dynamic descriptor slots
/// are free; `pending` means submitted lists are still translating.
#[inline]
pub(super) fn gated(first: bool, free: u32, all: u32, pending: bool) -> bool {
    if first || all == 0 {
        return false;
    }
    free < all / 4 || (pending && free < all / 8 * 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_holds_back_all_but_the_lists_sent_next() {
        let all = 262_144;
        assert!(!gated(true, 0, all, true));
        assert!(!gated(false, u32::MAX, 0, true));
        assert!(gated(false, all / 4 - 1, all, false));
        assert!(!gated(false, all / 4, all, false));
        assert!(gated(false, all / 8 * 5 - 1, all, true));
        assert!(!gated(false, all / 8 * 5, all, true));
        assert!(all / 8 * 5 >= 140_000);
    }
}
