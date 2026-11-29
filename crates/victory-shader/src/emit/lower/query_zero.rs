//! `VICTORY_QUERY_ZERO` (on; `=0` turns it off): `image_get_resinfo` of a 1D or 2D
//! view reads 0, not 1, for the extent the view has no such axis for (the
//! depth of a 2D texture, the height of a 1D one). A cube keeps its fallback of
//! 1 for the depth. The console returns 0 there; a program that divides by or
//! loops on the unused extent got 1 and drew wrong pixels.
//!
//! Ported from coolfox 0e525f12f (GPL-3.0; the RDNA2 dimension fix by
//! EatCodeSleep2 and Moon0755, fxceless/victory-fork#957). Part of the shader
//! cache key.

use super::*;

/// Whether `VICTORY_QUERY_ZERO` is not `0` (on by default).
fn query_zero() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_QUERY_ZERO.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_QUERY_ZERO").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`query_zero`], for its thread only.
    pub(crate) static TEST_QUERY_ZERO: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// What a resinfo channel reads where the view's kind has no such axis:
    /// `one` as before, with the switch 0 (1 for a cube's depth).
    pub(super) fn missing_extent(&mut self, kind: u32, one: V) -> V {
        if query_zero() { self.s.m.i32(u32::from(kind == 5)) } else { one }
    }
}
