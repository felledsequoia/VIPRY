//! No early texture pass in a world frame (on by default;
//! `VICTORY_EARLY_SKIP_WORLD=0` turns it off).
//!
//! `State::early_textures` runs the texture pass at a frame's first draw so
//! that slots shaders pick by index are on the card before the title bakes
//! its decorations while it loads. Once the world is drawn, a shader that
//! picks by index runs in nearly every frame and the heap pass
//! (`State::heap_buffers`) runs the same texture pass once per frame with
//! its own budget, so the early one repeats it. A frame counts as a world
//! frame when that heap pass ran for this heap in one of the last two
//! frames. Draws of the title's bake programs keep their own pass: only the
//! per-frame early pass is skipped, and nothing is left unmade, as the heap
//! pass makes the same textures later in the frame.
//!
//! Reimplemented from a public description (an unreleased fork's
//! announcement), without its code.

use std::sync::atomic::{AtomicU64, Ordering};

/// Whether the skip is on (`VICTORY_EARLY_SKIP_WORLD=0`: off, as before).
fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_EARLY_SKIP_WORLD").is_none_or(|v| v != "0"))
}

/// Frames the early pass was skipped, for the first log line.
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The pure part of [`skip`]: `ran` is the frame the heap pass last ran in
/// (`u64::MAX`: never).
fn recent(ran: u64, frame: u64) -> bool {
    ran != u64::MAX && ran <= frame && frame - ran <= 2
}

/// Whether the early pass of `frame` is left to the heap pass.
pub(super) fn skip(host: &crate::descriptor::host::HostHeap, frame: u64) -> bool {
    if !on() || !recent(host.buffer_frame.load(Ordering::Relaxed), frame) {
        return false;
    }
    let n = SKIPPED.fetch_add(1, Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::info!(frame, skipped = n, "world frame: the early texture pass is left to the heap pass (VICTORY_EARLY_SKIP_WORLD=0: not)");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::recent;

    #[test]
    fn only_a_recent_heap_pass_counts() {
        assert!(!recent(u64::MAX, 10));
        assert!(recent(10, 10));
        assert!(recent(8, 10));
        assert!(!recent(7, 10));
        assert!(!recent(11, 10));
    }
}
