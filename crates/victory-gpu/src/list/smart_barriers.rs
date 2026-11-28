//! Inspects enhanced `D3D12_BARRIER_GROUP` structs in `barrier_groups` to skip
//! global UAV barriers when no UAV/write ordering is needed
//! (`VICTORY_SMART_BARRIERS=1`, off by default, flippable via `VICTORY_AB`).
//!
//! Ported from VIPRY pre-merge `fb9d45559^1`.

/// Whether smart enhanced-barrier inspection is enabled.
#[inline]
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_SMART_BARRIERS")
}

/// Whether `count` 16-byte `D3D12_BARRIER_GROUP` entries require a host global
/// UAV barrier. Pure non-UAV texture layout transitions and `SYNC_NONE` /
/// `NO_ACCESS` barriers do not require flushing every shader SM.
#[cfg(windows)]
pub(crate) fn groups_need_uav(count: u32, groups: *const u8) -> bool {
    if count == 0 {
        return false;
    }
    if !on() || groups.is_null() {
        return true;
    }
    const TYPE_GLOBAL: u32 = 0;
    const TYPE_TEXTURE: u32 = 1;
    const TYPE_BUFFER: u32 = 2;
    const TEX_STRIDE: usize = 64;
    const _: () = assert!(
        std::mem::size_of::<windows::Win32::Graphics::Direct3D12::D3D12_TEXTURE_BARRIER>()
            == TEX_STRIDE
    );

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Group {
        kind: u32,
        num: u32,
        ptr: *const u8,
    }

    // SAFETY: title passed `count` 16-byte barrier groups.
    let slice = unsafe { std::slice::from_raw_parts(groups.cast::<Group>(), count as usize) };
    for g in slice {
        if g.num == 0 {
            continue;
        }
        if g.ptr.is_null() {
            return true;
        }
        let (stride, tex_only) = match g.kind {
            TYPE_GLOBAL => (16usize, false),
            TYPE_BUFFER => (40usize, false),
            TYPE_TEXTURE => (TEX_STRIDE, true),
            _ => return true,
        };
        for j in 0..g.num as usize {
            // SAFETY: caller verified non-null barrier array entry.
            if unsafe { entry_needs_uav(g.ptr.add(j * stride), tex_only) } {
                return true;
            }
        }
    }
    false
}

#[cfg(windows)]
unsafe fn entry_needs_uav(p: *const u8, tex_only: bool) -> bool {
    const SYNC_NONE: u32 = 0;
    const ACCESS_COMMON: u32 = 0;
    const ACCESS_UAV: u32 = 0x10;
    const ACCESS_NO_ACCESS: u32 = 0x8000_0000;
    const WRITE_ACCESS: u32 = 0x10 | 0x100 | 0x400 | 0x8000;

    // SAFETY: caller points `p` at a valid barrier struct starting with 4 u32s.
    let (sb, sa, ab, aa) = unsafe {
        let w = p.cast::<u32>();
        (
            w.read_unaligned(),
            w.add(1).read_unaligned(),
            w.add(2).read_unaligned(),
            w.add(3).read_unaligned(),
        )
    };
    if sb == SYNC_NONE || sa == SYNC_NONE || ab == ACCESS_NO_ACCESS || aa == ACCESS_NO_ACCESS {
        return false;
    }
    if ab == ACCESS_COMMON || aa == ACCESS_COMMON || (aa & ACCESS_UAV) != 0 {
        return true;
    }
    if tex_only {
        (ab & ACCESS_UAV) != 0
    } else {
        (ab & WRITE_ACCESS) != 0
    }
}
