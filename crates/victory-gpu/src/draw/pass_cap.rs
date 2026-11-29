//! A frame's runs of the pass over textures picked by index take together at
//! most `VICTORY_TEXSPK_PASS_MS` milliseconds (default 8; 0 keeps each run
//! within `VICTORY_TEXTURE_STAGE_MS` alone, as before).
//!
//! The pass runs several times a frame (its own, and the early one at the
//! frame's first draw). Walking through the world the runs took 2.2-2.7 s of
//! each 5 s in the stretches with frames over 50 ms. In the fork this comes
//! from, 8 ms took the mean from 39.4 to 47.0 fps (RTX 4090, the walking route
//! through the first boat mission); not measured on our hardware.
//!
//! What changes for the picture: a texture picked by index may show a frame or
//! more later in such a burst. The caps do not apply to a run before a bake or
//! a forced one, nor while a backlog is being drained (`VICTORY_TEXTURE_CATCHUP`
//! triples that run's time), so a new scene's first minutes load as before.
//!
//! Ported from the pass cap of CHECK6960/Victory-Nvidia-optimized (GPL-3.0),
//! reimplemented.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The frame the nanoseconds below were counted for.
static FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
/// Nanoseconds the frame's capped runs were allowed so far.
static NANOS: AtomicU64 = AtomicU64::new(0);

/// The frame's cap in milliseconds (`None`: off).
fn cap_ms() -> Option<u64> {
    static MS: OnceLock<Option<u64>> = OnceLock::new();
    *MS.get_or_init(|| match std::env::var("VICTORY_TEXSPK_PASS_MS").ok().and_then(|v| v.trim().parse::<u64>().ok()) {
        None => Some(8),
        Some(0) => None,
        Some(ms) => Some(ms.min(1000)),
    })
}

/// A run's time within the frame's cap when the frame's runs were allowed
/// `spent_ns` already: no more than `span`.
fn left(span: Duration, cap_ms: u64, spent_ns: u64) -> Duration {
    span.min(Duration::from_millis(cap_ms).saturating_sub(Duration::from_nanos(spent_ns)))
}

/// The time a run of the pass may take: `span`, within the frame's cap when
/// the run is an ordinary one (`ordinary`: neither before a bake nor forced,
/// no backlog being drained). The time allowed counts against the frame.
pub(super) fn limit(span: Duration, frame: u64, ordinary: bool) -> Duration {
    let Some(cap) = cap_ms().filter(|_| ordinary) else {
        return span;
    };
    if FRAME.swap(frame, Ordering::Relaxed) != frame {
        NANOS.store(0, Ordering::Relaxed);
    }
    let allowed = left(span, cap, NANOS.load(Ordering::Relaxed));
    NANOS.fetch_add(allowed.as_nanos() as u64, Ordering::Relaxed);
    allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_gets_what_the_cap_has_left() {
        let span = Duration::from_millis(250);
        assert_eq!(left(span, 8, 0), Duration::from_millis(8));
        assert_eq!(left(span, 8, 5_000_000), Duration::from_millis(3));
        assert_eq!(left(span, 8, 9_000_000), Duration::ZERO);
        assert_eq!(left(Duration::from_millis(2), 8, 0), Duration::from_millis(2));
    }
}
