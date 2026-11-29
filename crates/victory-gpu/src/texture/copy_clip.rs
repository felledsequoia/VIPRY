//! Texture-to-texture copies larger than their destination level are cut to
//! that level (`VICTORY_COPY_CLIP=1`, off by default).
//!
//! The title compresses baked decorations block by block into a 32x32 scratch
//! texture and copies the whole scratch into every level of the result. The
//! small levels have no room for it. Such a copy is not valid on the host; the
//! level kept whatever title memory held when the texture was first uploaded,
//! so its colour changed from run to run.
//!
//! After ProjectLeonida/mandy 2ba1393902 (GPL-3.0), itself from
//! edsuuu/VI-BR-PORT 7377418 (GPL-3.0). Reimplemented here: only the shape,
//! clip and call path are taken; the diagnostics listing and the fork's log
//! wording are not.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::OnceLock;

/// Whether copies are cut (`VICTORY_COPY_CLIP=1`). Read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_COPY_CLIP").is_some_and(|v| v == "1"))
}

/// A texture's shape for [`clip`]: format number, width, height, depth or
/// array size, levels, and whether it is a volume.
#[derive(Clone, Copy, Debug)]
struct Shape {
    format: u32,
    width: u64,
    height: u32,
    depth_or_array: u32,
    levels: u32,
    volume: bool,
}

impl Shape {
    /// Width, height and depth of subresource `sub`, in texels.
    fn level(&self, sub: u32) -> [u64; 3] {
        let level = sub % self.levels.max(1);
        let depth = if self.volume {
            (u64::from(self.depth_or_array) >> level).max(1)
        } else {
            1
        };
        [
            (self.width >> level).max(1),
            (u64::from(self.height) >> level).max(1),
            depth,
        ]
    }
}

/// The source box of a texture copy from `source`'s `src_sub` into
/// `destination`'s `dst_sub` at `at`, cut to the room in that level.
/// Sizes compare in elements: blocks for block-compressed formats, texels
/// otherwise, as the host copies a block's worth of texels into one block.
/// `Some(None)` means the copy fits as given; `None` means no part of it fits.
/// Formats the element table does not know are left as given.
fn clip(
    destination: Shape,
    dst_sub: u32,
    at: [u32; 3],
    source: Shape,
    src_sub: u32,
    source_box: Option<[u32; 6]>,
) -> Option<Option<[u32; 6]>> {
    let (Some((_, to_block)), Some((_, from_block))) = (
        crate::resource::element(destination.format),
        crate::resource::element(source.format),
    ) else {
        return Some(source_box);
    };
    let to_level = destination.level(dst_sub);
    let from_level = source.level(src_sub);
    // Depth is never in blocks.
    let to_blocks = [to_block, to_block, 1];
    let from_blocks = [from_block, from_block, 1];
    let whole = [
        0,
        0,
        0,
        from_level[0] as u32,
        from_level[1] as u32,
        from_level[2] as u32,
    ];
    let given = source_box.unwrap_or(whole);
    let mut cut = given;
    for axis in 0..3 {
        let room = to_level[axis]
            .div_ceil(to_blocks[axis])
            .saturating_sub(u64::from(at[axis]) / to_blocks[axis]);
        if room == 0 {
            return None;
        }
        let (start, end) = (u64::from(given[axis]), u64::from(given[axis + 3]));
        let elements = end.saturating_sub(start).div_ceil(from_blocks[axis]);
        if elements > room {
            // The source's own level edge stays the end where it comes first
            // (a block-compressed level smaller than a block).
            cut[axis + 3] = (start + room * from_blocks[axis]).min(from_level[axis]) as u32;
        }
    }
    Some((cut != given).then_some(cut).or(source_box))
}

