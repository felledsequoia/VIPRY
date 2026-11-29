//! `VICTORY_SPARE_TRIM=1` (off by default): every ten seconds the spare
//! scratch chunks nobody took in all that while are freed.
//!
//! Ported from neverresetbr/ICONIC-GDK-NVIDIA ebf709a5a
//! (`crates/victory-gpu/src/host.rs`, `Spare::trim` and its call in
//! `give_chunks`; GPL-3.0; from the VIctory team's memory stack 57fb136),
//! reimplemented in a module of its own.
//!
//! The spare scratch chunks ([`super::SPARE`]) keep up to a gigabyte of
//! upload memory for lists that may never come back for it. The fewest bytes
//! kept since the last trim (`Spare::low`) were not asked for in all that
//! time, so the oldest chunks, up to that many bytes, are freed. The first
//! trim knows no window yet and frees nothing.

use std::sync::atomic::{AtomicU64, Ordering};

use super::{ALIVE, SPARE, Spare};

/// Whether the switch is on.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SPARE_TRIM").is_some_and(|v| v == "1"))
}

/// Bytes freed since the start.
static FREED: AtomicU64 = AtomicU64::new(0);

/// Takes out the oldest of `spare`'s things, up to the fewest bytes kept
/// since the last trim, to be freed, and starts a new window.
pub(super) fn take_out<T>(spare: &mut Spare<T>) -> Vec<(T, u64)> {
    let mut out = Vec::new();
    let mut left = spare.low;
    while let Some(at) = spare.kept.iter().position(|(_, s)| *s <= left) {
        let (thing, size) = spare.kept.remove(at);
        left -= size;
        spare.bytes -= size;
        out.push((thing, size));
    }
    spare.low = spare.bytes;
    out
}

/// Called from the sweep (each second): every ten seconds, trims.
pub(super) fn tick() {
    if !on() {
        return;
    }
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = super::now_ms();
    let last = LAST.load(Ordering::Relaxed);
    if now < last + 10_000 || LAST.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let trimmed = take_out(&mut SPARE.lock().unwrap_or_else(|e| e.into_inner()));
    for (_, size) in &trimmed {
        ALIVE[3].fetch_sub(1, Ordering::Relaxed);
        ALIVE[4].fetch_sub(*size, Ordering::Relaxed);
        ALIVE[1].fetch_sub(1, Ordering::Relaxed);
        ALIVE[2].fetch_sub(*size, Ordering::Relaxed);
        FREED.fetch_add(*size, Ordering::Relaxed);
    }
    // Freed outside the lock.
    drop(trimmed);
}

/// For the frame-rate line.
pub(super) fn log() {
    if on() {
        tracing::info!(
            "spare scratch chunks nobody took for ten seconds freed (VICTORY_SPARE_TRIM): {} MB since the start",
            FREED.load(Ordering::Relaxed) >> 20
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_up_to_the_low_water_mark_go() {
        let mut spare: Spare<u32> = Spare::new();
        for (id, size) in [(1, 4), (2, 4), (3, 8)] {
            assert!(spare.give(id, size, 100).is_none());
        }
        assert_eq!(spare.low, 0, "a window with nothing kept at its start frees nothing");
        assert!(take_out(&mut spare).is_empty());
        assert_eq!(spare.low, 16);
        // Nothing taken in a window: everything kept goes, the oldest first.
        let gone: Vec<u32> = take_out(&mut spare).into_iter().map(|(t, _)| t).collect();
        assert_eq!(gone, [1, 2, 3]);
        assert_eq!(spare.bytes, 0);
        // A take lowers the mark: only what the window never touched is freed.
        for (id, size) in [(4, 4), (5, 8)] {
            spare.give(id, size, 100);
        }
        take_out(&mut spare);
        assert_eq!(spare.take(8), Some(5));
        let gone: Vec<u32> = take_out(&mut spare).into_iter().map(|(t, _)| t).collect();
        assert_eq!(gone, [4], "the mark fell to 4 bytes: only the 4-byte chunk the window never needed goes");
    }
}
