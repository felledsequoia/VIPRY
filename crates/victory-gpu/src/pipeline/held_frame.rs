//! Pipeline waits stop once a frame has gone too long without a present.
//!
//! The title's GPU watchdog counts 30 one-second looks at the frame tick and
//! then writes to address 0. Wait budgets are per title frame, so on a cold
//! library a held frame can still wait a whole budget for each of several
//! passes and stay held past 30 s. `VICTORY_HELD_FRAME_MS=<ms>` (default
//! 12000; 0: no limit) ends the waits once the frame is held that long.
//!
//! Port of trustno1 62ddb99d9, on by default.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// When a frame last reached our window, in microseconds from [`EPOCH`]
/// plus one (0: none yet).
static PRESENTED_US: AtomicU64 = AtomicU64::new(0);
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// The present whose held frame was told of (one line per held frame).
static TOLD: AtomicU64 = AtomicU64::new(0);

fn since_epoch_us() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_micros() as u64
}

fn limit() -> Option<Duration> {
    static LIMIT: OnceLock<Option<Duration>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let millis = match std::env::var("VICTORY_HELD_FRAME_MS") {
            Ok(v) => v.trim().parse::<u64>().unwrap_or(12_000),
            Err(_) => 12_000,
        };
        (millis > 0).then(|| Duration::from_millis(millis))
    })
}

/// A frame reached our window.
pub(super) fn presented() {
    if limit().is_some() {
        PRESENTED_US.store(since_epoch_us() + 1, Ordering::Relaxed);
    }
}

/// What is left of the limit since the last present (`None`: no limit, or
/// nothing presented yet).
pub(super) fn room() -> Option<Duration> {
    let limit = limit()?;
    let at = PRESENTED_US.load(Ordering::Relaxed);
    if at == 0 {
        return None;
    }
    let held = Duration::from_micros(since_epoch_us().saturating_sub(at - 1));
    let room = limit.saturating_sub(held);
    if room.is_zero() && TOLD.swap(at, Ordering::Relaxed) != at {
        tracing::warn!(
            held_ms = held.as_millis() as u64,
            "a frame held past VICTORY_HELD_FRAME_MS: its draws do not wait for pipelines until the next present"
        );
    }
    Some(room)
}
