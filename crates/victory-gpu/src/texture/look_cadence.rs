//! Time-based backoff and recheck cadence for texture slots (`VICTORY_TEXTURE_LOOK_MS=<ms>`).
//!
//! Off by default: when unset or 0, the existing frame-count bounds apply unchanged.

use std::sync::OnceLock;

fn look_ms() -> u64 {
    static MS: OnceLock<u64> = OnceLock::new();
    *MS.get_or_init(|| {
        std::env::var("VICTORY_TEXTURE_LOOK_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0)
    })
}

fn frames_for_ms(ms: u64, took_ms: u64) -> u64 {
    (ms / took_ms.max(1)).clamp(1, 256)
}

/// Maximum backoff in frames for `Told::Later`.
/// When `VICTORY_TEXTURE_LOOK_MS=<ms>` is set (> 0), caps the backoff at
/// `ms / took_ms` frames (clamped to `1..=256`) instead of the default 16..=256
/// frame (4 s) bound.
pub(crate) fn later_most(took_ms: u64, default_most: u64) -> u64 {
    let ms = look_ms();
    if ms == 0 {
        return default_most;
    }
    frames_for_ms(ms, took_ms)
}

fn recheck_ms() -> u64 {
    static MS: OnceLock<u64> = OnceLock::new();
    *MS.get_or_init(|| {
        std::env::var("VICTORY_RECHECK_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0)
    })
}

/// Multipliers matching the 5-step progression of `RECHECK_FRAMES = [4, 12, 40, 120, 400]`.
const RECHECK_MULT: [u64; 5] = [1, 3, 10, 30, 100];

fn recheck_frames_for_ms(base_ms: u64, looks: usize, took_ms: u64) -> Option<u64> {
    let mult = *RECHECK_MULT.get(looks)?;
    let ms = base_ms.saturating_mul(mult);
    Some((ms / took_ms.max(1)).max(1))
}

/// Frames to wait for the `looks`-th recheck after an upload.
/// When `VICTORY_RECHECK_MS=<ms>` is set (> 0), converts the time-based
/// progression (`ms * [1, 3, 10, 30, 100]`) into frames using `took_ms`.
/// When unset or 0, returns `default_frames.get(looks).copied()`.
pub(crate) fn recheck_wait(looks: usize, took_ms: u64, default_frames: &[u64]) -> Option<u64> {
    let base_ms = recheck_ms();
    if base_ms == 0 {
        return default_frames.get(looks).copied();
    }
    recheck_frames_for_ms(base_ms, looks, took_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_for_ms_scales_with_frame_time() {
        // 250 ms at 33 ms/frame (~30 fps) -> 7 frames
        assert_eq!(frames_for_ms(250, 33), 7);
        // 500 ms at 16 ms/frame (~60 fps) -> 31 frames
        assert_eq!(frames_for_ms(500, 16), 31);
        // Very slow frame (1000 ms) -> at least 1 frame
        assert_eq!(frames_for_ms(250, 1000), 1);
        // Very fast frame (1 ms) -> clamped at 256
        assert_eq!(frames_for_ms(500, 1), 256);
    }

    #[test]
    fn recheck_frames_for_ms_scales_and_ends() {
        // base 100 ms at 20 ms/frame (50 fps) -> [5, 15, 50, 150, 500]
        assert_eq!(recheck_frames_for_ms(100, 0, 20), Some(5));
        assert_eq!(recheck_frames_for_ms(100, 1, 20), Some(15));
        assert_eq!(recheck_frames_for_ms(100, 2, 20), Some(50));
        assert_eq!(recheck_frames_for_ms(100, 3, 20), Some(150));
        assert_eq!(recheck_frames_for_ms(100, 4, 20), Some(500));
        assert_eq!(recheck_frames_for_ms(100, 5, 20), None);
    }
}
