//! Layer 1, descriptors: what the heap sync's data needs from the layer's side (`super::notify` has the map).
//!
//! The main heap of the title is made of the descriptor part (regions A and B, `ab_bytes` from its start) and the
//! constant ring after it. With the layer on, the descriptor part is told by the title's writers and is not
//! write-watched; the ring part carries constants as well as tables and stays write-watched. Reimplemented from
//! cyberclanker/victory-rhi b48a00656 (GPL-3.0).

use super::{Heap, SHADER_HEAPS, increment, notify};
use std::sync::OnceLock;

/// The write watch of a heap at its creation: all of it, unless the layer's notifications stand in for it (then
/// [`split_main_heap`] watches the ring part alone, once the title's init has said where the ring starts).
pub(super) fn watch_at_creation(placed_visible: bool, start: u64, size: u64) -> OnceLock<crate::watch::Tracked> {
    let written = OnceLock::new();
    if placed_visible
        && !notify::on()
        && let Some(t) = crate::watch::track(start as usize, size as usize, true)
    {
        let _ = written.set(t);
    }
    written
}

/// Called when the title's init returns: the descriptor records are the first `ab_bytes` of the heap holding `start`.
/// The map takes only those; the ring after them keeps the write watch (in both modes).
pub fn split_main_heap(start: u64, ab_bytes: u64) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    for &(from, end, at) in heaps.iter() {
        if !(from..end).contains(&start) {
            continue;
        }
        // SAFETY: registered heaps are live (removed when dropped, which takes the lock held here).
        let heap = unsafe { &*(at as *const Heap) };
        let (Some(notes), Some(step)) = (heap.notes, increment(heap.desc.kind)) else {
            continue;
        };
        let ab = ab_bytes.min(end - from);
        let records = (ab / u64::from(step)) as usize;
        notes.hook.split(records);
        notes.dev.split(records);
        if notify::on() {
            let ring = (from + ab, end);
            if ring.0 < ring.1
                && let Some(t) = crate::watch::track(ring.0 as usize, (ring.1 - ring.0) as usize, true)
            {
                let _ = heap.written.set(t);
            }
            notify::UNWATCHED_PAGES.fetch_add(ab / 4096, std::sync::atomic::Ordering::Relaxed);
        }
        eprintln!(
            "VIctory: layer 1: the main heap has {records} descriptor records ({ab:#x} bytes); the ring after it stays write-watched"
        );
    }
}
