//! `VICTORY_LEGACY_MAD=1`: `v_mac_legacy_f32` / `v_mad_legacy_f32` as RDNA 2 runs them. It
//! decodes both as `v_fma_legacy_f32`: the sources are flushed (a subnormal is a zero of the
//! same sign), there is one rounding, and the product is +0 where either factor is a zero,
//! whatever the other is. Without it, a subnormal times infinity was infinity on the PC, and the
//! colour scrub then made that pixel black.
//!
//! Off by default: each such operation becomes three flushes, two compares and a select more.
//! Part of the translation: the shader cache keys on the switch (its list in
//! `victory-gpu`'s `shader_cache::build`).
//!
//! The same finding as fxceless/victory-fork f6a09d3 (pull request #1026 there), through
//! mandy (d3d12/) 0cc6eee20; GPL-3.0-or-later.

use super::*;

/// Whether `VICTORY_LEGACY_MAD=1` is set (a test sets it with [`TEST_LEGACY_MAD`]).
pub(super) fn legacy_mad_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_LEGACY_MAD.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_LEGACY_MAD").map_or(true, |v| v.trim() != "0"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`legacy_mad_on`], for its thread only.
    pub(in crate::emit) static TEST_LEGACY_MAD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// `x` with a subnormal made a zero of the same sign, as the console's legacy multiply-add
    /// reads its sources.
    fn flush_subnormal(&mut self, x: V) -> V {
        let c = self.cur;
        let magnitude = self.unary(6, x);
        // The smallest normal f32, 2^-126.
        let smallest = self.s.m.f32(0x0080_0000);
        let tiny = self.s.m.cmp(c, pred::OLT, magnitude, smallest);
        let zero = self.s.m.f32(0);
        // x * 0 is a zero with x's sign for every finite x.
        let signed = self.s.m.bin(c, Bin::Mul, x, zero);
        self.s.m.select(c, tiny, signed, x)
    }

    /// `a * b + addend` as RDNA 2's legacy multiply-add (see the module).
    pub(super) fn legacy_mad(&mut self, a: V, b: V, addend: V) -> V {
        let (a, b, addend) = (
            self.flush_subnormal(a),
            self.flush_subnormal(b),
            self.flush_subnormal(addend),
        );
        let fused = self.fmad(a, b, addend);
        let c = self.cur;
        let zero = self.s.m.f32(0);
        let az = self.s.m.cmp(c, pred::OEQ, a, zero);
        let bz = self.s.m.cmp(c, pred::OEQ, b, zero);
        let either = self.s.m.bin(c, Bin::Or, az, bz);
        // +0 + addend: a zero addend's sign comes out as an addition makes it.
        let plain = self.s.m.bin(c, Bin::Add, zero, addend);
        self.s.m.select(c, either, plain, fused)
    }
}
