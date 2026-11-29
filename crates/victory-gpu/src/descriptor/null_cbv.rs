//! A null constant-buffer view description clears the slot
//! (`VICTORY_NULL_CBV=1`, off by default).
//!
//! D3D12 accepts a null description and writes a view with location and size
//! zero. Leaving the slot untouched keeps the previous view active, so a
//! later read sees constants from an earlier call.

use super::View;

/// Whether a null description clears the slot.
pub(crate) fn on() -> bool {
    std::env::var("VICTORY_NULL_CBV").is_ok_and(|v| v.trim() == "1")
}

/// The view to record for a description, or `None` to leave the slot as it
/// is (the behavior without the switch).
pub(crate) fn view(desc: Option<[u32; 4]>) -> Option<View> {
    view_with(desc, on())
}

fn view_with(desc: Option<[u32; 4]>, clear: bool) -> Option<View> {
    match desc {
        Some([lo, hi, size, _]) => {
            let address = u64::from(lo) | u64::from(hi) << 32;
            Some(View::Constant(address, size))
        }
        None => clear.then_some(View::Constant(0, 0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_description_clears_only_when_asked() {
        assert_eq!(view_with(None, false), None);
        assert_eq!(view_with(None, true), Some(View::Constant(0, 0)));
        assert_eq!(view_with(Some([0x1000, 1, 256, 0]), false), Some(View::Constant(0x1_0000_1000, 256)));
        assert_eq!(view_with(Some([0x1000, 1, 256, 0]), true), Some(View::Constant(0x1_0000_1000, 256)));
    }
}
