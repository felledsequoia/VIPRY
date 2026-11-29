//! The console's GPU page protection of the memory `XMemVirtualAlloc` hands
//! out, told to the GPU side so that shader writes are not declared over memory
//! the GPU only reads (`VICTORY_GPU_RO_SKIP`, `victory_gpu::title_memory_gpu_readonly`).
//!
//! Ported from kyo/kyokyotosh 07ed902dd1c2d7c78353fe9ac302c03bd76ff5f5 (GPL-3.0)
//! after trustno1-coder/VIctory-NVIDIA 62312dfd, 33a9ee74, 05750553.

/// `winnt.h` (GDK). `PAGE_GRAPHICS_NOACCESS` comes with `PAGE_NOACCESS` on
/// empty placeholder reservations before the title replaces their parts.
const PAGE_GRAPHICS_NOACCESS: u32 = 0x800;
const PAGE_GRAPHICS_READONLY: u32 = 0x1000;
const PAGE_GRAPHICS_READWRITE: u32 = 0x2000;
const PAGE_GRAPHICS_EXECUTE: u32 = 0x4000;
const PAGE_GRAPHICS_EXECUTE_READ: u32 = 0x8000;
const PAGE_GRAPHICS_EXECUTE_READWRITE: u32 = 0x1_0000;
const RO_MASK: u32 = PAGE_GRAPHICS_READONLY | PAGE_GRAPHICS_EXECUTE | PAGE_GRAPHICS_EXECUTE_READ;
const RW_MASK: u32 = PAGE_GRAPHICS_READWRITE | PAGE_GRAPHICS_EXECUTE_READWRITE;

/// `[at, at + size)` widened to the whole 4 KiB pages the host's protection
/// applies to.
pub(super) fn page_aligned_range(at: usize, size: usize) -> Option<(usize, usize)> {
    const HOST_PAGE: usize = 4096;
    if at == 0 || size == 0 {
        return None;
    }
    let start = at & !(HOST_PAGE - 1);
    let end = at.checked_add(size)?.checked_next_multiple_of(HOST_PAGE)?;
    Some((start, end - start))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protection {
    ReadOnly,
    /// GPU-writable, or no GPU bits at all (a plain re-commit): whatever was
    /// noted read-only there is forgotten.
    Clear,
    /// Only `PAGE_GRAPHICS_NOACCESS` (a placeholder): nothing changes.
    Keep,
}

fn classify(asked: u32) -> Protection {
    if asked & RO_MASK != 0 && asked & RW_MASK == 0 {
        Protection::ReadOnly
    } else if asked & RW_MASK != 0 || asked & (PAGE_GRAPHICS_NOACCESS | RO_MASK) == 0 {
        Protection::Clear
    } else {
        Protection::Keep
    }
}

/// Tells the GPU side which title memory shaders cannot write.
pub(super) fn note(at: usize, size: usize, asked: u32) {
    let Some((at, size)) = page_aligned_range(at, size) else {
        return;
    };
    match classify(asked) {
        Protection::ReadOnly => victory_gpu::title_memory_gpu_readonly(at, size),
        Protection::Clear => victory_gpu::title_memory_gpu_writable(at, size),
        Protection::Keep => {}
    }
}

/// A fresh reservation at `[at, at + size)`: nothing noted earlier holds.
pub(super) fn reserved(at: usize, size: usize) {
    if let Some((page_at, page_size)) = page_aligned_range(at, size) {
        victory_gpu::title_memory_gpu_writable(page_at, page_size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_protection_covers_whole_host_pages() {
        assert_eq!(page_aligned_range(0, 0x1000), None);
        assert_eq!(page_aligned_range(0x1_0000, 0), None);
        assert_eq!(page_aligned_range(0x1_0123, 1), Some((0x1_0000, 0x1000)));
        assert_eq!(page_aligned_range(0x1_0f00, 0x200), Some((0x1_0000, 0x2000)));
        assert_eq!(page_aligned_range(usize::MAX - 0x10, 0x100), None);
    }

    #[test]
    fn read_only_only_without_a_writable_bit() {
        assert_eq!(classify(0x4 | PAGE_GRAPHICS_READONLY), Protection::ReadOnly);
        assert_eq!(classify(0x4 | PAGE_GRAPHICS_EXECUTE_READ), Protection::ReadOnly);
        assert_eq!(classify(0x4 | PAGE_GRAPHICS_READWRITE), Protection::Clear);
        assert_eq!(classify(0x4 | PAGE_GRAPHICS_READONLY | PAGE_GRAPHICS_READWRITE), Protection::Clear);
        assert_eq!(classify(0x4), Protection::Clear);
        assert_eq!(classify(0x1 | PAGE_GRAPHICS_NOACCESS), Protection::Keep);
    }
}
