//! `VICTORY_NAN_SCRUB=1` (off by default): the colours a pixel program writes
//! and the floats an image store writes become 0 where they are NaN or an
//! infinity.
//!
//! On NVIDIA one bad value that reaches the title's bloom, blur or temporal
//! upscaler spreads into black patches that stay in its history (black blobs
//! on faces and in the air). An infinity through bloom or the exposure turns
//! the whole picture white at some angles, so infinities are made 0 too.
//! Not what the console does, so it is a switch.
//!
//! `VICTORY_NAN_SCRUB_INF` (on; `=0` makes an infinity 0 as before; with the scrub on) holds an
//! infinity at 65504 with its sign instead of 0: the brightest pixels stay
//! bright (no black sun disc) and nothing infinite reaches bloom or exposure.
//! Ported from mandy 9c31718bc (reimplemented on `Lower::finite_or_held`).
//!
//! Ported from trustno1-coder/VIctory-NVIDIA 77e13a974 (`Lower::scrub_nan`,
//! GPL-3.0), which merge fb9d45559 dropped. Colour exports already have a
//! finite filter under `VICTORY_LEAN_MATH` bit 16 ([`Lower::finite_or_zero`]);
//! this switch uses the same filter and adds the image stores.
//!
//! Part of the translation: the shader cache keys on every `VICTORY_*` this
//! crate reads (`build.rs`), so a program is translated once per value. The
//! switch is read once; it cannot change programs already translated.

use super::*;

/// Whether `VICTORY_NAN_SCRUB=1` (or ray tracing is on, `VICTORY_RT_ON` not `0`, which needs it).
pub(super) fn nan_scrub() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SCRUB.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_NAN_SCRUB").is_some_and(|v| v == "1") || crate::emit::rt_on())
}

/// The bits of 65504.0, the largest finite 16-bit float.
const HALF_MAX: u32 = 0x477F_E000;

/// Whether `VICTORY_NAN_SCRUB_INF` is not `0` (on by default): with the scrub on, an
/// infinity is held at 65504 with its sign instead of made 0. NaN is 0 either way.
fn hold_infinity() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SCRUB_INF.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_NAN_SCRUB_INF").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`hold_infinity`], for its thread only.
    pub(crate) static TEST_SCRUB_INF: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };

    /// A test's choice for [`nan_scrub`], for its thread only.
    pub(crate) static TEST_SCRUB: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// `f`, or 0 where it is NaN or an infinity, with the switch on.
    pub(super) fn scrub_nan(&mut self, f: V) -> V {
        if !nan_scrub() {
            f
        } else if hold_infinity() {
            self.finite_or_held(f)
        } else {
            self.finite_or_zero(f)
        }
    }

    /// `f` with NaN made 0 and an infinity held at 65504 with its sign
    /// (`VICTORY_NAN_SCRUB_INF=1`). An infinity is the brightest a colour can
    /// be; made 0 it comes out the darkest (the sun's disc drawn black).
    fn finite_or_held(&mut self, f: V) -> V {
        let c = self.cur;
        let bits = self.as_int(f);
        let magnitude = self.s.m.i32(0x7FFF_FFFF);
        let m = self.s.m.bin(c, Bin::And, bits, magnitude);
        let inf = self.s.m.i32(0x7F80_0000);
        let finite = self.s.m.cmp(c, pred::IULT, m, inf);
        let is_nan = self.s.m.cmp(c, pred::IUGT, m, inf);
        let sign = self.s.m.i32(0x8000_0000);
        let sign = self.s.m.bin(c, Bin::And, bits, sign);
        let half = self.s.m.i32(HALF_MAX);
        let held = self.s.m.bin(c, Bin::Or, sign, half);
        let held = self.as_float(held);
        let zero = self.s.m.f32(0);
        let x = self.s.m.select(c, finite, f, held);
        self.s.m.select(c, is_nan, zero, x)
    }
}
