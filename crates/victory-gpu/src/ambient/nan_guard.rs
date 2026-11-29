//! NaN and infinity cells of the scattering volume carry no light.
//!
//! The air's cap compared a cell's brightness with a limit. No comparison
//! with a NaN holds, so such a cell went through and was summed along every
//! view ray; an infinity passed too when the limit was below it. A cell whose
//! exponent bits are all one is not light, so it is cleared.
//!
//! After ProjectLeonida/mandy 860f956e83 (GPL-3.0), itself from
//! voidopcode/vilocity bf68945 (GPL-3.0). Reimplemented as a shader snippet
//! in its own module; `ambient.rs` only calls it. There is no separate switch:
//! this is a pure correctness fix on the existing `VICTORY_AMBIENT_AIR` path,
//! and keeping an invalid cell would keep known wrong output.

/// The guard, placed in `clear_air` just after the cell is read.
macro_rules! clear {
    () => {
        "    // A NaN or an infinity (all exponent bits set) is added up along every view ray\n    // through it; no comparison with a NaN holds, so the cap let it through.\n    if (any((asuint(c) & 0x7f800000u) == 0x7f800000u)) { scattered[at] = float3(0.0, 0.0, 0.0); return; }\n"
    };
}

pub(super) use clear;

#[cfg(test)]
mod tests {
    /// The guard zeroes all three channels and leaves the function.
    #[test]
    fn clears_the_whole_cell() {
        let guard = super::clear!();
        assert!(guard.contains("asuint(c) & 0x7f800000u"));
        assert!(guard.contains("scattered[at] = float3(0.0, 0.0, 0.0); return;"));
    }
}
