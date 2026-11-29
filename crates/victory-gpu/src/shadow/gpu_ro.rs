//! Title memory the GPU only reads (`VICTORY_GPU_RO_SKIP`, on; `=0` off).
//!
//! The title asks for some memory with read-only GPU page protection
//! (`PAGE_GRAPHICS_READONLY` / `_EXECUTE` / `_EXECUTE_READ`, without a
//! writable bit): on the console the GPU's MMU forbids shader stores there.
//! The world's 174 MB heap is one placed buffer over a 27 MB constant ring the
//! CPU writes and 147 MB of pools shaders write, with one raw UAV over all of
//! it. Declaring the ring as written by shaders made CPU fills of upload memory
//! from it wait for flights or go to the card. `Shadow::shader_writes` declares
//! a UAV's range without those parts.
//!
//! The ranges are sorted, merged, disjoint `[start, end)` intervals, noted by
//! `xmem` from the protection the title asks for.
//!
//! Ported from kyo/kyokyotosh 07ed902dd1c2d7c78353fe9ac302c03bd76ff5f5 (GPL-3.0)
//! after trustno1-coder/VIctory-NVIDIA 62312dfd, 33a9ee74, 05750553;
//! reimplemented without the `VICTORY_GPU_RO_CHECK` warnings.

use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};

use super::Shadow;
use crate::host::HostList;
use std::sync::Arc;

static GPU_READONLY: RwLock<Vec<(u64, u64)>> = RwLock::new(Vec::new());

/// Lowest start and highest end of [`GPU_READONLY`] (both 0 when empty): a
/// lock-free first look for the hot shader write declarations.
static BOUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Bytes of shader write declarations left out since the last frame line.
pub(crate) static GPU_RO_LEFT: AtomicU64 = AtomicU64::new(0);

fn update_bounds(all: &[(u64, u64)]) {
    let (lo, hi) = match (all.first(), all.last()) {
        (Some(&(first, _)), Some(&(_, last))) => (first, last),
        _ => (0, 0),
    };
    BOUNDS[0].store(lo, Ordering::Relaxed);
    BOUNDS[1].store(hi, Ordering::Relaxed);
}

/// Whether shader UAV write declarations leave out GPU-read-only memory.
pub(crate) fn skip() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_GPU_RO_SKIP").is_none_or(|v| v != "0"))
}

/// The title asked for `[at, at + len)` GPU-read-only.
pub fn title_memory_gpu_readonly(at: usize, len: usize) {
    let start = at as u64;
    let Some(end) = start.checked_add(len as u64) else {
        return;
    };
    if len == 0 {
        return;
    }
    let mut all = GPU_READONLY.write().unwrap_or_else(|e| e.into_inner());
    let mut merged = Vec::with_capacity(all.len() + 1);
    let mut inserted = false;
    let (mut from, mut to) = (start, end);
    for &(a, b) in all.iter() {
        if b < from {
            merged.push((a, b));
        } else if a > to {
            if !inserted {
                merged.push((from, to));
                inserted = true;
            }
            merged.push((a, b));
        } else {
            from = from.min(a);
            to = to.max(b);
        }
    }
    if !inserted {
        merged.push((from, to));
    }
    *all = merged;
    update_bounds(&all);
    drop(all);
    tracing::info!(
        start = format_args!("{start:#x}"),
        len = format_args!("{len:#x}"),
        "GPU-read-only title memory noted (VICTORY_GPU_RO_SKIP={})",
        u8::from(skip())
    );
}

/// `[at, at + len)` is no longer GPU-read-only (a larger interval holding it
/// is split).
pub fn title_memory_gpu_writable(at: usize, len: usize) {
    if len == 0 {
        return;
    }
    let start = at as u64;
    let end = start.saturating_add(len as u64);
    if BOUNDS[1].load(Ordering::Relaxed) <= start || BOUNDS[0].load(Ordering::Relaxed) >= end {
        return;
    }
    let mut all = GPU_READONLY.write().unwrap_or_else(|e| e.into_inner());
    let mut next = Vec::with_capacity(all.len() + 1);
    for &(a, b) in all.iter() {
        if b <= start || a >= end {
            next.push((a, b));
        } else {
            if a < start {
                next.push((a, start));
            }
            if b > end {
                next.push((end, b));
            }
        }
    }
    *all = next;
    update_bounds(&all);
}

/// Whether a GPU-read-only interval ends past `at` (lock-free).
pub(crate) fn has_from(at: usize) -> bool {
    BOUNDS[1].load(Ordering::Relaxed) > at as u64
}

/// The title let go of `[at, at + len)`: GPU-read-only intervals in it are
/// forgotten. `len` 0 (the extent is unknown): the interval starting at `at`.
pub(crate) fn freed(at: usize, len: usize) {
    let start = at as u64;
    if BOUNDS[1].load(Ordering::Relaxed) <= start {
        return;
    }
    if len != 0 {
        title_memory_gpu_writable(at, len);
        return;
    }
    let mut all = GPU_READONLY.write().unwrap_or_else(|e| e.into_inner());
    let before = all.len();
    all.retain(|&(a, _)| a != start);
    if all.len() != before {
        update_bounds(&all);
    }
}

