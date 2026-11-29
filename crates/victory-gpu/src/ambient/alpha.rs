//! `VICTORY_AMBIENT_ALPHA=<multiple>` (4 by default, `=0` off; with `VICTORY_AMBIENT`
//! set): the light of glass, particles and the dust in a room's air is held
//! to a multiple of the light around.
//!
//! The title lights its transparent surfaces and particles from a volume
//! before the eye (32x16x64 cells) that rays of its own fill
//! (`CS_GatherAlphaVBuffer`, `CS_ShadeAlpha`, then a variance and a spatial
//! filter, `CS_SpatialFilterAlpha`). With every ray missing they find the sky
//! from everywhere, and in a room the dust in the air is lit as under the open
//! sky: white specks all over the picture. Bounded right after the last
//! program that writes the volume, by the pass that bounds the air's light.
//! Under the sky the light around is of the sky's order and the bound changes
//! little. 4 is the value that was tried indoors. Unset or 0: as the title
//! has it.
//!
//! Ported from mandy dc644c6ee and 915f7654b (GPL-3.0; after
//! KyleS98/VIctory-Neo a6e85c6).

use std::sync::OnceLock;

/// The bound as a multiple of the light around, 0 for none.
pub(super) fn multiple() -> f32 {
    static SET: OnceLock<f32> = OnceLock::new();
    *SET.get_or_init(|| {
        let set = std::env::var("VICTORY_AMBIENT_ALPHA").unwrap_or_default();
        set.trim().parse().ok().filter(|v: &f32| v.is_finite() && *v > 0.0).unwrap_or_else(|| if std::env::var_os("VICTORY_AMBIENT_ALPHA").is_none() { 4.0 } else { 0.0 })
    })
}

/// Where `CS_SpatialFilterAlpha` writes the light of transparent surfaces and
/// particles (a volume of R11G11B10): root parameter and place in its table.
pub(crate) const ALPHA: (u8, u32) = (1, 24);
