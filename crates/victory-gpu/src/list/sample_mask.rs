//! Newer lists' slot 142 (`OMSetSampleMaskX`) and its switch. Reimplemented
//! from mandy 0807f9cbac (SAMPLE_MASK, GPL-3.0), itself from
//! trustno1-coder/VIctory-NVIDIA 0938dd9 (GPL-3.0-or-later).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::object::This;

/// Newer lists' 0x470 `OMSetSampleMaskX(mask)`: which samples of each pixel of
/// a 2x2 quad the draws after it may write. The title fades between levels of
/// detail with complementary masks; a host target has one sample, so a draw
/// under a mask that leaves pixels out takes its pipeline's masked twin.
///
/// `VICTORY_SAMPLE_MASK=1` follows the slot; without it, the slot is ignored
/// as before (the default).
pub(super) extern "system" fn sample_mask_x(this: This, mask: u64) {
    if !sample_mask_on() {
        return;
    }
    #[cfg(windows)]
    super::with_state(this, |_, s| s.set_sample_mask(mask));
    #[cfg(not(windows))]
    let _ = this;
    static SEEN: AtomicBool = AtomicBool::new(false);
    if victory_shader::emit::quad_pixels(mask).is_some() && !SEEN.swap(true, Ordering::Relaxed) {
        tracing::info!(
            mask = format_args!("{mask:#018x}"),
            "a sample mask that leaves pixels out: draws under it discard those pixels (VICTORY_SAMPLE_MASK=0: ignored)"
        );
    }
}

/// Whether the title's sample mask is followed; read once from a literal
/// name, so a cached shader cannot hide the switch.
fn sample_mask_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| sample_mask_switch(std::env::var_os("VICTORY_SAMPLE_MASK").as_deref()))
}

/// [`sample_mask_on`]'s value for a switch's value. Pure, for testing.
fn sample_mask_switch(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_off_by_default() {
        assert!(!sample_mask_switch(None));
        assert!(!sample_mask_switch(Some(std::ffi::OsStr::new(""))));
        assert!(!sample_mask_switch(Some(std::ffi::OsStr::new("0"))));
        assert!(sample_mask_switch(Some(std::ffi::OsStr::new("1"))));
    }
}
