//! `VICTORY_TARGETS_FOLLOW=1` (off by default): the room the texture queue
//! keeps for render targets not made yet follows what the world's targets
//! take, instead of `resource::targets_room_kept`'s fixed 3,072 MB that is
//! let go once the targets have not grown for 20 s.
//!
//! Kept in all: 3,072 MB (or `VICTORY_CARD_ROOM_FOR_TARGETS_MB`) until
//! [`SETTLE_FRAMES`] presents after the world's first frame (500 draws or
//! more); then the targets' peak, a quarter of it more (at least
//! [`MARGIN_MIN`]: a cutscene's or a resolution's larger targets fit there)
//! and [`GROW_STEP`] for each second the card's memory in use passed the
//! system's budget, never more than the most. A value set by hand in
//! `VICTORY_CARD_ROOM_FOR_TARGETS_MB` is kept as it is. What the targets hold
//! now is not kept again.
//!
//! After kyokyotosh/VIctory-6700XT 653f57c5c52f3c86c615e07f551c19754f6a3e50
//! (GPL-3.0; from VI-BR-PORT 7e818069). Their 12 GB card: 12,570-13,646
//! textures let go became 0, the frame unchanged. Not measured on 24 GB.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Presents after the world's first frame until its targets are known.
pub(crate) const SETTLE_FRAMES: u64 = 300;
/// The least margin kept above the targets' peak.
pub(crate) const MARGIN_MIN: u64 = 384 << 20;
/// What one second over the budget adds to the margin.
pub(crate) const GROW_STEP: u64 = 256 << 20;

/// Whether the switch is on (read once).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TARGETS_FOLLOW").is_some_and(|v| v == "1"))
}

/// Which rule set the room ([`rule`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    /// `VICTORY_CARD_ROOM_FOR_TARGETS_MB` set by hand: that many in all.
    Hand,
    /// Before the world's targets are known: the most in all.
    Unknown,
    /// Their peak, a margin and what overruns of the budget added.
    Measured,
}

/// The room kept for targets not made yet, and the rule that set it, from
/// the most kept in all (`most`; set by hand: `fixed`), what the targets
/// hold now (`now`) and held at most (`peak`), whether they are known, and
/// what overruns of the budget added (`grown`).
pub(crate) fn rule(
    most: u64,
    fixed: bool,
    now: u64,
    peak: u64,
    known: bool,
    grown: u64,
) -> (u64, By) {
    let peak = peak.max(now);
    let (all, by) = if fixed {
        (most, By::Hand)
    } else if !known {
        (most, By::Unknown)
    } else {
        let margin = (peak / 4).max(MARGIN_MIN);
        ((peak + margin + grown).min(most), By::Measured)
    };
    (all.saturating_sub(now), by)
}

static PEAK: AtomicU64 = AtomicU64::new(0);
static GROWN: AtomicU64 = AtomicU64::new(0);
static WORLD_AT: AtomicU64 = AtomicU64::new(u64::MAX);
static PRESENTED: AtomicU64 = AtomicU64::new(0);

