//! `VICTORY_HDR_CLAMP=1` (off by default): the float colours a pixel program
//! writes are held to [-65024, 65024], what every HDR format of the console
//! can hold.
//!
//! The title renders light into R9G9B9E5 targets, which clamp at 65408 on
//! the console. The host has no such format and gives it a 16-bit float
//! target, where a value past 65504 is stored as an infinity; the title's
//! tonemap makes black of it (the black sun, black glints on water and in a
//! bright sky). `VICTORY_NAN_SCRUB` makes an infinity the program computed
//! 0, but a finite value too large for the target still became one. A NaN
//! left here becomes the maximum (an overflowed HDR value is the brightest
//! thing); with the scrub on it is already 0. Only colour targets, not
//! depth. The view's format is not known to the translation, so a 32-bit
//! float colour target is held too.
//!
//! Part of the translation: the shader cache keys on every `VICTORY_*` this
//! crate reads, so a program is translated once per value.
//!
//! After mandy 1411b6ca3 (from aki-gta6/aki-runtime 01f6f31, GPL-3.0),
//! reimplemented.

use super::*;

/// Whether `VICTORY_HDR_CLAMP=1`.
pub(super) fn hdr_clamp() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_HDR_CLAMP.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_HDR_CLAMP").is_some_and(|v| v == "1"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`hdr_clamp`], for its thread only.
    pub(crate) static TEST_HDR_CLAMP: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// R11G11B10_FLOAT's largest value, the smallest maximum of the console's
/// HDR formats (R9G9B9E5 ends at 65408, a 16-bit float at 65504).
pub(super) const HDR_MAX: f32 = 65024.0;

impl Lower<'_> {
    /// `f` held to [-HDR_MAX, HDR_MAX]; a NaN becomes HDR_MAX.
    pub(super) fn clamp_hdr(&mut self, f: V) -> V {
        let c = self.cur;
        let min = self.s.m.f32((-HDR_MAX).to_bits());
        let max = self.s.m.f32(HDR_MAX.to_bits());
        let lo = self.binary(35, f, min); // FMax
        let hi = self.binary(36, lo, max); // FMin
        let nan = self.is_nan_f32(f);
        self.s.m.select(c, nan, max, hi)
    }
}
