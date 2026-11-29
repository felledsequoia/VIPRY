//! How fast the stand-in's slow mean follows the light around, by the clock
//! (`VICTORY_AMBIENT_SETTLE=<time constant in ms>`). Without it the shader
//! moves 0.04 of the way each frame: 25 frames, about three seconds at our
//! frame rate. With it the same share of the way is taken per second, so a
//! new room stops being too bright or too dark in the stated time.
//!
//! Only the time constant is taken here. A jump on a large change and the
//! fresh-light bound of other forks need their own root constants and are
//! not part of this switch.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The share of the way the mean goes this frame, or 0.04 as before when the
/// switch is off. Asked once per keeping (`radiance`); the other passes use
/// the last answer.
pub(crate) fn follow(radiance: bool) -> f32 {
    match constant() {
        Some(ms) if radiance => share(frame_ms(), ms),
        _ => 0.04,
    }
}

/// `1 - exp(-dt / ms)`: the share of the way that is the same per second at
/// any frame rate.
fn share(dt: f32, ms: f32) -> f32 {
    1.0 - (-dt / ms).exp()
}

fn constant() -> Option<f32> {
    static SET: OnceLock<Option<f32>> = OnceLock::new();
    *SET.get_or_init(|| {
        // 800 ms when unset: the old 0.04 a frame at 30 fps; `0` turns it off.
        let set = std::env::var("VICTORY_AMBIENT_SETTLE").unwrap_or_else(|_| "800".into());
        let ms = set.split(',').next()?.trim().parse::<f32>().ok()?;
        (ms.is_finite() && ms > 0.0).then_some(ms)
    })
}

/// Milliseconds since the last keeping. The first, and a pause of over a
/// second, count as one frame at 30; the others use the measured time.
fn frame_ms() -> f32 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static DT: AtomicU32 = AtomicU32::new(3300);
    // The words and other uses ask twice in one keeping; only the first
    // advances the clock.
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    if ASKED.swap(now, Ordering::Relaxed) == now {
        return f32::from_bits(DT.load(Ordering::Relaxed));
    }
    let last = LAST.swap(now, Ordering::Relaxed);
    let dt = match now.saturating_sub(last) {
        0 => 1.0,
        dt if last == 0 || dt > 1000 => 33.0,
        dt => dt as f32,
    };
    DT.store(dt.to_bits(), Ordering::Relaxed);
    dt
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn the_share_follows_time_not_frames() {
        let a = share(33.0, 250.0);
        let b = share(100.0, 250.0);
        assert!(a > 0.04 && a < 0.13);
        assert!(b > a && b < 0.34);
    }
}
