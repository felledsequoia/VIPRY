//! `VICTORY_AMBIENT_RT=<least>,<most>[,<level>]` (unset: off): the stand-in
//! for the indirect light runs with ray tracing too, and keeps the diffuse
//! light the title's resolve leaves between `least` and `most` times the
//! estimate. Without it the stand-in is off whenever the builder runs and the
//! title's own light is kept; without rays the bounds stay 1 and 4.
//!
//! With the builder on the title's traced diffuse light flickers and goes
//! dark indoors while the structures its rays walk are partly wrong. Row
//! L5-rt-gi (RT-036c3ad0, ActivateRays running): the wall right of the window
//! at mean luma 18.8 against 35.7 with rays left out. The traced detail stays
//! inside the band, its swings and dark rooms do not.
//!
//! `level`: the share of the estimate when `VICTORY_AMBIENT` is not set
//! (0.8), so the band alone also lights the cutscenes before the builder
//! starts. A value switch, read once.
//!
//! From Project-507 77137b9833 (GPL-3.0).

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Band {
    pub(crate) least: f32,
    pub(crate) most: f32,
    pub(crate) level: f32,
}

/// The band, if `VICTORY_AMBIENT_RT` asks for one.
pub(crate) fn rt_band() -> Option<Band> {
    static SET: OnceLock<Option<Band>> = OnceLock::new();
    *SET.get_or_init(|| {
        let band = parse_band(&std::env::var("VICTORY_AMBIENT_RT").ok()?)?;
        tracing::info!(
            least = band.least,
            most = band.most,
            level = band.level,
            "the stand-in keeps the traced indirect light in a band (VICTORY_AMBIENT_RT)"
        );
        Some(band)
    })
}

fn parse_band(set: &str) -> Option<Band> {
    let mut parts = set.split(',').map(|p| {
        p.trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
    });
    let least = parts.next().flatten()?;
    let most = parts.next().flatten().unwrap_or(4.0).max(least).max(1e-3);
    let level = parts.next().flatten().filter(|v| *v > 0.0).unwrap_or(0.8);
    Some(Band { least, most, level })
}

/// The multiples of the estimate the title's leftover light is kept
/// between: with rays and a band, the band's; else at least the estimate and
/// at most four times it.
pub(crate) fn bounds(rays: bool) -> (f32, f32) {
    match rt_band() {
        Some(b) if rays => (b.least, b.most),
        _ => (1.0, 4.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_band_with_rays() {
        assert_eq!(
            parse_band("0.5,1.5"),
            Some(Band {
                least: 0.5,
                most: 1.5,
                level: 0.8
            })
        );
        assert_eq!(
            parse_band("1,1,0.6"),
            Some(Band {
                least: 1.0,
                most: 1.0,
                level: 0.6
            })
        );
        // The top is never under the floor; a missing top is four times.
        assert_eq!(
            parse_band("2,1"),
            Some(Band {
                least: 2.0,
                most: 2.0,
                level: 0.8
            })
        );
        assert_eq!(
            parse_band("0.7"),
            Some(Band {
                least: 0.7,
                most: 4.0,
                level: 0.8
            })
        );
        assert_eq!(parse_band(""), None);
        assert_eq!(parse_band("x,1"), None);
    }
}
