//! The barriers of a copy at its place in a list ([`super::place`]),
//! narrowed to the buffers the copy reads and writes
//! (`VICTORY_NARROW_BARRIERS`, sub-mode `place`; see `crate::list::narrow`).
//!
//! `place.rs` ordered every copy with two global `SYNC_ALL` barriers (about 52
//! a frame): everything recorded so far was waited for before the copy and
//! the copy before everything after. The copy only reads its source's and
//! writes its destination's host copy, so enhanced buffer barriers on those
//! two (and on the buffer between, for a copy inside one buffer) order the
//! same bytes: before, `SYNC_ALL`/`COMMON` to `COPY`; after, `COPY` to
//! `SYNC_ALL`/`COMMON`, and the source's read ended before later writes to it.
//! Where the device has no enhanced barriers, or the list cannot take
//! them, the global wait stands.
//!
//! Ported from trustno1-coder/VIctory-NVIDIA 27890f9d1c and 5cd5faff9d
//! (GPL-3.0), reimplemented as a module of its own.

use std::sync::Arc;

use super::place::wait_for_all;
use super::*;
use crate::shadow::Shadow;

/// Whether the barriers of placed copies are narrowed on this device.
pub(super) fn active(host: &Host) -> bool {
    crate::list::narrow::narrow_place() && crate::list::narrow::enhanced_barriers(host)
}

/// Emits enhanced buffer barriers scoped only to `barriers`.
///
/// # Safety
/// `list` is open; every resource inside `barriers` is live for the list's run.
unsafe fn buffer_barriers(list: &ID3D12GraphicsCommandList, barriers: &[D3D12_BUFFER_BARRIER]) -> bool {
    let Ok(list7) = list.cast::<ID3D12GraphicsCommandList7>() else {
        return false;
    };
    let group = [D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_BUFFER,
        NumBarriers: barriers.len() as u32,
        Anonymous: D3D12_BARRIER_GROUP_0 {
            pBufferBarriers: barriers.as_ptr(),
        },
    }];
    // SAFETY: caller guarantees open list and live buffer resources.
    unsafe { list7.Barrier(&group) };
    crate::list::narrow::NARROW_STATS[0].fetch_add(barriers.len() as u64, Ordering::Relaxed);
    true
}

fn buf_barrier(
    resource: &ID3D12Resource,
    sync_before: D3D12_BARRIER_SYNC,
    sync_after: D3D12_BARRIER_SYNC,
    access_before: D3D12_BARRIER_ACCESS,
    access_after: D3D12_BARRIER_ACCESS,
) -> D3D12_BUFFER_BARRIER {
    D3D12_BUFFER_BARRIER {
        SyncBefore: sync_before,
        SyncAfter: sync_after,
        AccessBefore: access_before,
        AccessAfter: access_after,
        pResource: std::mem::ManuallyDrop::new(Some(resource.clone())),
        Offset: 0,
        Size: u64::MAX,
    }
}

/// Emits `barriers` and releases the clones in them; `false` if the list
/// took none.
///
/// # Safety
/// As [`buffer_barriers`].
unsafe fn emit(list: &ID3D12GraphicsCommandList, mut barriers: Vec<D3D12_BUFFER_BARRIER>) -> bool {
    // SAFETY: the caller's.
    let ok = unsafe { buffer_barriers(list, &barriers) };
    for b in &mut barriers {
        // SAFETY: each entry was made with `ManuallyDrop::new(Some(resource.clone()))` once.
        unsafe { std::mem::ManuallyDrop::drop(&mut b.pResource) };
    }
    ok
}

/// In front of a copy from `own` (the source's host copy, if shaders write
/// it) to `to`: the source is read, the destination written, after all that
/// came before.
///
/// # Safety
/// An open list; live buffers.
pub(super) unsafe fn before_copy(host: &Host, list: &ID3D12GraphicsCommandList, narrow: bool, own: Option<&Arc<Shadow>>, to: &Shadow) {
    use windows::Win32::Graphics::Direct3D12::*;
    if !narrow {
        // SAFETY: the caller's.
        return unsafe { wait_for_all(host, list) };
    }
    let mut pre = Vec::with_capacity(2);
    let sync = |b: &ID3D12Resource, access| buf_barrier(b, D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COMMON, access);
    match own {
        Some(from) if from.buffer.as_raw() == to.buffer.as_raw() => pre.push(sync(&to.buffer, D3D12_BARRIER_ACCESS_COPY_SOURCE)),
        Some(from) => {
            pre.push(sync(&from.buffer, D3D12_BARRIER_ACCESS_COPY_SOURCE));
            pre.push(sync(&to.buffer, D3D12_BARRIER_ACCESS_COPY_DEST));
        }
        None => pre.push(sync(&to.buffer, D3D12_BARRIER_ACCESS_COPY_DEST)),
    }
    // SAFETY: the caller's.
    if !unsafe { emit(list, pre) } {
        // SAFETY: the caller's.
        unsafe { wait_for_all(host, list) };
    }
}

