//! Idle helper threads block instead of spinning (on by default;
//! `VICTORY_NO_SPIN=0` turns it off). The spins it skips are themselves
//! opt-in (`VICTORY_WIDE_SPIN`, `VICTORY_PASSES_HOT`, `VICTORY_LAND_SPIN`), so
//! with none of them set nothing changes.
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

/// Whether idle waits of helper threads block (`VICTORY_NO_SPIN=0`: they
/// spin as their own switches say).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_NO_SPIN").is_none_or(|v| v != "0"))
}
