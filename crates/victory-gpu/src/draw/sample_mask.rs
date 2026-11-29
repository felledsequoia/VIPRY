//! Draw state for the console's sample mask, a child module so it shares
//! `State`. Reimplemented from mandy 0807f9cbac (SAMPLE_MASK, GPL-3.0).

use super::State;
use crate::object::This;
use crate::pipeline::host::HostPipeline;

impl State {
    /// `OMSetSampleMaskX(mask)`: the pixels of each 2x2 quad the later draws
    /// keep, when the mask leaves some out; `None`: every pixel.
    pub(crate) fn set_sample_mask(&mut self, mask: u64) {
        self.pixel_mask = victory_shader::emit::quad_pixels(mask);
    }

    /// The host pipeline for a graphics draw: the title's one, or under a
    /// sample mask that leaves pixels out its masked twin once made.
    pub(super) fn graphics_pipeline<'a>(&self) -> Option<&'a HostPipeline> {
        let plain = crate::pipeline::host_pipeline(self.pipeline as This)?;
        if self.pixel_mask.is_none() {
            return Some(plain);
        }
        match crate::pipeline::host_pipeline_masked(self.pipeline as This) {
            Some(masked) => {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| {
                    tracing::info!("a draw under a sample mask takes a pixel shader that discards the pixels the mask leaves out (VICTORY_SAMPLE_MASK=0: every pixel)")
                });
                Some(masked)
            }
            None => Some(plain),
        }
    }

    /// The pixels of each quad a masked pixel shader keeps.
    pub(super) fn mask_word(&self) -> u32 {
        self.pixel_mask.unwrap_or(0xf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_mask_reaches_the_masked_pixel_shader() {
        let word = |s: &State| s.mask_word();
        let mut s = State::default();
        assert_eq!((s.pixel_mask, word(&s)), (None, 0xf));
        s.set_sample_mask(0x0000_ffff_ffff_0000);
        assert_eq!((s.pixel_mask, word(&s)), (Some(0b0110), 0b0110));
        s.set_sample_mask(0xffff_0000_0000_ffff);
        assert_eq!((s.pixel_mask, word(&s)), (Some(0b1001), 0b1001));
        s.set_sample_mask(0);
        assert_eq!((s.pixel_mask, word(&s)), (Some(0), 0));
        s.set_sample_mask(0x0001_0001_0001_0001);
        assert_eq!((s.pixel_mask, word(&s)), (None, 0xf));
        s.set_sample_mask(u64::MAX);
        assert_eq!((s.pixel_mask, word(&s)), (None, 0xf));
    }
}
