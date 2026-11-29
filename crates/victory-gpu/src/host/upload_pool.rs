//! Pooled transient upload and write-back staging buffers across list resets
//! (`VICTORY_UPLOAD_POOL=1`; off by default).
//!
//! Reimplemented from an external GPL-3.0 fork (commit `fffe728`): bucket a list's
//! small upload buffers and give them to the next list instead of freeing and
//! mapping fresh ones, and create CPU-visible transient buffers resident so
//! their per-buffer `MakeResident` and mapping-fence waits are skipped. With
//! the switch off, every path in `host.rs` is unchanged.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::{Chunk, Host, Spare, host, keep_freed};

/// Upload buffers (`D3D12_HEAP_TYPE_UPLOAD`) no list holds now.
static UPLOAD_SPARE: Mutex<Spare<Chunk>> = Mutex::new(Spare::new());
/// Write-back staging buffers (`D3D12_HEAP_TYPE_CUSTOM`) no list holds now.
static SHARED_SPARE: Mutex<Spare<Chunk>> = Mutex::new(Spare::new());

const UPLOAD_SPARE_MOST: u64 = 128 << 20;
const UPLOAD_SPARE_KEPT: u64 = 256 << 20;
const MIN_POOLED_UPLOAD: u64 = 64 << 10;
const MAX_POOLED_UPLOAD: u64 = 16 << 20;

/// Whether transient list uploads are pooled across list resets.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_UPLOAD_POOL")
}

/// Whether transient CPU-visible buffers skip the residency and mapping waits.
pub(crate) fn residency_skip() -> bool {
    on()
}

/// The bucket a transient upload of `size` bytes goes into, if it is small
/// enough to pool at all.
pub(crate) fn bucket(size: u64) -> Option<u64> {
    if size > MAX_POOLED_UPLOAD {
        return None;
    }
    Some(size.max(MIN_POOLED_UPLOAD).next_power_of_two())
}

/// The bytes of pooled uploads kept while host memory is not pressured.
fn kept_limit() -> u64 {
    if crate::residency::critical_commit() || crate::residency::pressured() {
        0
    } else if keep_freed() && !crate::residency::limited_host_ram() {
        UPLOAD_SPARE_KEPT
    } else {
        UPLOAD_SPARE_MOST
    }
}

/// The pool of transient upload buffers.
pub(crate) fn uploads() -> &'static Mutex<Spare<Chunk>> {
    &UPLOAD_SPARE
}

/// The pool of write-back staging buffers.
pub(crate) fn shared() -> &'static Mutex<Spare<Chunk>> {
    &SHARED_SPARE
}

/// A pooled buffer of `size` bytes, if one is kept and the switch is on.
pub(crate) fn take(pool: &Mutex<Spare<Chunk>>, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    if !on() {
        return None;
    }
    let chunk = pool.lock().unwrap_or_else(|e| e.into_inner()).take(size)?;
    Some((chunk.buffer, chunk.data as *mut u8))
}

/// Returns buffers a finished list held to their pool, freeing what does not
/// fit. Freed objects are dropped outside the lock.
pub(crate) fn give(pool: &Mutex<Spare<Chunk>>, items: Vec<(Chunk, u64)>) {
    if items.is_empty() {
        return;
    }
    let limit = if on() { kept_limit() } else { 0 };
    let mut freed = Vec::new();
    {
        let mut spare = pool.lock().unwrap_or_else(|e| e.into_inner());
        for (chunk, size) in items {
            if let Some(rejected) = spare.give(chunk, size, limit) {
                freed.push(rejected);
            }
        }
    }
    drop(freed);
}

/// Drops every buffer kept by `pool`, used when spare chunks are trimmed.
pub(crate) fn clear(pool: &Mutex<Spare<Chunk>>) {
    let freed = {
        let mut spare = pool.lock().unwrap_or_else(|e| e.into_inner());
        if spare.kept.is_empty() {
            return;
        }
        spare.bytes = 0;
        spare.low = 0;
        std::mem::take(&mut spare.kept)
    };
    drop(freed);
}

/// A write-back staging buffer for transient paths used only by later
/// submissions. With the switch off, the ordinary mapped buffer is made.
pub(crate) fn staging(host: &Host, size: u64) -> Option<(ID3D12Resource, *mut u8)> {
    if on() {
        host.shared_buffer_staging(size)
    } else {
        host.shared_buffer(size)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_POOLED_UPLOAD, Spare, bucket};

    #[test]
    fn upload_bucket_rounds_up_to_powers_of_two() {
        assert_eq!(bucket(0), Some(64 << 10));
        assert_eq!(bucket(4096), Some(64 << 10));
        assert_eq!(bucket(64 << 10), Some(64 << 10));
        assert_eq!(bucket((64 << 10) + 1), Some(128 << 10));
        assert_eq!(bucket(MAX_POOLED_UPLOAD), Some(MAX_POOLED_UPLOAD));
        assert_eq!(bucket(MAX_POOLED_UPLOAD + 1), None);
    }

    #[test]
    fn pooled_spares_reuse_in_last_given_first_taken_order() {
        let mut spare: Spare<u64> = Spare::new();
        assert_eq!(spare.take(128 << 10), None);
        assert_eq!(spare.give(1, 128 << 10, 256 << 10), None);
        assert_eq!(spare.give(2, 128 << 10, 256 << 10), None);
        assert_eq!(spare.give(3, 128 << 10, 256 << 10), Some(3));
        assert_eq!(spare.take(128 << 10), Some(2));
        assert_eq!(spare.take(128 << 10), Some(1));
        assert_eq!(spare.take(128 << 10), None);
    }
}
