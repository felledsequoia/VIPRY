//! Textures the title paints through another view of their pages
//! (`VICTORY_PAINTED_EVERY=<frames>`; unset: every 4 frames; `0`: off).
//!
//! A texture picked by index is looked at after its upload on the schedule
//! `RECHECK_FRAMES` (4, 12, 40, 120, 400 frames) and, once a look found it
//! changed with nothing to tell of it, again in the next frame
//! (`recheck_soon`) or after the cooldown of [`super::slot_delta`]. Both end:
//! after the last look of the schedule a slot is not looked at again until
//! its descriptor is written. In a run of trustno1-coder/VIctory-NVIDIA's on
//! an RTX 3080 Ti (Series S, in the world) all 191 such warnings were six slots
//! of 172 or 344 KiB whose blocks are shown at other addresses too: textures
//! the title paints through another view of their pages, found changed 13 and
//! 53 frames after the upload and shown as they were up to 40 frames before
//! between looks, and never looked at after the fifth look found them as they
//! were.
//!
//! With this on, a slot a look found changed so is marked [`PAINTED`] and
//! looked at again every `N` frames (at most 120) with no end. It stands in
//! the place of the other cadences for such a slot: it overrides `recheck_soon`
//! and the slot-delta cooldown, and the time-based `VICTORY_RECHECK_MS`
//! progression goes on for every other slot. A look reads 48 KiB.
//!
//! Reimplemented from trustno1-coder/VIctory-NVIDIA (GPL-3.0) against our
//! `draw::heap_textures`, `look_cadence` and `slot_delta`.

use std::sync::OnceLock;

/// The look count of a slot a look found changed with nothing told of it:
/// looked at again every [`every`] frames for good.
pub(crate) const PAINTED: u8 = u8::MAX;

/// The frames between looks when the switch is unset.
pub(crate) const DEFAULT_EVERY: u64 = 4;

/// How many frames apart such a slot is looked at; 0: off.
pub(crate) fn every() -> u64 {
    static EVERY: OnceLock<u64> = OnceLock::new();
    *EVERY.get_or_init(|| parse(std::env::var("VICTORY_PAINTED_EVERY").ok().as_deref()))
}

fn parse(value: Option<&str>) -> u64 {
    match value.map(str::trim) {
        None | Some("") => DEFAULT_EVERY,
        Some(v) => v.parse::<u64>().unwrap_or(DEFAULT_EVERY).min(120),
    }
}

/// A look found slot unchanged: what comes next, from the cadence's own
/// answer (`default`: the wait and look count the schedule gives, if any).
/// A [`PAINTED`] slot goes on every [`every`] frames.
pub(crate) fn next(looks: u8, default: Option<(u64, u8)>) -> Option<(u64, u8)> {
    if looks == PAINTED && every() > 0 {
        Some((every(), PAINTED))
    } else {
        default
    }
}

/// A look found the slot changed: the wait before its next look (`again_in`
/// is what the other cadences chose) and the look count that look starts from.
pub(crate) fn on_changed(again_in: u64) -> (u64, u8) {
    changed(every(), again_in)
}

fn changed(every: u64, again_in: u64) -> (u64, u8) {
    if every > 0 { (every, PAINTED) } else { (again_in, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_is_on_and_zero_is_off() {
        assert_eq!(parse(None), 4);
        assert_eq!(parse(Some("")), 4);
        assert_eq!(parse(Some("0")), 0);
        assert_eq!(parse(Some("1")), 1);
        assert_eq!(parse(Some("500")), 120);
        assert_eq!(parse(Some("x")), 4);
    }

    #[test]
    fn a_painted_slot_is_looked_at_again_for_good() {
        assert_eq!(changed(4, 1), (4, PAINTED));
        assert_eq!(changed(0, 12), (12, 0));
    }
}