/// The most kept in all, and whether it was set by hand.
fn most() -> (u64, bool) {
    static MOST: std::sync::OnceLock<(u64, bool)> = std::sync::OnceLock::new();
    *MOST.get_or_init(|| {
        match std::env::var("VICTORY_CARD_ROOM_FOR_TARGETS_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
        {
            Some(mb) => (mb.min(8192) << 20, true),
            None => (3072 << 20, false),
        }
    })
}

fn known() -> bool {
    let world = WORLD_AT.load(Relaxed);
    world != u64::MAX && PRESENTED.load(Relaxed).saturating_sub(world) >= SETTLE_FRAMES
}

/// The room kept for targets, with the targets holding `targets` bytes now
/// (for `resource::targets_room_kept` when [`on`]).
pub(crate) fn kept(targets: u64) -> u64 {
    let peak = PEAK.fetch_max(targets, Relaxed).max(targets);
    let (most, fixed) = most();
    rule(most, fixed, targets, peak, known(), GROWN.load(Relaxed)).0
}

/// At each present (number `frame`, `drawn` draws since the start, the
/// card's `[budget, used]` when the system gives them, the targets' bytes):
/// notes the world's first frame, grows the margin once a second while the
/// card is over its budget, and says once a minute (or when the room moved
/// by 256 MB, at most every 5 s) what is kept.
pub(crate) fn presented(
    frame: u64,
    drawn: u64,
    now_ms: u64,
    memory: Option<[u64; 2]>,
    targets: u64,
) {
    PRESENTED.store(frame, Relaxed);
    static LAST_DRAWN: AtomicU64 = AtomicU64::new(0);
    let before = LAST_DRAWN.swap(drawn, Relaxed);
    if drawn.saturating_sub(before) >= 500
        && WORLD_AT
            .compare_exchange(u64::MAX, frame, Relaxed, Relaxed)
            .is_ok()
    {
        tracing::info!(frame, "the world's first frame (500 draws or more): the room for render targets follows them from here on");
    }
    static SECOND: AtomicU64 = AtomicU64::new(0);
    let second = now_ms / 1000 + 1;
    if SECOND.swap(second, Relaxed) == second {
        return;
    }
    let Some([budget, used]) = memory else { return };
    let (most, fixed) = most();
    if used > budget && !fixed && known() {
        let grown = GROWN.load(Relaxed);
        if grown < most {
            GROWN.store((grown + GROW_STEP).min(most), Relaxed);
        }
    }
    static SAID: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    let room = kept(targets);
    let (_, by) = rule(
        most,
        fixed,
        targets,
        PEAK.load(Relaxed),
        known(),
        GROWN.load(Relaxed),
    );
    let last_ms = SAID[0].load(Relaxed);
    let moved = SAID[1].load(Relaxed).abs_diff(room) >= 256 << 20;
    let since = now_ms.saturating_sub(last_ms);
    if last_ms != 0 && since < 60_000 && !(moved && since >= 5000) {
        return;
    }
    SAID[0].store(now_ms.max(1), Relaxed);
    SAID[1].store(room, Relaxed);
    let mb = |b: u64| b >> 20;
    tracing::info!(
        "room for render targets (VICTORY_TARGETS_FOLLOW): kept {} MB ({by:?}: targets hold {} MB now, {} MB at most; {} MB added over the budget); card {} MB in use of {} MB",
        mb(room),
        mb(targets),
        mb(PEAK.load(Relaxed)),
        mb(GROWN.load(Relaxed)),
        mb(used),
        mb(budget),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_room_for_targets_follows_what_they_take_once_known() {
        const MB: u64 = 1 << 20;
        let most = 3072 * MB;
        assert_eq!(
            rule(most, false, 652 * MB, 652 * MB, false, 0),
            (2420 * MB, By::Unknown)
        );
        assert_eq!(
            rule(most, false, 1173 * MB, 1173 * MB, true, 0),
            (384 * MB, By::Measured)
        );
        assert_eq!(
            rule(most, false, 2000 * MB, 2400 * MB, true, 0),
            ((2400 + 600 - 2000) * MB, By::Measured)
        );
        assert_eq!(
            rule(most, false, 2000 * MB, 2800 * MB, true, 512 * MB).0,
            (3072 - 2000) * MB
        );
        assert_eq!(
            rule(most, false, 900 * MB, 1445 * MB, true, 0).0,
            (1445 + 384 - 900) * MB
        );
        assert_eq!(
            rule(most, false, 2500 * MB, 1445 * MB, true, 0).0,
            (3072 - 2500) * MB
        );
        assert_eq!(
            rule(most, false, 1400 * MB, 1445 * MB, true, 256 * MB).0,
            (1445 + 384 + 256 - 1400) * MB
        );
        assert_eq!(
            rule(1600 * MB, true, 1400 * MB, 1445 * MB, true, 256 * MB),
            (200 * MB, By::Hand)
        );
        assert_eq!(rule(0, true, 1400 * MB, 1445 * MB, false, 0).0, 0);
    }
}
