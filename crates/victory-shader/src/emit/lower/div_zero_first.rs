//! `VICTORY_DIV_ZERO_FIRST` (on; `=0` turns it off): the result of the console's
//! division fix-up (`v_div_fixup_f32`) settles a zero or infinite operand
//! before a NaN quotient. A NaN quotient (from the Newton steps) of a division
//! by an infinity must give 0, and of a finite number by 0 infinity; made
//! infinity whenever the quotient was NaN, a division by infinity gave infinity.
//!
//! Ported from coolfox 2b2b00fab (GPL-3.0; nawnie). On by default. Part of the shader cache key.

use super::*;

/// Whether `VICTORY_DIV_ZERO_FIRST` is not `0` (on by default).
fn div_zero_first() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_DIV_ZERO_FIRST.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_DIV_ZERO_FIRST").is_none_or(|v| v != "0"))
}

#[cfg(test)]
thread_local! {
    /// A test's choice for [`div_zero_first`], for its thread only.
    pub(crate) static TEST_DIV_ZERO_FIRST: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

impl Lower<'_> {
    /// The fix-up's result before the invalid and NaN-operand cases:
    /// `make_inf` is "numerator infinite or denominator zero".
    pub(super) fn div_pick(&mut self, make_zero: V, make_inf: V, q_nan: V, picks: [V; 3]) -> V {
        let c = self.cur;
        let [sign, signed_q, signed_inf] = picks;
        if div_zero_first() {
            let r = self.s.m.select(c, q_nan, signed_inf, signed_q);
            let r = self.s.m.select(c, make_zero, sign, r);
            self.s.m.select(c, make_inf, signed_inf, r)
        } else {
            let make_inf = self.s.m.bin(c, Bin::Or, make_inf, q_nan);
            let r = self.s.m.select(c, make_zero, sign, signed_q);
            self.s.m.select(c, make_inf, signed_inf, r)
        }
    }
}
