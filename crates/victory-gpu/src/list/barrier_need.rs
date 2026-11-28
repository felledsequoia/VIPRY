//! Classifies enhanced `D3D12_BARRIER_GROUP` entries into
//! `BarrierNeed::{None, RawOrWaw, WarOrUnknown}` and pairs them with the
//! command list's `uav_dirty` / `work_dirty` flags (`VICTORY_BARRIER_DIRTY=1`,
//! off by default, flippable via `VICTORY_AB`).
//!
//! Ported from `DanShag/deVIant` (GPL-3.0-or-later, `list.rs:2238-2395`).
//! Combined with `list/smart_barriers.rs` rather than replacing it.

const TYPE_GLOBAL: u32 = 0;
const TYPE_TEXTURE: u32 = 1;
const TYPE_BUFFER: u32 = 2;

const TEXTURE_STRIDE: usize = 64;
const BUFFER_STRIDE: usize = 40;
const GLOBAL_STRIDE: usize = 16;

const SYNC_NONE: i32 = 0;
const ACCESS_COMMON: i32 = 0;
const ACCESS_UNORDERED_ACCESS: i32 = 0x10;
const ACCESS_COPY_DEST: i32 = 0x400;
const ACCESS_RT_AS_WRITE: i32 = 0x8000;
const ACCESS_NO_ACCESS: i32 = i32::MIN; // 0x8000_0000
const WRITE_ACCESS: i32 = ACCESS_UNORDERED_ACCESS | ACCESS_COPY_DEST | ACCESS_RT_AS_WRITE;

#[cfg(windows)]
const _: () = {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_BUFFER_BARRIER, D3D12_GLOBAL_BARRIER, D3D12_TEXTURE_BARRIER,
    };
    assert!(std::mem::size_of::<D3D12_TEXTURE_BARRIER>() == TEXTURE_STRIDE);
    assert!(std::mem::size_of::<D3D12_BUFFER_BARRIER>() == BUFFER_STRIDE);
    assert!(std::mem::size_of::<D3D12_GLOBAL_BARRIER>() == GLOBAL_STRIDE);
};

#[repr(C)]
#[derive(Clone, Copy)]
struct RawBarrierGroup {
    ty: u32,
    num_barriers: u32,
    ptr: usize,
}

/// Classification of whether an Enhanced Barrier call requires a host
/// global `UAV_BARRIER(NULL)`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BarrierNeed {
    None,
    RawOrWaw,
    WarOrUnknown,
}

/// Whether dirty-aware enhanced-barrier filtering is enabled.
#[inline]
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_BARRIER_DIRTY")
}

/// Whether `need` requires emitting a global UAV barrier given the list's
/// `uav_dirty` and `work_dirty` flags.
///
/// - `None`: never emits.
/// - `RawOrWaw`: emits only when shader UAV writes happened since the last barrier.
/// - `WarOrUnknown`: skips only when no GPU work happened since the last barrier.
#[inline]
pub(crate) fn should_emit(need: BarrierNeed, uav_dirty: bool, work_dirty: bool) -> bool {
    match need {
        BarrierNeed::None => false,
        BarrierNeed::RawOrWaw => uav_dirty,
        BarrierNeed::WarOrUnknown => work_dirty,
    }
}

fn valid_ptr(ptr: usize) -> bool {
    (0x10000..0x0001_0000_0000_0000).contains(&ptr)
}

fn classify_rw_entry(sync_before: i32, sync_after: i32, access_before: i32, access_after: i32) -> BarrierNeed {
    if sync_before == SYNC_NONE || access_before == ACCESS_NO_ACCESS {
        return BarrierNeed::None;
    }
    let before_write_only = access_before != 0 && (access_before & !WRITE_ACCESS) == 0;
    let after_writes = (access_after & WRITE_ACCESS) != 0
        || (sync_after != SYNC_NONE && access_after == ACCESS_COMMON);
    if after_writes && !before_write_only {
        return BarrierNeed::WarOrUnknown;
    }
    if (access_before & WRITE_ACCESS) != 0 || access_before == ACCESS_COMMON {
        return BarrierNeed::RawOrWaw;
    }
    BarrierNeed::None
}

