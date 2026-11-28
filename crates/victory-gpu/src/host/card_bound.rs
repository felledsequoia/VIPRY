//! Root-slot address cache for the card's compare passes
//! (`VICTORY_CARD_BOUND_CACHE=1`; off by default).
//!
//! Reimplemented from an external GPL-3.0 fork (commit `c51df9f`). Consecutive
//! compares often bind the same source and hash buffers. With the switch on,
//! the two GPU addresses are bound only when they change; with it off, every
//! compare binds them as before.

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// Whether the addresses are cached between compares.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_CARD_BOUND_CACHE")
}

/// The pure decision behind [`Bound::need`].
fn next(last: Option<(u64, u64)>, now: (u64, u64), cache: bool) -> Option<(u64, u64)> {
    if cache && last == Some(now) {
        None
    } else {
        Some(now)
    }
}

/// The addresses bound to root slots 1 and 2 by the last compare, if any.
pub(crate) struct Bound {
    last: Option<(u64, u64)>,
}

impl Bound {
    pub(crate) fn new() -> Self {
        Bound { last: None }
    }

    /// The addresses that must be bound now, or `None` to keep what is bound.
    pub(crate) fn need(&mut self, source: &ID3D12Resource, hashes: &ID3D12Resource) -> Option<(u64, u64)> {
        // SAFETY: plain address questions on live buffers.
        let now = unsafe { (source.GetGPUVirtualAddress(), hashes.GetGPUVirtualAddress()) };
        let bind = next(self.last, now, on());
        if bind.is_some() {
            self.last = Some(now);
        }
        bind
    }
}

#[cfg(test)]
mod tests {
    use super::next;

    #[test]
    fn cache_skips_only_an_unchanged_pair() {
        let pair = (0x1000, 0x2000);
        // Off: every compare binds, whatever was bound before.
        assert_eq!(next(None, pair, false), Some(pair));
        assert_eq!(next(Some(pair), pair, false), Some(pair));
        // On: the first binds, the repeat does not, a new pair does.
        assert_eq!(next(None, pair, true), Some(pair));
        assert_eq!(next(Some(pair), pair, true), None);
        assert_eq!(next(Some(pair), (0x1000, 0x3000), true), Some((0x1000, 0x3000)));
    }
}
