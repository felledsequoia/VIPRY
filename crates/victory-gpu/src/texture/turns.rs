//! Hash a texture at rest only every fourth check, the textures taking turns
//! by their address (`VICTORY_TEXTURE_TURNS`). A texture the hash found
//! changing is hashed at every check again from that frame, so it is never
//! late; one that has rested for [`REST_FRAMES`] checks may be three checks
//! late, as with the eight-frame turns the guards already use.

/// Whether the turns are on. Off unless asked; flippable while the title runs
/// when built with diagnostics.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_TEXTURE_TURNS")
}

/// Checks a texture has found no change for this many frames before it takes
/// turns. A texture written after that gap may show up to three checks late.
pub(crate) const REST_FRAMES: u64 = 64;

/// Whether this check may be skipped for a resting texture: the turn belongs
/// to the texture's address, so the four groups share the work evenly.
pub(crate) fn rest(frame: u64, changed: u64, start: usize) -> bool {
    const EVERY: u64 = 4;
    frame >= changed.saturating_add(REST_FRAMES)
        && !frame.wrapping_add((start >> 16) as u64).is_multiple_of(EVERY)
}

#[cfg(test)]
mod tests {
    use super::{REST_FRAMES, rest};

    #[test]
    fn a_recent_change_is_always_hashed() {
        for frame in 1..200 {
            assert!(!rest(frame, frame - 1, 0x1_0000));
        }
    }

    #[test]
    fn resting_textures_take_turns_by_address() {
        let frame = 1000;
        let changed = frame - REST_FRAMES;
        let on_a_turn = (0..8).filter(|i| !rest(frame, changed, i << 16)).count();
        let (a, b) = (rest(frame, changed, 0), rest(frame + 1, changed, 0));
        assert_eq!(on_a_turn, 2);
        assert_ne!(a, b);
    }
}
