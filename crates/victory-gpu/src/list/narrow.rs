//! Narrower GPU barriers (`VICTORY_NARROW_BARRIERS`; on by default, `0`: off).
//!
//! The title's barriers and pipeline syncs were all recorded as one global
//! `UAV_BARRIER(NULL)` (and each copy at its place in a list as two
//! `SYNC_ALL` drains, `host/place.rs`): the card waits for every shader of
//! the list and flushes every cache, even for a texture changing layout or a
//! buffer going from one read state to another. Here they cover what they
//! name:
//!
//! - `groups`: an enhanced `Barrier()` call is read at the call. Barriers
//!   that order no write are dropped (`SYNC_NONE`, read to read); a texture's
//!   unordered-access barrier becomes one on its own host texture; a buffer
//!   barrier one on the host copies that overlap it; other barriers become
//!   global ones with the title's own sync scopes (`safe_sync`). A shape not
//!   understood (null pointers, unknown kind, more than 256 groups) stays
//!   the global barrier. The thin recorder packs the call
//!   ([`pack_barrier_groups`]) because the title's pointer is live only
//!   then, and the replay ([`replay_narrow_barrier_groups`]) emits it.
//! - `legacy`: a buffer `ResourceBarrier` that goes between read states, or
//!   only begins a split barrier, is dropped; the others cover the host
//!   copies the buffer overlaps (`legacy_buffers`).
//! - `sync`: a pipeline sync whose flags wait for no shader and flush no
//!   shader cache is dropped (`sync_flags_need_uav`).
//! - `place`: the barriers of a copy at its place cover the buffers it
//!   reads and writes (`host/place_narrow.rs`).
//!
//! `VICTORY_NARROW_BARRIERS=0`: none; or a list of `place`, `groups`,
//! `legacy`, `sync` (comma separated) for one at a time. Counters in the
//! frame-rate line say what each did ([`log`]).
//!
//! Ported from trustno1-coder/VIctory-NVIDIA 27890f9d1c and 5cd5faff9d
//! (GPL-3.0), reimplemented here as a module of its own against our
//! `barrier`, `barrier_groups` and `sync` (their `list.rs` and `place.rs` held
//! all of it). Upstream has it off; here it is on. Not measured on our
//! hardware.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;

const NARROW_PLACE: u8 = 1 << 0;
const NARROW_GROUPS: u8 = 1 << 1;
const NARROW_LEGACY: u8 = 1 << 2;
const NARROW_SYNC: u8 = 1 << 3;
const NARROW_ALL: u8 = NARROW_PLACE | NARROW_GROUPS | NARROW_LEGACY | NARROW_SYNC;

/// The sub-modes a value of the switch names. Unset or empty: all.
fn parse_narrow_barriers(raw: Option<&str>) -> u8 {
    let Some(trimmed) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return NARROW_ALL;
    };
    if ["0", "off", "false", "none"].iter().any(|v| trimmed.eq_ignore_ascii_case(v)) {
        return 0;
    }
    if ["1", "on", "true", "all"].iter().any(|v| trimmed.eq_ignore_ascii_case(v)) {
        return NARROW_ALL;
    }
    let mut mask = 0u8;
    for token in trimmed.split([',', '+']) {
        match token.trim().to_ascii_lowercase().as_str() {
            "place" => mask |= NARROW_PLACE,
            "groups" => mask |= NARROW_GROUPS,
            "legacy" => mask |= NARROW_LEGACY,
            "sync" => mask |= NARROW_SYNC,
            "all" | "1" => mask |= NARROW_ALL,
            _ => {}
        }
    }
    mask
}

/// The sub-modes on.
pub(crate) fn narrow_mask() -> u8 {
    static MASK: OnceLock<u8> = OnceLock::new();
    *MASK.get_or_init(|| parse_narrow_barriers(std::env::var("VICTORY_NARROW_BARRIERS").ok().as_deref()))
}

/// Whether the barriers of copies at their place are narrowed.
pub(crate) fn narrow_place() -> bool {
    narrow_mask() & NARROW_PLACE != 0
}

/// Whether enhanced `Barrier()` groups are narrowed.
pub(crate) fn narrow_groups() -> bool {
    narrow_mask() & NARROW_GROUPS != 0
}

/// Whether legacy buffer `ResourceBarrier` calls are narrowed.
pub(crate) fn narrow_legacy() -> bool {
    narrow_mask() & NARROW_LEGACY != 0
}

/// Whether pipeline syncs are narrowed.
pub(crate) fn narrow_sync() -> bool {
    narrow_mask() & NARROW_SYNC != 0
}