/// Between the two copies of a copy inside one buffer: `between` was written,
/// is read next, and the destination is written.
///
/// # Safety
/// An open list; live buffers.
pub(super) unsafe fn through_between(host: &Host, list: &ID3D12GraphicsCommandList, narrow: bool, between: &ID3D12Resource, to: &Shadow) {
    use windows::Win32::Graphics::Direct3D12::*;
    if narrow {
        let mid = vec![
            buf_barrier(between, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_ACCESS_COPY_SOURCE),
            buf_barrier(&to.buffer, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_SOURCE, D3D12_BARRIER_ACCESS_COPY_DEST),
        ];
        // SAFETY: the caller's.
        if unsafe { emit(list, mid) } {
            return;
        }
    }
    // SAFETY: the caller's.
    unsafe {
        list.ResourceBarrier(&[transition(between, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        wait_for_all(host, list);
    }
}

/// After a copy to `to` from `own`: what follows sees the destination, and
/// later writes to the source come after the copy's read.
///
/// # Safety
/// An open list; live buffers.
pub(super) unsafe fn after_copy(host: &Host, list: &ID3D12GraphicsCommandList, narrow: bool, own: Option<&Arc<Shadow>>, to: &Shadow) {
    use windows::Win32::Graphics::Direct3D12::*;
    if !narrow {
        // SAFETY: the caller's.
        return unsafe { wait_for_all(host, list) };
    }
    let mut post = Vec::with_capacity(2);
    post.push(buf_barrier(&to.buffer, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_ACCESS_COMMON));
    // Later writes to the source come after this copy has read it (WAR).
    if let Some(from) = own
        && from.buffer.as_raw() != to.buffer.as_raw()
    {
        post.push(buf_barrier(&from.buffer, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COPY_SOURCE, D3D12_BARRIER_ACCESS_COMMON));
    }
    // SAFETY: the caller's.
    if !unsafe { emit(list, post) } {
        // SAFETY: the caller's.
        unsafe { wait_for_all(host, list) };
    }
}

/// For a copy into a texture (`place_source`): `from` is read after all that
/// came before, into `between`, which is read next; later writes to `from`
/// come after.
///
/// # Safety
/// An open list; live buffers, a copy of `len` bytes at `offset` follows `first`'s barrier
/// and is done by `copy`.
pub(super) unsafe fn source_copy(
    host: &Host,
    list: &ID3D12GraphicsCommandList,
    narrow: bool,
    from: &Shadow,
    between: &ID3D12Resource,
    copy: impl FnOnce(),
) {
    use windows::Win32::Graphics::Direct3D12::*;
    if !narrow {
        // SAFETY: the caller's.
        unsafe {
            wait_for_all(host, list);
            copy();
            list.ResourceBarrier(&[transition(between, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            wait_for_all(host, list);
        }
        return;
    }
    let pre = vec![buf_barrier(&from.buffer, D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_ACCESS_COPY_SOURCE)];
    // SAFETY: the caller's.
    if !unsafe { emit(list, pre) } {
        // SAFETY: the caller's.
        unsafe { wait_for_all(host, list) };
    }
    copy();
    let post = vec![
        buf_barrier(between, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_DEST, D3D12_BARRIER_ACCESS_COPY_SOURCE),
        // Later writes to the source come after this copy has read it (WAR).
        buf_barrier(&from.buffer, D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COPY_SOURCE, D3D12_BARRIER_ACCESS_COMMON),
    ];
    // SAFETY: the caller's.
    if !unsafe { emit(list, post) } {
        // SAFETY: the caller's.
        unsafe {
            list.ResourceBarrier(&[transition(between, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            wait_for_all(host, list);
        }
    }
}