unsafe fn classify_texture(base: *const u8, num: usize) -> BarrierNeed {
    let mut need = BarrierNeed::None;
    for j in 0..num {
        // SAFETY: caller validated `base` holds `num` texture barrier entries.
        let entry = unsafe { base.add(j * TEXTURE_STRIDE) };
        let sync_before = unsafe { entry.cast::<i32>().read_unaligned() };
        let access_before = unsafe { entry.add(8).cast::<i32>().read_unaligned() };
        let res = unsafe { entry.add(24).cast::<usize>().read_unaligned() };
        if !valid_ptr(res) {
            return BarrierNeed::WarOrUnknown;
        }
        if sync_before == SYNC_NONE || access_before == ACCESS_NO_ACCESS {
            continue;
        }
        if (access_before & WRITE_ACCESS) != 0 || access_before == ACCESS_COMMON {
            need = BarrierNeed::RawOrWaw;
        }
    }
    need
}

unsafe fn classify_buffer(base: *const u8, num: usize) -> BarrierNeed {
    let mut need = BarrierNeed::None;
    for j in 0..num {
        // SAFETY: caller validated `base` holds `num` buffer barrier entries.
        let entry = unsafe { base.add(j * BUFFER_STRIDE) };
        let sync_before = unsafe { entry.cast::<i32>().read_unaligned() };
        let sync_after = unsafe { entry.add(4).cast::<i32>().read_unaligned() };
        let access_before = unsafe { entry.add(8).cast::<i32>().read_unaligned() };
        let access_after = unsafe { entry.add(12).cast::<i32>().read_unaligned() };
        let res = unsafe { entry.add(16).cast::<usize>().read_unaligned() };
        if !valid_ptr(res) {
            return BarrierNeed::WarOrUnknown;
        }
        match classify_rw_entry(sync_before, sync_after, access_before, access_after) {
            BarrierNeed::WarOrUnknown => return BarrierNeed::WarOrUnknown,
            BarrierNeed::RawOrWaw => need = BarrierNeed::RawOrWaw,
            BarrierNeed::None => {}
        }
    }
    need
}

unsafe fn classify_global(base: *const u8, num: usize) -> BarrierNeed {
    let mut need = BarrierNeed::None;
    for j in 0..num {
        // SAFETY: caller validated `base` holds `num` global barrier entries.
        let entry = unsafe { base.add(j * GLOBAL_STRIDE) };
        let sync_before = unsafe { entry.cast::<i32>().read_unaligned() };
        let sync_after = unsafe { entry.add(4).cast::<i32>().read_unaligned() };
        let access_before = unsafe { entry.add(8).cast::<i32>().read_unaligned() };
        let access_after = unsafe { entry.add(12).cast::<i32>().read_unaligned() };
        match classify_rw_entry(sync_before, sync_after, access_before, access_after) {
            BarrierNeed::WarOrUnknown => return BarrierNeed::WarOrUnknown,
            BarrierNeed::RawOrWaw => need = BarrierNeed::RawOrWaw,
            BarrierNeed::None => {}
        }
    }
    need
}

unsafe fn classify_group(g: RawBarrierGroup) -> BarrierNeed {
    if g.num_barriers == 0 {
        return BarrierNeed::None;
    }
    if g.ptr < 0x10000 {
        return BarrierNeed::WarOrUnknown;
    }
    let base = g.ptr as *const u8;
    let num = g.num_barriers as usize;
    // SAFETY: `g.ptr` is a live title barrier array of `num` entries.
    match g.ty {
        TYPE_TEXTURE => unsafe { classify_texture(base, num) },
        TYPE_BUFFER => unsafe { classify_buffer(base, num) },
        TYPE_GLOBAL => unsafe { classify_global(base, num) },
        _ => BarrierNeed::WarOrUnknown,
    }
}

