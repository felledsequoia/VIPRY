//! `VICTORY_NO_SPIN=1`: idle helper threads block instead of spinning (off
//! by default).
//!
//! Two kinds of helper wait awake for work: the kept threads of
//! `shadow::wide` (`VICTORY_WIDE_SPIN`, `VICTORY_PASSES_HOT`) and the
//! landing pool (`VICTORY_LAND_SPIN`, `land/spin.rs`). Each already has a
//! blocking wait (a condvar) that it falls back on once its spin is over, so
//! with this switch it goes there at once: the wake-up costs some tens of
//! microseconds, but an idle helper no longer holds a core of a 6-core CPU
//! the title's own threads need. The waits that are latency critical (a
//! fence the submit thread stands at, the port guard, release) are not
//! touched.
//!
//! Reimplemented from a public description (an unreleased fork's
//! announcement), without its code.

/// Whether idle waits of helper threads block.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_NO_SPIN")
}