/// Since the last frame-rate line:
/// `[0]` place buffer barriers narrowed,
/// `[1..4]` enhanced barrier groups (skipped, narrowed, global fallback),
/// `[4..7]` legacy buffer barriers (skipped, narrowed, global fallback),
/// `[7..9]` pipeline syncs (skipped, global).
pub(crate) static NARROW_STATS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

/// The frame-rate line's part.
pub(crate) fn log(frames: f64) {
    let mask = narrow_mask();
    if mask == 0 {
        return;
    }
    let s: Vec<f64> = NARROW_STATS.iter().map(|c| c.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    tracing::info!(
        "narrow barriers per frame (VICTORY_NARROW_BARRIERS mask={mask:#x}): place {:.1} narrowed; groups {:.1} skipped, {:.1} narrowed, {:.1} global; \
         legacy_buf {:.1} skipped, {:.1} narrowed, {:.1} global; sync {:.1} skipped, {:.1} global",
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8],
    );
}

/// Whether the host D3D12 device supports Enhanced Barriers (`Options12`).
#[cfg(windows)]
pub(crate) fn enhanced_barriers(host: &crate::host::Host) -> bool {
    use windows::Win32::Graphics::Direct3D12::*;
    static ENHANCED: OnceLock<bool> = OnceLock::new();
    *ENHANCED.get_or_init(|| {
        let mut o = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
        // SAFETY: a feature structure of its size.
        let known = unsafe {
            host.device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS12,
                (&raw mut o).cast(),
                size_of::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>() as u32,
            )
        };
        known.is_ok() && o.EnhancedBarriersSupported.as_bool()
    })
}

/// Whether `this` is a texture another title texture aliases ([`crate::resource::alias_of`]).
#[cfg(windows)]
fn is_aliased(this: This) -> bool {
    crate::resource::alias_of(this).is_some()
}

