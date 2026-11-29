//! Tracks per-structure ray-tracing compacted-size readback slots across
//! staging copies (`VICTORY_BVH_SLOT_TRACK`, on by default).
//!
//! Static analysis of batched ray-tracing builds (`0x02490110`) shows that
//! `PostbuildDesc.dest` does not point directly to a per-structure readback
//! buffer. Instead, the postbuild shader writes into a shared staging buffer
//! (`base + i * stride`), and the title immediately records a `CopyBufferRegion`
//! (8 or 16 bytes) from that staging slot into each structure's dedicated
//! readback buffer.
//!
//! Because later batches overwrite the shared staging buffer before
//! `CopyRaytracingAccelerationStructure` runs 1–2 frames later, reading the
//! staging address returns another structure's compacted size. Watching small
//! `CopyBufferRegion` copies from known staging slots remaps each structure to
//! its true per-structure readback address. Disable with
//! `VICTORY_BVH_SLOT_TRACK=0`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const MAX_ENTRIES: usize = 1 << 16;

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_BVH_SLOT_TRACK").is_none_or(|v| v != "0"))
}

#[derive(Default)]
struct Tracker {
    /// Staging slot address -> structure build destination address.
    pending_staging: HashMap<u64, u64>,
    /// Structure build destination address -> resolved per-structure readback address.
    resolved: HashMap<u64, u64>,
}

impl Tracker {
    fn register(&mut self, build_dest: u64, staging_slot: u64) {
        if build_dest == 0 || staging_slot == 0 {
            return;
        }
        if self.pending_staging.len() >= MAX_ENTRIES {
            self.pending_staging.clear();
        }
        if self.resolved.len() >= MAX_ENTRIES {
            self.resolved.clear();
        }
        self.pending_staging.insert(staging_slot, build_dest);
        self.resolved.insert(build_dest, staging_slot);
    }

    fn on_copy(&mut self, dst_va: u64, src_va: u64, len: usize) -> bool {
        if !(len == 8 || len == 16) || dst_va == 0 || src_va == 0 {
            return false;
        }
        if let Some(build_dest) = self.pending_staging.remove(&src_va) {
            self.resolved.insert(build_dest, dst_va);
            return true;
        }
        false
    }

    fn resolve(&self, build_dest: u64) -> Option<u64> {
        self.resolved.get(&build_dest).copied()
    }
}

static TRACKER: OnceLock<Mutex<Tracker>> = OnceLock::new();

fn tracker() -> &'static Mutex<Tracker> {
    TRACKER.get_or_init(|| Mutex::new(Tracker::default()))
}

/// Registers a structure build's postbuild staging slot (`PostbuildDesc.dest`).
pub fn bvh_slot_register(build_dest: u64, staging_slot: u64) {
    if !enabled() {
        return;
    }
    tracker().lock().unwrap_or_else(|e| e.into_inner()).register(build_dest, staging_slot);
}

/// Observes a `CopyBufferRegion` and remaps a pending postbuild staging slot
/// to its true per-structure readback address.
pub(crate) fn on_copy_buffer(dst_va: u64, src_va: u64, len: usize) {
    if !enabled() || !(len == 8 || len == 16) {
        return;
    }
    let _ = tracker().lock().unwrap_or_else(|e| e.into_inner()).on_copy(dst_va, src_va, len);
}

/// Returns the resolved readback address for `build_dest` (the per-structure
/// destination of the staging copy if seen, otherwise the staging slot).
pub fn bvh_slot_resolve(build_dest: u64) -> Option<u64> {
    if !enabled() {
        return None;
    }
    tracker().lock().unwrap_or_else(|e| e.into_inner()).resolve(build_dest)
}

#[cfg(test)]
mod tests {
    use super::Tracker;

    #[test]
    fn reused_staging_slot_resolves_each_structure_to_its_own_readback() {
        let mut t = Tracker::default();
        let staging = 0x10_0000_0000;
        let blas1 = 0x20_0000_1000;
        let blas2 = 0x20_0000_2000;
        let readback1 = 0x30_0000_0100;
        let readback2 = 0x30_0000_0200;

        // Batch 1 builds BLAS 1 into shared staging slot, then copies to readback1.
        t.register(blas1, staging);
        assert!(t.on_copy(readback1, staging, 8));

        // Batch 2 reuses the same staging slot for BLAS 2, then copies to readback2.
        t.register(blas2, staging);
        assert!(t.on_copy(readback2, staging, 8));

        // Both structures resolve to their own dedicated readback slots.
        assert_eq!(t.resolve(blas1), Some(readback1));
        assert_eq!(t.resolve(blas2), Some(readback2));
    }

    #[test]
    fn ignores_non_postbuild_copy_sizes() {
        let mut t = Tracker::default();
        t.register(0x20_0000_1000, 0x10_0000_0000);
        assert!(!t.on_copy(0x30_0000_0100, 0x10_0000_0000, 64));
        assert_eq!(t.resolve(0x20_0000_1000), Some(0x10_0000_0000));
    }
}
