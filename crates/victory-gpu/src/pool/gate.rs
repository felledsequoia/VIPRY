//! Texture-pool budget gate (`VICTORY_POOL_GATE=1`, off by default) and
//! fullest-block placement (`VICTORY_POOL_FULLEST=1`, off by default).
//!
//! Ported from `CHECK6960/Victory-Nvidia-optimized` (`2eade68`, GPL-3.0).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Size of one texture pool block (64 MiB).
pub(crate) const POOL_BLOCK: u64 = 64 << 20;

/// Whether a new texture block is made only when card use + block + reserves
/// stay under the texture line (`VICTORY_POOL_GATE=1`, off by default).
#[inline]
pub(crate) fn gate() -> bool {
    crate::asked_for!("VICTORY_POOL_GATE")
}

/// Whether pieces are cut from the fullest block that has room first
/// (`VICTORY_POOL_FULLEST=1`, off by default).
#[inline]
pub(crate) fn fullest() -> bool {
    crate::asked_for!("VICTORY_POOL_FULLEST")
}

/// Whether a block may be made for a piece that fits none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grow {
    Yes,
    Must,
    No,
}

/// Blocks made, blocks refused for want of room, blocks made past the line
/// for textures that could not wait.
pub(crate) static BLOCKS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
pub(super) const MADE: usize = 0;
pub(super) const NOT_MADE: usize = 1;
pub(super) const PAST: usize = 2;

static FULL: AtomicBool = AtomicBool::new(false);

pub(crate) fn note_full(full: bool) {
    FULL.store(full, Ordering::Relaxed);
}

pub(crate) fn full() -> bool {
    gate() && FULL.load(Ordering::Relaxed)
}

thread_local! {
    static CAN_WAIT: Cell<bool> = const { Cell::new(false) };
    static WAITED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn waiting<T>(make: impl FnOnce() -> T) -> (T, bool) {
    let was = CAN_WAIT.replace(true);
    WAITED.set(false);
    let made = make();
    CAN_WAIT.set(was);
    (made, WAITED.replace(false))
}

pub(crate) fn waits() -> bool {
    WAITED.get()
}

pub(super) fn can_wait() -> bool {
    CAN_WAIT.get()
}

pub(super) fn set_waited(v: bool) {
    WAITED.set(v);
}

/// Smaller of two `(len, align)` no-fit bounds.
pub(super) fn smaller(known: Option<(u64, u64)>, len: u64, align: u64) -> (u64, u64) {
    match known {
        Some((l, a)) if l <= len && a <= align => (l, a),
        _ => (len, align),
    }
}

/// Effective weighed use while no new block can be made, keeping at least
/// one block's worth of free room inside existing blocks.
pub(crate) fn blocks_full(line: u64, free: u64) -> u64 {
    (line + POOL_BLOCK).saturating_sub(free)
}

/// Whether `used + kept + POOL_BLOCK <= line`.
pub(crate) fn block_fits(used: u64, kept: u64, line: u64) -> bool {
    used.saturating_add(kept).saturating_add(POOL_BLOCK) <= line
}

#[cfg(windows)]
pub(super) fn may_grow(now_ms: u64) -> bool {
    if !gate() {
        return true;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let tenth = now_ms / 100 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last >> 1 == tenth {
        return last & 1 != 0;
    }
    let room = crate::resource::block_room(crate::host::host().and_then(|h| h.video_memory()));
    LAST.store((tenth << 1) | u64::from(room), Ordering::Relaxed);
    room
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_fits_respects_line_and_block_size() {
        let line = 10 << 30;
        assert!(block_fits(line - POOL_BLOCK, 0, line));
        assert!(!block_fits(line - POOL_BLOCK + 1, 0, line));
        assert!(!block_fits(line - 2 * POOL_BLOCK, 2 * POOL_BLOCK, line));
    }

    #[test]
    fn blocks_full_keeps_one_block_margin() {
        let line = 8 << 30;
        assert_eq!(blocks_full(line, POOL_BLOCK), line);
        assert!(blocks_full(line, POOL_BLOCK + 1) < line);
        assert!(blocks_full(line, POOL_BLOCK - 1) > line);
    }

    #[test]
    fn smaller_keeps_tighter_bound() {
        assert_eq!(smaller(Some((1024, 64)), 2048, 128), (1024, 64));
        assert_eq!(smaller(Some((2048, 64)), 1024, 64), (1024, 64));
    }
}
