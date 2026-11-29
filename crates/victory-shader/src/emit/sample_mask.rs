//! The form of a pixel program for draws under the console's sample mask.
//!
//! The title fades between levels of detail with `OMSetSampleMaskX`: the two
//! levels draw with complementary masks over the pixels of each 2x2 quad. A
//! host pipeline's `SampleMask` is per sample and the same for every pixel, so
//! draws under a mask take a second translation of their pixel program. This
//! module holds that form and the row where the program reads its position.
//!
//! Reimplemented from mandy 0807f9cbac (SAMPLE_MASK, GPL-3.0), itself from
//! trustno1-coder/VIctory-NVIDIA 0938dd9 (GPL-3.0-or-later).

use crate::dxbc::{Container, FourCC};

/// The form of a pixel program translated for draws under the console's
/// sample mask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PixelMask {
    /// The row of the input signature the program reads `SV_Position` from
    /// when its own signature has none: the row the stage before it writes
    /// the position in ([`position_row`]). `None`: after its other rows.
    pub position_row: Option<u32>,
}

thread_local! {
    /// The form pixel programs are translated in on this thread; `None`: the
    /// plain form.
    static PIXEL_MASK: std::cell::Cell<Option<PixelMask>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with pixel programs made for draws under the sample mask. The
/// thread's earlier choice is put back, also when `f` panics (a pipeline's
/// build is caught and its thread goes on to other programs).
pub fn with_pixel_mask<R>(mask: PixelMask, f: impl FnOnce() -> R) -> R {
    struct Back(Option<PixelMask>);
    impl Drop for Back {
        fn drop(&mut self) {
            PIXEL_MASK.set(self.0);
        }
    }
    let _back = Back(PIXEL_MASK.replace(Some(mask)));
    f()
}

/// Whether this thread translates in the masked form.
pub(super) fn current() -> Option<PixelMask> {
    PIXEL_MASK.get()
}

/// The row of the output signature a translated vertex or mesh program
/// (`dxil`, as `translate` makes it) writes `SV_Position` in: where a pixel
/// program translated for the sample mask reads the position when its own
/// signature has none. `None` when it writes none, or the container does not
/// parse.
pub fn position_row(dxil: &[u8]) -> Option<u32> {
    let c = Container::parse(dxil).ok()?;
    super::signature(c.part(FourCC::OSG1)?.data)
        .ok()?
        .into_iter()
        .find(|e| e.kind == 3)?
        .row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mask_keeps_pixels_by_their_place_in_the_quad() {
        use super::super::shader::{quad_place, quad_pixels};
        assert_eq!(quad_place(0.5, 0.5), 0);
        assert_eq!(quad_place(1.5, 0.5), 1);
        assert_eq!(quad_place(2.5, 1.5), 2);
        assert_eq!(quad_place(1919.5, 1079.5), 3);
        assert_eq!(quad_pixels(u64::MAX), None);
        assert_eq!(quad_pixels(0x0001_0001_0001_0001), None);
        assert_eq!(quad_pixels(0), Some(0));
        assert_eq!(quad_pixels(0x0000_0000_0000_ffff), Some(0b0001));
        assert_eq!(quad_pixels(0x0000_ffff_ffff_0000), Some(0b0110));
        assert_eq!(quad_pixels(0xffff_0000_0000_ffff), Some(0b1001));
        for mask in [0x0000_ffff_ffff_0000u64, 0x0000_0000_0000_ffff, 0x0f0f_f0f0_00ff_ff00] {
            let (a, b) = (quad_pixels(mask).unwrap(), quad_pixels(!mask).unwrap());
            assert_eq!(a ^ b, 0xf, "{mask:#018x}");
        }
    }

    #[test]
    fn the_form_is_only_set_while_its_translation_runs() {
        assert_eq!(current(), None);
        let form = PixelMask { position_row: Some(2) };
        let seen = with_pixel_mask(form, current);
        assert_eq!(seen, Some(form));
        assert_eq!(current(), None);
        let result = std::panic::catch_unwind(|| with_pixel_mask(form, || -> u8 { panic!("test") }));
        assert!(result.is_err());
        assert_eq!(current(), None);
    }
}