/// Standard D3D12 Enhanced Barriers group descriptor as passed by the title.
#[repr(C)]
#[derive(Clone, Copy)]
struct TitleBarrierGroup {
    kind: u32,
    num: u32,
    ptr: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TitleGlobalBarrier {
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TitleBufferBarrier {
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
    resource: This,
    offset: u64,
    size: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TitleTextureBarrier {
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
    layout_before: u32,
    layout_after: u32,
    resource: This,
    subresources: [u32; 6],
    flags: u32,
}

#[cfg(windows)]
const _: () = {
    use windows::Win32::Graphics::Direct3D12::*;
    assert!(size_of::<TitleBarrierGroup>() == size_of::<D3D12_BARRIER_GROUP>());
    assert!(size_of::<TitleGlobalBarrier>() == size_of::<D3D12_GLOBAL_BARRIER>());
    assert!(size_of::<TitleBufferBarrier>() == size_of::<D3D12_BUFFER_BARRIER>());
    assert!(size_of::<TitleTextureBarrier>() == size_of::<D3D12_TEXTURE_BARRIER>());
};

/// Compact narrowed barrier record carried across the thin recording tape.
/// `kind`: 0 = global, 1 = texture UAV, 2 = buffer.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct CompactBarrier {
    kind: u32,
    sync_before: u32,
    sync_after: u32,
    _pad: u32,
    resource: This,
}

pub(crate) enum PackedGroups {
    Skip,
    Global,
    Narrow(Vec<CompactBarrier>),
}

/// Whether a legacy buffer state transition involves a write state or `COMMON`
/// and therefore needs an ordering barrier on the host.
fn buffer_transition_needs_uav(before: u32, after: u32) -> bool {
    // COMMON (0), UNORDERED_ACCESS (0x8), STREAM_OUT (0x100), COPY_DEST (0x400).
    const WRITE_STATES: u32 = 0x8 | 0x100 | 0x400;
    before == 0 || after == 0 || ((before | after) & WRITE_STATES) != 0
}

/// Whether console pipeline-sync flush flags include color/depth block flushes,
/// shader execution waits, full-GPU idle, or shader cache writeback/invalidation
/// that require a host barrier. Pure front-end/PFP/KCache flushes do not.
fn sync_flags_need_uav(flags: u32) -> bool {
    // Color/depth block & metadata flushes (0x3F), shader partial flushes
    // (CS/VS/PS), full idle, and L1/L2 texture/shader cache writeback/invalidate bits.
    const SYNC_MASK: u32 = 0x0000_003F
        | 0x0002_0000
        | 0x0010_0000
        | 0x0100_0000
        | 0x0020_0000
        | 0x0000_0800
        | 0x0000_1000
        | 0x0000_2000
        | 0x0004_0000
        | 0x0040_0000
        | 0x0080_0000;
    flags == 0 || (flags & SYNC_MASK) != 0
}

/// Masks a title `D3D12_BARRIER_SYNC` bitfield to valid non-split PC sync bits,
/// falling back to `SYNC_ALL (1)` if unknown bits remain or the result is empty.
fn safe_sync(bits: u32) -> u32 {
    const KNOWN: u32 = 0x0180_FFFF;
    let masked = bits & KNOWN;
    if masked == 0 || (bits & !KNOWN & !0x8000_0000) != 0 {
        1
    } else {
        masked
    }
}

fn global_barrier_needs_host(sync_before: u32, sync_after: u32, access_before: u32, access_after: u32) -> bool {
    const NO_ACCESS: u32 = 0x8000_0000;
    // Any write access: RTV, UAV, DSV_WRITE, STREAM_OUT, COPY_DEST, RESOLVE_DEST, RT_AS_WRITE.
    const WRITE_ACCESS: u32 = 0x8 | 0x10 | 0x20 | 0x100 | 0x400 | 0x1000 | 0x8000;
    if sync_before == 0 || sync_after == 0 {
        return false;
    }
    // Keep COMMON (0), NO_ACCESS execution/flush barriers, and any RAW/WAR/WAW write access.
    access_before == 0
        || access_after == 0
        || access_before == NO_ACCESS
        || access_after == NO_ACCESS
        || ((access_before | access_after) & WRITE_ACCESS) != 0
}

fn buffer_barrier_needs_host(sync_before: u32, sync_after: u32, access_before: u32, access_after: u32) -> bool {
    const NO_ACCESS: u32 = 0x8000_0000;
    // Buffer write accesses: UAV, STREAM_OUT, COPY_DEST, RT_AS_WRITE.
    const WRITE_ACCESS: u32 = 0x10 | 0x100 | 0x400 | 0x8000;
    if sync_before == 0 || sync_after == 0 {
        return false;
    }
    // Keep COMMON (0), NO_ACCESS execution/flush barriers, and any RAW/WAR/WAW write access.
    access_before == 0
        || access_after == 0
        || access_before == NO_ACCESS
        || access_after == NO_ACCESS
        || ((access_before | access_after) & WRITE_ACCESS) != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextureBarrierKind {
    Skip,
    UavOnly,
    ScopedGlobal,
}

fn classify_texture_barrier(
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
) -> TextureBarrierKind {
    const NO_ACCESS: u32 = 0x8000_0000;
    const UAV_ACCESS: u32 = 0x10;
    // Non-UAV texture writes: RTV, DSV_WRITE, COPY_DEST, RESOLVE_DEST.
    const NON_UAV_WRITE: u32 = 0x8 | 0x20 | 0x400 | 0x1000;
    if sync_before == 0 || sync_after == 0 {
        return TextureBarrierKind::Skip;
    }
    if access_before == NO_ACCESS
        || access_after == NO_ACCESS
        || access_before == 0
        || access_after == 0
        || ((access_before | access_after) & NON_UAV_WRITE) != 0
    {
        return TextureBarrierKind::ScopedGlobal;
    }
    if access_before == UAV_ACCESS && access_after == UAV_ACCESS {
        return TextureBarrierKind::UavOnly;
    }
    if ((access_before | access_after) & UAV_ACCESS) != 0 {
        // UAV <-> SRV / other read accesses need a full stage/cache barrier,
        // not a legacy UAV-only barrier (especially for bindless SRV reads).
        return TextureBarrierKind::ScopedGlobal;
    }
    TextureBarrierKind::Skip
}

fn push_scoped_global(out: &mut Vec<CompactBarrier>, sync_before: u32, sync_after: u32) {
    let sb = safe_sync(sync_before);
    let sa = safe_sync(sync_after);
    if !out.iter().any(|c| c.kind == 0 && c.sync_before == sb && c.sync_after == sa) {
        out.push(CompactBarrier {
            kind: 0,
            sync_before: sb,
            sync_after: sa,
            _pad: 0,
            resource: std::ptr::null(),
        });
    }
}

/// Classifies an enhanced `Barrier()` call while the title's `groups` pointer
/// is live on the calling thread, returning compact records for replay or
/// indicating that the call can be skipped or needs a global fallback.
pub(crate) fn pack_barrier_groups(count: u32, groups: *const u8) -> PackedGroups {
    if count == 0 {
        return PackedGroups::Skip;
    }
    if groups.is_null() || count > 256 {
        return PackedGroups::Global;
    }
    let mut out = Vec::new();
    let group_ptr = groups.cast::<TitleBarrierGroup>();
    for g in 0..count as usize {
        // SAFETY: title passed `count` barrier groups (`count <= 256`, non-null).
        let group = unsafe { group_ptr.add(g).read_unaligned() };
        if group.num == 0 {
            continue;
        }
        if group.ptr.is_null() || group.num > 4096 {
            return PackedGroups::Global;
        }
        match group.kind {
            0 => {
                let p = group.ptr.cast::<TitleGlobalBarrier>();
                for i in 0..group.num as usize {
                    // SAFETY: title passed `group.num` global barriers (`<= 4096`, non-null).
                    let b = unsafe { p.add(i).read_unaligned() };
                    if global_barrier_needs_host(b.sync_before, b.sync_after, b.access_before, b.access_after) {
                        push_scoped_global(&mut out, b.sync_before, b.sync_after);
                    }
                }
            }
            1 => {
                let p = group.ptr.cast::<TitleTextureBarrier>();
                for i in 0..group.num as usize {
                    // SAFETY: title passed `group.num` texture barriers (`<= 4096`, non-null).
                    let b = unsafe { p.add(i).read_unaligned() };
                    match classify_texture_barrier(b.sync_before, b.sync_after, b.access_before, b.access_after) {
                        TextureBarrierKind::Skip => {}
                        TextureBarrierKind::ScopedGlobal => {
                            push_scoped_global(&mut out, b.sync_before, b.sync_after);
                        }
                        TextureBarrierKind::UavOnly => {
                            if b.resource.is_null() {
                                push_scoped_global(&mut out, b.sync_before, b.sync_after);
                            } else {
                                out.push(CompactBarrier {
                                    kind: 1,
                                    sync_before: safe_sync(b.sync_before),
                                    sync_after: safe_sync(b.sync_after),
                                    _pad: 0,
                                    resource: b.resource,
                                });
                            }
                        }
                    }
                }
            }
            2 => {
                let p = group.ptr.cast::<TitleBufferBarrier>();
                for i in 0..group.num as usize {
                    // SAFETY: title passed `group.num` buffer barriers (`<= 4096`, non-null).
                    let b = unsafe { p.add(i).read_unaligned() };
                    if buffer_barrier_needs_host(b.sync_before, b.sync_after, b.access_before, b.access_after) {
                        if b.resource.is_null() {
                            return PackedGroups::Global;
                        }
                        out.push(CompactBarrier {
                            kind: 2,
                            sync_before: safe_sync(b.sync_before),
                            sync_after: safe_sync(b.sync_after),
                            _pad: 0,
                            resource: b.resource,
                        });
                    }
                }
            }
            _ => return PackedGroups::Global,
        }
    }
    if out.is_empty() {
        PackedGroups::Skip
    } else {
        PackedGroups::Narrow(out)
    }
}

/// Replays compact narrowed enhanced barriers on `this`.
#[cfg(windows)]
pub(crate) fn replay_narrow_barrier_groups(this: This, count: usize, items: *const CompactBarrier) {
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;
    with_state(this, |_, state| state.synced());
    if count == 0 || items.is_null() {
        return;
    }
    let Some(list) = host_list(this) else {
        return;
    };
    // SAFETY: caller passes `count` valid `CompactBarrier` records from the thin tape or stack.
    let slice = unsafe { std::slice::from_raw_parts(items, count) };
    let enhanced = crate::host::host().is_some_and(enhanced_barriers);
    let mut globals: Vec<D3D12_GLOBAL_BARRIER> = Vec::new();
    let mut buffers: Vec<D3D12_BUFFER_BARRIER> = Vec::new();
    let mut seen_bufs: Vec<(This, u32, u32)> = Vec::new();
    let mut legacy_uavs: Vec<Barrier> = Vec::new();
    let mut need_global_uav = false;
    for &b in slice {
        match b.kind {
            0 => {
                if enhanced {
                    globals.push(D3D12_GLOBAL_BARRIER {
                        SyncBefore: D3D12_BARRIER_SYNC(b.sync_before as i32),
                        SyncAfter: D3D12_BARRIER_SYNC(b.sync_after as i32),
                        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
                        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
                    });
                } else {
                    need_global_uav = true;
                }
            }
            1 => {
                if is_aliased(b.resource) {
                    if enhanced {
                        let sb = D3D12_BARRIER_SYNC(b.sync_before as i32);
                        let sa = D3D12_BARRIER_SYNC(b.sync_after as i32);
                        if !globals.iter().any(|g| g.SyncBefore == sb && g.SyncAfter == sa) {
                            globals.push(D3D12_GLOBAL_BARRIER {
                                SyncBefore: sb,
                                SyncAfter: sa,
                                AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
                                AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
                            });
                        }
                    } else {
                        need_global_uav = true;
                    }
                    continue;
                }
                let target = crate::resource::twin_resource(b.resource)
                    .or_else(|| crate::resource::host_resource(b.resource));
                if let Some(tex) = target {
                    let raw = tex.as_raw().cast_const().cast();
                    if !legacy_uavs.iter().any(|h| h.first == raw) {
                        list.keep(tex);
                        legacy_uavs.push(Barrier {
                            kind: 2,
                            flags: 0,
                            first: raw,
                            second: 0,
                            last: 0,
                        });
                    }
                } else {
                    need_global_uav = true;
                }
            }
            2 => {
                let shadows = crate::resource::buffer_bytes(b.resource)
                    .map(|(data, size)| crate::shadow::peek_overlapping(data as u64, size))
                    .unwrap_or_default();
                if !shadows.is_empty() {
                    for shadow in shadows {
                        let raw = shadow.buffer.as_raw().cast_const().cast();
                        list.keep(&shadow.buffer);
                        if enhanced {
                            let key = (raw, b.sync_before, b.sync_after);
                            if !seen_bufs.contains(&key) {
                                seen_bufs.push(key);
                                buffers.push(D3D12_BUFFER_BARRIER {
                                    SyncBefore: D3D12_BARRIER_SYNC(b.sync_before as i32),
                                    SyncAfter: D3D12_BARRIER_SYNC(b.sync_after as i32),
                                    AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
                                    AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
                                    pResource: std::mem::ManuallyDrop::new(Some(shadow.buffer.clone())),
                                    Offset: 0,
                                    Size: u64::MAX,
                                });
                            }
                        } else if !legacy_uavs.iter().any(|h| h.first == raw) {
                            legacy_uavs.push(Barrier {
                                kind: 2,
                                flags: 0,
                                first: raw,
                                second: 0,
                                last: 0,
                            });
                        }
                    }
                } else {
                    need_global_uav = true;
                }
            }
            _ => need_global_uav = true,
        }
        if need_global_uav {
            break;
        }
    }
    if need_global_uav {
        for b in &mut buffers {
            // SAFETY: each entry was created with `ManuallyDrop::new(Some(clone))` once.
            unsafe { std::mem::ManuallyDrop::drop(&mut b.pResource) };
        }
        NARROW_STATS[3].fetch_add(1, Relaxed);
        // SAFETY: the same layout; no resource named.
        let barrier = unsafe { std::mem::transmute::<Barrier, D3D12_RESOURCE_BARRIER>(UAV_BARRIER) };
        // SAFETY: an open list.
        unsafe { list.list.ResourceBarrier(&[barrier]) };
        return;
    }
    let mut emitted_enhanced = false;
    if (!globals.is_empty() || !buffers.is_empty())
        && let Ok(list7) = list.list.cast::<ID3D12GraphicsCommandList7>()
    {
        let mut groups = Vec::with_capacity(2);
        if !globals.is_empty() {
            groups.push(D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_GLOBAL,
                NumBarriers: globals.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 {
                    pGlobalBarriers: globals.as_ptr(),
                },
            });
        }
        if !buffers.is_empty() {
            groups.push(D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_BUFFER,
                NumBarriers: buffers.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 {
                    pBufferBarriers: buffers.as_ptr(),
                },
            });
        }
        // SAFETY: open list; all buffer resources are kept alive on `list` and in `buffers`.
        unsafe { list7.Barrier(&groups) };
        emitted_enhanced = true;
    }
    for b in &mut buffers {
        // SAFETY: each entry was created with `ManuallyDrop::new(Some(clone))` once.
        unsafe { std::mem::ManuallyDrop::drop(&mut b.pResource) };
    }
    if !emitted_enhanced && (!globals.is_empty() || !buffers.is_empty()) {
        NARROW_STATS[3].fetch_add(1, Relaxed);
        // SAFETY: the same layout; no resource named.
        let barrier = unsafe { std::mem::transmute::<Barrier, D3D12_RESOURCE_BARRIER>(UAV_BARRIER) };
        // SAFETY: an open list.
        unsafe { list.list.ResourceBarrier(&[barrier]) };
        return;
    }
    if !legacy_uavs.is_empty() {
        // SAFETY: same layout as `D3D12_RESOURCE_BARRIER`; resources kept alive on `list`.
        let host = unsafe {
            std::slice::from_raw_parts(
                legacy_uavs.as_ptr().cast::<D3D12_RESOURCE_BARRIER>(),
                legacy_uavs.len(),
            )
        };
        // SAFETY: open list and live resources.
        unsafe { list.list.ResourceBarrier(host) };
    }
    NARROW_STATS[2].fetch_add(1, Relaxed);
}

/// For `barrier`, with the `legacy` sub-mode: the host barriers for the title
/// barriers that name buffers, in place of one global UAV barrier. Read-state
/// transitions and split-barrier begins are skipped, the others cover every
/// host copy the buffer overlaps; one that overlaps none stays global.
#[cfg(windows)]
pub(super) fn legacy_buffers(list: &crate::host::HostList, barriers: &[Barrier], host: &mut Vec<Barrier>) {
    use std::sync::atomic::Ordering::Relaxed;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::core::Interface;
    const BEGIN_ONLY: u32 = 1;
    let enhanced = crate::host::host().is_some_and(enhanced_barriers);
    let (mut skipped, mut narrowed, mut need_global) = (0u64, 0u64, false);
    let mut enhanced_bufs: Vec<D3D12_BUFFER_BARRIER> = Vec::new();
    let mut seen_bufs: Vec<This> = Vec::new();
    for b in barriers {
        if b.kind == 1 || b.first.is_null() {
            continue;
        }
        let Some((data, size)) = crate::resource::buffer_bytes(b.first) else {
            continue;
        };
        if b.kind == 0 && (b.flags & BEGIN_ONLY != 0 || !buffer_transition_needs_uav((b.second >> 32) as u32, b.last as u32)) {
            skipped += 1;
            continue;
        }
        let shadows = crate::shadow::peek_overlapping(data as u64, size);
        if shadows.is_empty() {
            need_global = true;
            continue;
        }
        for shadow in shadows {
            let raw = shadow.buffer.as_raw().cast_const().cast();
            if enhanced {
                if !seen_bufs.contains(&raw) {
                    seen_bufs.push(raw);
                    list.keep(&shadow.buffer);
                    enhanced_bufs.push(D3D12_BUFFER_BARRIER {
                        SyncBefore: D3D12_BARRIER_SYNC_ALL,
                        SyncAfter: D3D12_BARRIER_SYNC_ALL,
                        AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
                        AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
                        pResource: std::mem::ManuallyDrop::new(Some(shadow.buffer.clone())),
                        Offset: 0,
                        Size: u64::MAX,
                    });
                }
            } else if !host.iter().any(|h| h.kind == 2 && h.first == raw) {
                list.keep(&shadow.buffer);
                host.push(Barrier { kind: 2, flags: 0, first: raw, second: 0, last: 0 });
            }
        }
        narrowed += 1;
    }
    if skipped > 0 {
        NARROW_STATS[4].fetch_add(skipped, Relaxed);
    }
    if narrowed > 0 {
        NARROW_STATS[5].fetch_add(narrowed, Relaxed);
    }
    if !enhanced_bufs.is_empty() {
        let emitted = if let Ok(list7) = list.list.cast::<ID3D12GraphicsCommandList7>() {
            let group = [D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_BUFFER,
                NumBarriers: enhanced_bufs.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 { pBufferBarriers: enhanced_bufs.as_ptr() },
            }];
            // SAFETY: open list; buffer resources are kept alive on `list` and in `enhanced_bufs`.
            unsafe { list7.Barrier(&group) };
            true
        } else {
            false
        };
        for b in &mut enhanced_bufs {
            // SAFETY: each entry was created with `ManuallyDrop::new(Some(clone))` once.
            unsafe { std::mem::ManuallyDrop::drop(&mut b.pResource) };
        }
        if !emitted {
            need_global = true;
        }
    }
    if need_global {
        host.push(UAV_BARRIER);
        NARROW_STATS[6].fetch_add(1, Relaxed);
        #[cfg(feature = "diagnostics")]
        crate::copystat::add(crate::copystat::C::WaitsForBuffers, 1);
    }
}

