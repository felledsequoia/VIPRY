//! Do not fill an upload buffer again for a CPU-written linear plane whose
//! bytes have not changed (`VICTORY_PLANE_SAME=1`; off by default).
//!
//! A single-level linear R8 texture is such a plane: a video's frames are,
//! but so are masks and tables of the world. Every list that used one filled
//! an upload buffer with all of it when the list was submitted, changed or
//! not. FoxHound v0.8 saw one fifth of the submitting thread in `fill_plane`
//! in a world cutscene (no video) and frames of 48-69 ms; with the check,
//! uploads were 2 % of that thread and frames were 33-43 ms.
//!
//! The answer is asked at most once a frame per staging buffer: all lists of
//! that frame get it. A plane that changes in four askings in a row is taken
//! as a video and assumed to be changing for 30 frames without another read,
//! so a video still goes up every frame.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{Digest, digest, with_title};

/// `VICTORY_PLANE_SAME=1`; off by default until an A/B run on Proton.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLANE_SAME").is_some_and(|v| v == "1"))
}

/// What the last asking of one staging buffer's plane found. Kept with the
/// buffer's other upload state in [`super::Last`].
#[derive(Default)]
pub(crate) struct State {
    digest: Option<Digest>,
    frame: u64,
    same: bool,
    changes: u32,
    trust_until: u64,
}

/// Consecutive changed askings that mark a video.
const VIDEO_CHANGES: u32 = 4;
/// Frames a video is taken as changing without another read.
const VIDEO_TRUST: u64 = 30;

fn decide(state: &mut State, now: Digest, frame: u64) -> bool {
    if frame < state.trust_until {
        return false;
    }
    if state.digest.is_some() && state.frame == frame {
        return state.same;
    }
    let same = state.digest == Some(now);
    state.digest = Some(now);
    state.frame = frame;
    state.same = same;
    state.changes = if same { 0 } else { state.changes.saturating_add(1) };
    if state.changes >= VIDEO_CHANGES {
        state.changes = 0;
        state.trust_until = frame + VIDEO_TRUST;
    }
    same
}

/// Whether this staging buffer's plane still holds the bytes of its last
/// upload. Called from the upload path, with the staging buffer's state
/// locked.
pub(crate) fn unchanged(state: &mut State, at: usize, len: usize) -> bool {
    let frame = crate::frame::current();
    // SAFETY: `at` and `len` are the staging buffer's title-memory span;
    // `with_title` reads it the same way the refresh path does.
    let now = with_title(at as *const u8, len, digest);
    decide(state, now, frame)
}

/// Uploads left out, and their bytes, since the last log line.
static SKIPPED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Note an upload left out because the plane had not changed.
pub(crate) fn skipped(bytes: u64) {
    let n = SKIPPED[0].fetch_add(1, Relaxed) + 1;
    SKIPPED[1].fetch_add(bytes, Relaxed);
    if n == 1 || n.is_multiple_of(20_000) {
        tracing::info!(
            left_out = n,
            mb = SKIPPED[1].load(Relaxed) >> 20,
            "CPU-written linear planes: uploads left out as their bytes had not changed (VICTORY_PLANE_SAME=1)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_planes_are_left_out_but_videos_are_uploaded() {
        let mut state = State::default();
        let (a, b) = (Digest(1), Digest(2));
        assert!(!decide(&mut state, a, 10));
        assert!(decide(&mut state, a, 11));
        // Two lists in one frame share the answer.
        assert!(decide(&mut state, b, 11));
        assert!(!decide(&mut state, b, 12));
        assert!(!decide(&mut state, a, 13));
        // A video: four changes in a row, then no more reads for 30 frames.
        for frame in 14..18 {
            assert!(!decide(&mut state, Digest(frame as u128), frame));
        }
        assert!(!decide(&mut state, a, 18), "a video is taken as changing");
    }
}
