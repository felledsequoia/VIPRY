//! What a draw's wait for a pipeline that is still being made may cost.
//!
//! - The frame's wait budget for pipelines other than passes over the screen
//!   is [`DEFAULT_MS`] (`VICTORY_PIPELINE_WAIT_MS` sets another). At half a
//!   second a frame, frames in which pipelines were being made froze for
//!   seconds (almost 8 s in one run of the fork this is from).
//! - [`Missed`]: a pipeline that took half of a frame's budget and was still
//!   not made is not waited for again until it is made: a compile of seconds
//!   would otherwise take the budget in every frame that binds it.
//! - [`no_wait`]: the per-material ray-tracing resolves (about a thousand
//!   programs, seconds each in the card's driver) are never waited for: the
//!   dispatch is dropped at once while one is being made.
//!
//! Ported from neverresetbr/ICONIC-GDK-NVIDIA ebf709a5a (GPL-3.0).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// The frame's wait budget in milliseconds when `VICTORY_PIPELINE_WAIT_MS`
/// is unset or not a number.
pub(super) const DEFAULT_MS: u64 = 80;

/// The budget for the switch's value.
pub(super) fn parse_wait_budget_ms(env: Option<&str>) -> u64 {
    env.and_then(|value| value.trim().parse::<u64>().ok()).unwrap_or(DEFAULT_MS)
}

/// Draws and dispatches whose wait was skipped since the start.
static SKIPPED_REPEAT: AtomicU64 = AtomicU64::new(0);

/// Dispatches dropped because their resolve was being made, since the start.
static NOT_WAITED: AtomicU64 = AtomicU64::new(0);

/// Whether a pipeline already used up a frame's wait budget.
#[derive(Default)]
pub(super) struct Missed(AtomicBool);

impl Missed {
    /// Whether a wait for the pipeline is to be skipped (and counted).
    pub(super) fn skip(&self) -> bool {
        let missed = self.0.load(Ordering::Acquire);
        if missed {
            SKIPPED_REPEAT.fetch_add(1, Ordering::Relaxed);
        }
        missed
    }

    /// A wait of `waited` ended with the pipeline made or not.
    pub(super) fn waited(&self, waited: Duration, budget: Duration, made: bool) {
        if !made && waited >= budget / 2 {
            self.0.store(true, Ordering::Release);
        }
    }
}

/// Whether the shaders carry a ray-tracing resolve, which is not waited for.
pub(super) fn no_wait(resolve: bool) -> bool {
    resolve
}

/// A resolve dispatch was dropped, not waited for.
pub(super) fn not_waited(being_made: u64) {
    let n = NOT_WAITED.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::info!(n, being_made, "ray-tracing resolves dropped while their pipeline is being made, not waited for");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_defaults_to_80_and_reads_overrides() {
        assert_eq!(parse_wait_budget_ms(None), 80);
        assert_eq!(parse_wait_budget_ms(Some(" 120 ")), 120);
        assert_eq!(parse_wait_budget_ms(Some("0")), 0);
        assert_eq!(parse_wait_budget_ms(Some("bad")), 80);
    }

    #[test]
    fn a_pipeline_that_used_half_the_budget_unmade_is_skipped_next() {
        let m = Missed::default();
        let budget = Duration::from_millis(80);
        assert!(!m.skip());
        m.waited(Duration::from_millis(39), budget, false);
        assert!(!m.skip());
        m.waited(Duration::from_millis(80), budget, true);
        assert!(!m.skip(), "a made pipeline is not marked");
        m.waited(Duration::from_millis(40), budget, false);
        assert!(m.skip());
    }
}
