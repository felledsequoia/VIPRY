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
}
