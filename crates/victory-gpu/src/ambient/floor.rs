//! `VICTORY_AMBIENT_FLOOR=<level>` (0.4 by default, `=0` off; with `VICTORY_AMBIENT`
//! set): the estimate of the diffuse light is at least that warm fill,
//! shaded in creases as the rest.
//!
//! The estimate follows the light the visible surfaces send out, which is
//! direct light only. A room lit mostly by light that bounced (a cell lit
//! through one window) gets almost none and its people stay silhouettes.
//! 0.4 shows them and leaves brighter scenes at their estimate. Unset or 0:
//! no floor.
//!
//! Ported from coolfox 98c333312 and 3ba9541db (GPL-3.0). The level goes in
//! the 14th root constant of the resolve pass.

use std::sync::OnceLock;

/// The floor, 0 for none.
pub(super) fn level() -> f32 {
    static FLOOR: OnceLock<f32> = OnceLock::new();
    *FLOOR.get_or_init(|| {
        std::env::var("VICTORY_AMBIENT_FLOOR")
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or_else(|| if std::env::var_os("VICTORY_AMBIENT_FLOOR").is_none() { 0.4 } else { 0.0 })
    })
}

/// The shader line, placed in `raise` after the estimate is scaled and
/// before the old light is read.
macro_rules! fill {
    () => {
        "    // At least the floor (`VICTORY_AMBIENT_FLOOR`), shaded in creases as the rest.\n    found = max(found, float3(1.0, 0.98, 0.94) * fill * open);\n"
    };
}

pub(super) use fill;

#[cfg(test)]
mod tests {
    #[test]
    fn the_line_holds_the_estimate_at_the_floor() {
        assert!(super::fill!().contains("max(found, float3(1.0, 0.98, 0.94) * fill * open)"));
    }
}
