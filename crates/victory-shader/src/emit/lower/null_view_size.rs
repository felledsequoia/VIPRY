//! `VICTORY_NULL_VIEW_SIZE` (on; `=0` turns it off): a slot that shows nothing reads
//! as one texel and one level where a program computes a texture's size from
//! its descriptor's dwords.
//!
//! The translator fills those fields from the host view's dimensions less one.
//! A null view (a texture not there yet, a view the host refused) reports 0,
//! and 0 - 1 filled every bit: 65,536 texels each way, sixteen levels. The
//! console's empty descriptor holds 0 in the fields, which reads as one texel
//! and one level, so each count is taken as at least 1 before the one is
//! taken off. A view that shows a texture reads as before.
//!
//! Ported from mandy f80377682 (GPL-3.0). On by default. Part of the shader cache key.

use super::*;

/// Whether `VICTORY_NULL_VIEW_SIZE` is not `0` (on by default).
fn null_view_size() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_NULL_VIEW_SIZE.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_NULL_VIEW_SIZE").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`null_view_size`], for its thread only.
    pub(crate) static TEST_NULL_VIEW_SIZE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// `x - 1`, with `x` taken as at least 1 first when the switch is on.
    pub(super) fn count_less_one(&mut self, x: V, one: V) -> V {
        let c = self.cur;
        let x = if null_view_size() && x != one {
            let i32t = self.s.t.i32;
            // dx.op.binary UMax
            self.s.op(c, "binary.i32", Attr::ReadNone, i32t, 39, &[x, one])
        } else {
            x
        };
        self.s.m.bin(c, Bin::Sub, x, one)
    }
}