/// For `barrier_groups`, with the `groups` sub-mode: reads the call and, if
/// it needs no global barrier, replays it narrowed. `true`: done (nothing
/// more to record). `false`: the global barrier stands for it.
#[cfg(windows)]
pub(super) fn groups_now(this: This, count: u32, groups: *const u8) -> bool {
    if groups.is_null() {
        NARROW_STATS[3].fetch_add(1, Ordering::Relaxed);
        return false;
    }
    match pack_barrier_groups(count, groups) {
        PackedGroups::Skip => {
            with_state(this, |_, state| state.synced());
            NARROW_STATS[1].fetch_add(1, Ordering::Relaxed);
            true
        }
        PackedGroups::Narrow(items) => {
            replay_narrow_barrier_groups(this, items.len(), items.as_ptr());
            true
        }
        PackedGroups::Global => {
            NARROW_STATS[3].fetch_add(1, Ordering::Relaxed);
            false
        }
    }
}

/// For `sync`, with the `sync` sub-mode: whether this pipeline sync is
/// dropped (it waits for no shader and flushes no shader cache).
pub(super) fn sync_skipped(flags: u32) -> bool {
    if narrow_sync() && !sync_flags_need_uav(flags) {
        NARROW_STATS[7].fetch_add(1, Ordering::Relaxed);
        true
    } else {
        if narrow_sync() {
            NARROW_STATS[8].fetch_add(1, Ordering::Relaxed);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_barrier_classification() {
        // Legacy buffer transitions: read-to-read skipped, write/COMMON kept.
        assert!(!buffer_transition_needs_uav(0x40, 0x80)); // NON_PIXEL_SRV -> PIXEL_SRV
        assert!(!buffer_transition_needs_uav(0x1, 0x200)); // VERTEX_AND_CB -> INDIRECT_ARG
        assert!(buffer_transition_needs_uav(0x8, 0x40)); // UAV -> SRV
        assert!(buffer_transition_needs_uav(0x400, 0x1)); // COPY_DEST -> VERTEX_AND_CB
        assert!(buffer_transition_needs_uav(0, 0x80)); // COMMON -> SRV

        // Console pipeline sync flags: color/depth block flushes, shader partial
        // flushes, idle and L1/L2 flushes kept; pure front-end flushes skipped.
        assert!(sync_flags_need_uav(0));
        assert!(sync_flags_need_uav(0x0002_0000)); // CS partial
        assert!(sync_flags_need_uav(0x0020_0000)); // idle
        assert!(sync_flags_need_uav(0x0000_0800)); // BOP L2 writeback
        assert!(sync_flags_need_uav(0x0000_0004 | 0x0000_0008)); // color/depth block data kept
        assert!(!sync_flags_need_uav(0x4000_0000 | 0x0800_0000)); // PFP/KCache only

        // NO_ACCESS execution barriers (with non-zero syncs) are preserved across all kinds.
        assert!(global_barrier_needs_host(0x80, 0x10, 0x8000_0000, 0x8000_0000));
        assert!(buffer_barrier_needs_host(0x80, 0x800, 0x10, 0x8000_0000));
        assert_eq!(
            classify_texture_barrier(0x40, 0x10, 0x8000_0000, 0x8000_0000),
            TextureBarrierKind::ScopedGlobal
        );
        // SYNC_NONE barriers are skipped.
        assert!(!global_barrier_needs_host(0, 0x10, 0x8000_0000, 0x8000_0000));
        assert!(!buffer_barrier_needs_host(0x80, 0, 0x10, 0x80));
        assert_eq!(classify_texture_barrier(0, 0x10, 0x8, 0x80), TextureBarrierKind::Skip);

        // WAR (read -> write) barriers are preserved; pure read -> read barriers are skipped.
        assert!(global_barrier_needs_host(0x10, 0x40, 0x80, 0x8)); // SRV -> RTV
        assert!(!global_barrier_needs_host(0x10, 0x80, 0x80, 0x80)); // SRV -> SRV
        assert!(buffer_barrier_needs_host(0x10, 0x80, 0x80, 0x10)); // SRV -> UAV
        assert!(!buffer_barrier_needs_host(0x8, 0x10, 0x1, 0x80)); // VB -> SRV

        // Enhanced texture barriers: RTV -> SRV narrows to a deduplicated stage-scoped global
        // barrier (never dropped), pure read -> read is skipped, and UAV -> UAV targets the texture.
        let tex_rt_to_srv = [
            TitleTextureBarrier {
                sync_before: 0x40,   // RENDER_TARGET
                sync_after: 0x10,    // PIXEL_SHADING
                access_before: 0x8,  // RENDER_TARGET
                access_after: 0x80,  // SHADER_RESOURCE
                layout_before: 4,
                layout_after: 5,
                resource: std::ptr::null(),
                subresources: [0; 6],
                flags: 0,
            },
            TitleTextureBarrier {
                sync_before: 0x40,
                sync_after: 0x10,
                access_before: 0x8,
                access_after: 0x80,
                layout_before: 4,
                layout_after: 5,
                resource: std::ptr::null(),
                subresources: [0; 6],
                flags: 0,
            },
        ];
        let group = TitleBarrierGroup {
            kind: 1,
            num: 2,
            ptr: tex_rt_to_srv.as_ptr().cast(),
        };
        match pack_barrier_groups(1, (&raw const group).cast()) {
            PackedGroups::Narrow(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].kind, 0);
                assert_eq!(items[0].sync_before, 0x40);
                assert_eq!(items[0].sync_after, 0x10);
            }
            _ => panic!("expected deduplicated scoped global barrier for RTV -> SRV"),
        }

        let tex_read_to_read = TitleTextureBarrier {
            sync_before: 0x10,   // PIXEL_SHADING
            sync_after: 0x200,   // COPY
            access_before: 0x80, // SHADER_RESOURCE
            access_after: 0x800, // COPY_SOURCE
            layout_before: 5,
            layout_after: 6,
            resource: std::ptr::null(),
            subresources: [0; 6],
            flags: 0,
        };
        let group = TitleBarrierGroup {
            kind: 1,
            num: 1,
            ptr: (&raw const tex_read_to_read).cast(),
        };
        assert!(matches!(pack_barrier_groups(1, (&raw const group).cast()), PackedGroups::Skip));

        let fake_res = 0x1234usize as This;
        let tex_uav_to_uav = TitleTextureBarrier {
            sync_before: 0x80,   // COMPUTE_SHADING
            sync_after: 0x80,    // COMPUTE_SHADING
            access_before: 0x10, // UNORDERED_ACCESS
            access_after: 0x10,  // UNORDERED_ACCESS
            layout_before: 7,
            layout_after: 7,
            resource: fake_res,
            subresources: [0; 6],
            flags: 0,
        };
        let group = TitleBarrierGroup {
            kind: 1,
            num: 1,
            ptr: (&raw const tex_uav_to_uav).cast(),
        };
        match pack_barrier_groups(1, (&raw const group).cast()) {
            PackedGroups::Narrow(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].kind, 1);
                assert_eq!(items[0].resource, fake_res);
            }
            _ => panic!("expected targeted texture UAV barrier"),
        }

        // Enhanced buffer UAV -> indirect barrier narrows to one CompactBarrier.
        let buf_uav = TitleBufferBarrier {
            sync_before: 0x80,   // COMPUTE_SHADING
            sync_after: 0x800,   // EXECUTE_INDIRECT
            access_before: 0x10, // UNORDERED_ACCESS
            access_after: 0x200, // INDIRECT_ARGUMENT
            resource: fake_res,
            offset: 0,
            size: u64::MAX,
        };
        let group = TitleBarrierGroup {
            kind: 2,
            num: 1,
            ptr: (&raw const buf_uav).cast(),
        };
        match pack_barrier_groups(1, (&raw const group).cast()) {
            PackedGroups::Narrow(items) => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].kind, 2);
                assert_eq!(items[0].sync_before, 0x80);
                assert_eq!(items[0].sync_after, 0x800);
                assert_eq!(items[0].resource, fake_res);
            }
            _ => panic!("expected narrowed buffer barrier"),
        }

        // Split sync flag is stripped; unknown bits fall back to SYNC_ALL (1).
        assert_eq!(safe_sync(0x80 | 0x8000_0000), 0x80);
        assert_eq!(safe_sync(0x0001_0000), 1);
    }

    #[test]
    fn narrow_barriers_submode_parsing() {
        assert_eq!(parse_narrow_barriers(None), NARROW_ALL);
        assert_eq!(parse_narrow_barriers(Some("")), NARROW_ALL);
        assert_eq!(parse_narrow_barriers(Some("0")), 0);
        assert_eq!(parse_narrow_barriers(Some("off")), 0);
        assert_eq!(parse_narrow_barriers(Some("none")), 0);
        assert_eq!(parse_narrow_barriers(Some("1")), NARROW_ALL);
        assert_eq!(parse_narrow_barriers(Some("all")), NARROW_ALL);
        assert_eq!(parse_narrow_barriers(Some("place")), NARROW_PLACE);
        assert_eq!(parse_narrow_barriers(Some("groups")), NARROW_GROUPS);
        assert_eq!(parse_narrow_barriers(Some("legacy")), NARROW_LEGACY);
        assert_eq!(parse_narrow_barriers(Some("sync")), NARROW_SYNC);
        assert_eq!(parse_narrow_barriers(Some("place, sync")), NARROW_PLACE | NARROW_SYNC);
        assert_eq!(parse_narrow_barriers(Some("GROUPS+legacy")), NARROW_GROUPS | NARROW_LEGACY);
    }
}