/// Classifies `groups[0..count]` into `BarrierNeed`.
pub(crate) fn groups_need(count: u32, groups: *const u8) -> BarrierNeed {
    if count == 0 {
        return BarrierNeed::None;
    }
    if groups.is_null() {
        return BarrierNeed::WarOrUnknown;
    }
    let mut need = BarrierNeed::None;
    for i in 0..count as usize {
        // SAFETY: `groups` is the title's live array of `count` barrier groups.
        let g = unsafe { groups.cast::<RawBarrierGroup>().add(i).read_unaligned() };
        match unsafe { classify_group(g) } {
            BarrierNeed::WarOrUnknown => return BarrierNeed::WarOrUnknown,
            BarrierNeed::RawOrWaw => need = BarrierNeed::RawOrWaw,
            BarrierNeed::None => {}
        }
    }
    need
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNC_ALL: i32 = 1;
    const ACCESS_SRV: i32 = 0x20;
    const FAKE_RES: usize = 0x2000_0000;

    #[repr(C)]
    struct TestGlobal {
        sb: i32,
        sa: i32,
        ab: i32,
        aa: i32,
    }

    #[repr(C)]
    struct TestBuffer {
        sb: i32,
        sa: i32,
        ab: i32,
        aa: i32,
        res: usize,
        offset: u64,
        size: u64,
    }

    #[test]
    fn buffer_waw_is_raw_or_waw_and_war_is_war_or_unknown() {
        let waw = TestBuffer {
            sb: SYNC_ALL,
            sa: SYNC_ALL,
            ab: ACCESS_UNORDERED_ACCESS,
            aa: ACCESS_UNORDERED_ACCESS,
            res: FAKE_RES,
            offset: 0,
            size: u64::MAX,
        };
        let g_waw = RawBarrierGroup {
            ty: TYPE_BUFFER,
            num_barriers: 1,
            ptr: (&raw const waw) as usize,
        };
        assert_eq!(groups_need(1, (&raw const g_waw).cast()), BarrierNeed::RawOrWaw);

        let war = TestBuffer {
            sb: SYNC_ALL,
            sa: SYNC_ALL,
            ab: ACCESS_SRV,
            aa: ACCESS_UNORDERED_ACCESS,
            res: FAKE_RES,
            offset: 0,
            size: u64::MAX,
        };
        let g_war = RawBarrierGroup {
            ty: TYPE_BUFFER,
            num_barriers: 1,
            ptr: (&raw const war) as usize,
        };
        assert_eq!(groups_need(1, (&raw const g_war).cast()), BarrierNeed::WarOrUnknown);
    }

    #[test]
    fn global_waw_vs_war_and_mixed_read_write_before() {
        let waw = TestGlobal {
            sb: SYNC_ALL,
            sa: SYNC_ALL,
            ab: ACCESS_COPY_DEST,
            aa: ACCESS_UNORDERED_ACCESS,
        };
        let g_waw = RawBarrierGroup {
            ty: TYPE_GLOBAL,
            num_barriers: 1,
            ptr: (&raw const waw) as usize,
        };
        assert_eq!(groups_need(1, (&raw const g_waw).cast()), BarrierNeed::RawOrWaw);

        let mixed_war = TestGlobal {
            sb: SYNC_ALL,
            sa: SYNC_ALL,
            ab: ACCESS_SRV | ACCESS_UNORDERED_ACCESS,
            aa: ACCESS_UNORDERED_ACCESS,
        };
        let g_mixed = RawBarrierGroup {
            ty: TYPE_GLOBAL,
            num_barriers: 1,
            ptr: (&raw const mixed_war) as usize,
        };
        assert_eq!(groups_need(1, (&raw const g_mixed).cast()), BarrierNeed::WarOrUnknown);
    }

    #[test]
    fn should_emit_respects_uav_and_work_dirty() {
        assert!(!should_emit(BarrierNeed::None, true, true));
        assert!(!should_emit(BarrierNeed::RawOrWaw, false, true));
        assert!(should_emit(BarrierNeed::RawOrWaw, true, false));
        assert!(!should_emit(BarrierNeed::WarOrUnknown, false, false));
        assert!(should_emit(BarrierNeed::WarOrUnknown, false, true));
    }
}