/// Copies cut, and copies left out because nothing fitted, since the start.
static CLIPPED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// Applies [`clip`] to one host copy. `given` is the title's box, or `None`
/// for all of the source. Returns false when nothing of the copy fits; the
/// caller must leave the copy unrecorded.
#[cfg(windows)]
pub(crate) fn apply(
    to_desc: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    from_desc: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC,
    dst_sub: u32,
    src_sub: u32,
    at: [u32; 3],
    given: &mut Option<[u32; 6]>,
) -> bool {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DIMENSION_TEXTURE3D;

    if !on() {
        return true;
    }
    let shape = |d: &windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC| Shape {
        format: d.Format.0 as u32,
        width: d.Width,
        height: d.Height,
        depth_or_array: u32::from(d.DepthOrArraySize),
        levels: u32::from(d.MipLevels),
        volume: d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D,
    };
    let clipped = clip(shape(to_desc), dst_sub, at, shape(from_desc), src_sub, *given);
    let index = usize::from(clipped.is_none());
    let n = CLIPPED[index].fetch_add(1, Relaxed) + 1;
    if n <= 8 || n.is_power_of_two() {
        tracing::info!(
            copies = n,
            destination = ?(to_desc.Width, to_desc.Height, to_desc.Format.0, dst_sub),
            at = ?at,
            source = ?(from_desc.Width, from_desc.Height, from_desc.Format.0, src_sub),
            given = ?*given,
            cut = ?clipped,
            message = if index == 0 {
                "a texture copy larger than its destination level was cut to it"
            } else {
                "a texture copy larger than its destination level left out: nothing of it fits"
            },
        );
    }
    if let Some(cut) = clipped {
        *given = cut;
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2D texture's [`Shape`].
    fn flat(format: u32, side: u32, levels: u32) -> Shape {
        Shape {
            format,
            width: u64::from(side),
            height: side,
            depth_or_array: 1,
            levels,
            volume: false,
        }
    }

    /// After edsuuu/VI-BR-PORT 7377418, with the unknown-format case added.
    #[test]
    fn a_compression_scratch_is_cut_to_the_level_it_is_copied_into() {
        // The decoration bake's BC1 result (128x128, 8 levels) and its
        // 32x32 R32G32_UINT scratch, copied whole into every level.
        let bc1 = flat(71, 128, 8);
        let scratch = flat(17, 32, 1);
        // Level 0: 32x32 blocks, it fits.
        assert_eq!(clip(bc1, 0, [0; 3], scratch, 0, None), Some(None));
        // Level 1 (64x64 texels, 16x16 blocks) and level 5 (4x4 texels, a
        // block): only that many scratch texels.
        assert_eq!(
            clip(bc1, 1, [0; 3], scratch, 0, None),
            Some(Some([0, 0, 0, 16, 16, 1]))
        );
        assert_eq!(
            clip(bc1, 5, [0; 3], scratch, 0, None),
            Some(Some([0, 0, 0, 1, 1, 1]))
        );
        // Levels smaller than a block take one: a 1x1 scratch fits as it is.
        let one = flat(17, 1, 1);
        assert_eq!(clip(bc1, 7, [0; 3], one, 0, None), Some(None));
        // A box of its own is cut the same way; one that fits is kept.
        let given = Some([0, 0, 0, 66, 66, 1]);
        assert_eq!(
            clip(flat(71, 4224, 1), 0, [0, 528, 0], flat(17, 66, 1), 0, given),
            Some(given)
        );
        assert_eq!(
            clip(bc1, 2, [16, 0, 0], scratch, 0, given),
            Some(Some([0, 0, 0, 4, 8, 1]))
        );
        // Nothing fits past the level's edge.
        assert_eq!(clip(bc1, 2, [32, 0, 0], scratch, 0, None), None);
        // Block-compressed to block-compressed: the source's own edge.
        let small = flat(71, 8, 2);
        assert_eq!(clip(flat(71, 4, 1), 0, [0; 3], small, 1, None), Some(None));
        assert_eq!(
            clip(flat(71, 4, 1), 0, [0; 3], small, 0, None),
            Some(Some([0, 0, 0, 4, 4, 1]))
        );
        // A format the element table does not know is left as given.
        assert_eq!(clip(flat(0, 4, 1), 0, [0; 3], flat(17, 32, 1), 0, None), Some(None));
    }
}
