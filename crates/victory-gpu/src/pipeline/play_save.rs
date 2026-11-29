//! The host pipeline library is not written while the title runs once it is large
//! (`VICTORY_LIBRARY_PLAY_SAVE_MB`, 256 when unset; a large value writes it whatever its size, as
//! before).
//!
//! After each pipeline made while playing (a place first seen) the whole library was serialised
//! again, at most every 20 s, with stores held off meanwhile: at 1.2 GB that froze the game for
//! several seconds a time. Larger than the bound it is written at the end of the run only
//! ([`super::save_pipeline_cache`]); the pipelines made meanwhile stay counted, the driver's own
//! cache on disk keeps them, and the small list of pipelines to start early is still written.
//!
//! From mandy 1b830e2bc (GPL-3.0); reimplemented here.

use std::sync::OnceLock;

/// The largest library written while the title runs, in bytes.
fn most() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| {
        let mb = std::env::var("VICTORY_LIBRARY_PLAY_SAVE_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(256);
        mb.saturating_mul(1 << 20)
    })
}

/// Whether a library of `size` bytes is left for the end of the run (`now`: it is the end).
pub(super) fn held_back(now: bool, size: usize) -> bool {
    if now || size as u64 <= most() {
        return false;
    }
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| {
        tracing::info!(
            bytes = size,
            most = most(),
            "host pipeline library: not written while the title runs (it is larger than VICTORY_LIBRARY_PLAY_SAVE_MB); the end of the run writes it"
        )
    });
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_end_of_the_run_always_writes() {
        assert!(!super::held_back(true, usize::MAX));
        assert!(!super::held_back(false, 1));
    }
}
