//! Hold each host present until a fraction of the recent mean interval since
//! the last present has passed (`VICTORY_PRESENT_SMOOTH=<fraction>`; off by
//! default). A quick frame after a slow one is then not shown at once. The
//! title's frames and their simulation do not change; only when a frame is
//! handed over to be shown moves.
//!
//! The mean is a running one: the newest interval weighs 0.1, and each
//! interval taken into it is capped at 100 ms so that one load does not hold
//! presents for long after. Called on the presenting thread right before
//! Present ([`hold`]) and right after it ([`presented`]).
//!
//! Source: ProjectLeonida/mandy `bd06eb9049`, which credits
//! kylepelham/El1xr's `pacing.rs`. Their measured jitter on the presented
//! intervals, with frame generation 2x, was 13.5 -> 7.6 ms with the median
//! frame unchanged. Not measured on this tree.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The fraction an unset value or `1` asks for, as in the source.
const DEFAULT: f64 = 0.9;
/// Weight of the newest interval in the running mean.
const WEIGHT: f64 = 0.1;
/// Longest interval taken into the mean, microseconds.
const MAX_US: f64 = 100_000.0;

/// The asked fraction. Unset, empty, not a number or `0`: none; `1`: the
/// default; others clamped to 0.1 ..= 1. Off by default here; the source
/// defaults to 0.9.
fn parse(value: Option<&str>) -> Option<f64> {
    let Some(f) = value.and_then(|v| v.trim().parse::<f64>().ok()).filter(|f| f.is_finite()) else {
        return None;
    };
    (f > 0.0).then(|| if f == 1.0 { DEFAULT } else { f.clamp(0.1, 1.0) })
}

fn fraction() -> Option<f64> {
    static ASKED: OnceLock<Option<f64>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = parse(std::env::var("VICTORY_PRESENT_SMOOTH").ok().as_deref());
        tracing::info!(fraction = ?asked, "presents held to a fraction of the recent mean interval (VICTORY_PRESENT_SMOOTH; 0 and unset: none)");
        asked
    })
}

struct Pace {
    /// When the last present returned.
    last: Option<Instant>,
    /// Running mean interval, microseconds (0: none yet).
    mean_us: f64,
}

static PACE: Mutex<Pace> = Mutex::new(Pace { last: None, mean_us: 0.0 });

/// The running mean after an interval of `us` microseconds.
fn next_mean(mean_us: f64, us: f64) -> f64 {
    let us = us.min(MAX_US);
    if mean_us == 0.0 { us } else { mean_us + WEIGHT * (us - mean_us) }
}

/// How long to hold a present `since` after the last one returned.
fn hold_for(fraction: f64, mean_us: f64, since: Duration) -> Duration {
    Duration::from_micros((mean_us * fraction) as u64).saturating_sub(since)
}

/// Right before the host's present: hold until the fraction of the mean has
/// passed since the last one returned.
pub(crate) fn hold() -> Duration {
    let Some(fraction) = fraction() else { return Duration::ZERO };
    let (last, mean_us) = {
        let p = PACE.lock().unwrap_or_else(|e| e.into_inner());
        (p.last, p.mean_us)
    };
    let Some(last) = last else { return Duration::ZERO };
    let wait = hold_for(fraction, mean_us, last.elapsed());
    if !wait.is_zero() {
        std::thread::sleep(wait);
    }
    wait
}

/// Right after the host's present returns: the interval goes into the mean
/// even when the switch is off, so turning it on finds the mean ready.
pub(crate) fn presented() {
    let now = Instant::now();
    let mut p = PACE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = p.last {
        let us = now.duration_since(last).as_micros() as f64;
        p.mean_us = next_mean(p.mean_us, us);
    }
    p.last = Some(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presents_are_held_to_a_fraction_of_the_running_mean() {
        assert_eq!(parse(None), None);
        assert_eq!(parse(Some("")), None);
        assert_eq!(parse(Some("x")), None);
        assert_eq!(parse(Some("0")), None);
        assert_eq!(parse(Some("-1")), None);
        assert_eq!(parse(Some("1")), Some(DEFAULT));
        assert_eq!(parse(Some("0.8")), Some(0.8));
        assert_eq!(parse(Some("3")), Some(1.0));
        assert_eq!(next_mean(0.0, 70_000.0), 70_000.0);
        assert_eq!(next_mean(70_000.0, 80_000.0), 71_000.0);
        // A stall counts as 100 ms.
        assert_eq!(next_mean(70_000.0, 900_000.0), 73_000.0);
        // 0.9 of 70 ms is 63: a present 50 ms after the last waits 13.
        assert_eq!(hold_for(0.9, 70_000.0, Duration::from_millis(50)), Duration::from_millis(13));
        assert_eq!(hold_for(0.9, 70_000.0, Duration::from_millis(70)), Duration::ZERO);
    }
}