/// Whether `[at, at + len)` lies wholly inside one noted GPU-read-only interval.
pub(crate) fn covered(at: usize, len: usize) -> bool {
    let (start, Some(end)) = (at as u64, (at as u64).checked_add(len as u64)) else {
        return false;
    };
    if len == 0 || BOUNDS[1].load(Ordering::Relaxed) < end || BOUNDS[0].load(Ordering::Relaxed) > start {
        return false;
    }
    let all = GPU_READONLY.read().unwrap_or_else(|e| e.into_inner());
    let i = all.partition_point(|&(_, b)| b <= start);
    all.get(i).is_some_and(|&(a, b)| a <= start && end <= b)
}

/// `[start, start + len)` without its GPU-read-only parts: `None` when it has
/// none (no allocation), else the GPU-writable ranges left (perhaps none).
fn writable_subranges(start: u64, len: u64) -> Option<Vec<(u64, u64)>> {
    let end = start.saturating_add(len);
    if len == 0 || BOUNDS[1].load(Ordering::Relaxed) <= start || BOUNDS[0].load(Ordering::Relaxed) >= end {
        return None;
    }
    let all = GPU_READONLY.read().unwrap_or_else(|e| e.into_inner());
    let mut i = all.partition_point(|&(_, b)| b <= start);
    if all.get(i).is_none_or(|&(a, _)| a >= end) {
        return None;
    }
    let mut out = Vec::new();
    let mut cursor = start;
    while let Some(&(a, b)) = all.get(i) {
        if a >= end {
            break;
        }
        if a > cursor {
            out.push((cursor, a));
        }
        cursor = cursor.max(b.min(end));
        if cursor >= end {
            break;
        }
        i += 1;
    }
    if cursor < end {
        out.push((cursor, end));
    }
    Some(out)
}

impl Shadow {
    /// `Shadow::gpu_writes` for writes through an unordered-access view,
    /// declared by `pipeline` (diagnostics: `crate::host::wide_write`). Title
    /// memory the title asked for GPU-read-only is left out: shaders cannot
    /// store there on the console. Copies done on the card, whose destinations
    /// are any memory, keep `gpu_writes`.
    pub(crate) fn shader_writes(self: &Arc<Self>, list: &HostList, address: u64, len: u64, pipeline: usize) {
        #[cfg(not(feature = "diagnostics"))]
        let _ = pipeline;
        let ranges = if skip() { writable_subranges(address, len.min(self.left(address))) } else { None };
        let Some(ranges) = ranges else {
            #[cfg(feature = "diagnostics")]
            crate::host::wide_write(address, len, pipeline);
            self.gpu_writes(list, address, len);
            return;
        };
        let kept: u64 = ranges.iter().map(|&(a, b)| b - a).sum();
        GPU_RO_LEFT.fetch_add(len.min(self.left(address)) - kept, Ordering::Relaxed);
        for (a, b) in ranges {
            #[cfg(feature = "diagnostics")]
            crate::host::wide_write(a, b - a, pipeline);
            self.gpu_writes(list, a, b - a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_only_prefix_is_left_out_and_the_rest_kept() {
        let base = 0x7e10_0000_0000usize;
        let (ro, rw) = (0x0100_0000usize, 0x09e0_0000usize);
        let total = (ro + rw) as u64;
        title_memory_gpu_readonly(base, ro);
        assert_eq!(writable_subranges(base as u64, total), Some(vec![((base + ro) as u64, base as u64 + total)]));
        assert_eq!(writable_subranges((base + ro) as u64, rw as u64), None);
        freed(base, ro + rw);
        assert_eq!(writable_subranges(base as u64, total), None);
    }

    #[test]
    fn covered_means_inside_one_interval() {
        let base = 0x7e30_0000_0000usize;
        title_memory_gpu_readonly(base + 0x1_0000, 0x4_0000);
        assert!(covered(base + 0x1_0000, 0x4_0000));
        assert!(covered(base + 0x2_0000, 0x1000));
        assert!(!covered(base, 0x2_0000));
        assert!(!covered(base + 0x3_0000, 0x4_0000));
        assert!(!covered(base + 0x1_0000, 0));
        freed(base, 0x10_0000);
    }

    #[test]
    fn holes_split_and_ranges_join() {
        let base = 0x7e20_0000_0000usize;
        title_memory_gpu_readonly(base + 0x2_0000, 0x3_0000);
        assert_eq!(writable_subranges((base + 0x2_0000) as u64, 0x3_0000), Some(vec![]));
        assert_eq!(
            writable_subranges(base as u64, 0x8_0000),
            Some(vec![(base as u64, (base + 0x2_0000) as u64), ((base + 0x5_0000) as u64, (base + 0x8_0000) as u64)])
        );
        title_memory_gpu_readonly(base + 0x5_0000, 0x1_0000);
        title_memory_gpu_writable(base + 0x3_0000, 0x1_0000);
        assert_eq!(writable_subranges((base + 0x3_0000) as u64, 0x1_0000), None);
        freed(base + 0x2_0000, 0);
        freed(base, 0x10_0000);
    }
}
