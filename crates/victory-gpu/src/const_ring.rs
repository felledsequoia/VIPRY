//! The title's constant ring is memory shaders never write (`VICTORY_LAYER_RING`, on; `0` off; `check`).
//!
//! The title's per-draw constants are suballocated from one ring in its 174 MB world heap. The heap is one placed
//! buffer with one raw UAV over all of it, so a shader write is declared over the whole heap; the ring in it would
//! then count as written by shaders, and every fill of upload memory read from it (one small fill a frame, at a new
//! place each time) would wait for the flights' shader writes (120-170 ms a frame on a GTX 970, from
//! cyberclanker/victory-rhi's measurement; plan Step 2).
//!
//! What the title's init does (`0x1E86440`, found by reading `title.exe`, RVAs): four pieces are carved from one
//! placeholder; the second, the ring, is made with `XMemVirtualAlloc(ring, bytes, MEM_REPLACE_PLACEHOLDER | ..., 0x27,
//! 0x8404)`: `PAGE_GRAPHICS_EXECUTE_READ`, so the GPU may read and never write it. `xmem` tells that to
//! [`crate::shadow::title_memory_gpu_readonly`] and the shader write declarations leave it out (`gpu_ro`,
//! `VICTORY_GPU_RO_SKIP`). This module is the second way to the same fact: when init has returned, the layer names the
//! ring (`[0x75DF140]` its start, `[0x75DF148]` its end), and if the protection path did not leave it GPU-read-only
//! (a later re-commit of the pages, another build of the title), it is declared here. In `check` mode nothing is
//! declared; the log says whether the protection path had.
//!
//! The ring is not moved to host upload memory: the card reads title memory through our copies at the title's own
//! addresses (GPU address = CPU address), so the title's ring base `[0x75DF138]` equals its CPU base `[0x75DF140]`
//! and the delta `[0x75DF1B8]` of its constant writers (`0x4D9F510` and the 60 other sites, in `victory-rhi`'s
//! `layer_ring`) cancels out. What stays: a fill still copies a constant block from title memory; it no longer
//! waits for the card.

/// How the ring stands after [`declare`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Declared {
    /// The title's protection path had already left it GPU-read-only.
    Already,
    /// Declared GPU-read-only here.
    Now,
    /// Not GPU-read-only, and not declared (`apply` was false, or the skip of GPU-read-only memory is off).
    Not,
}

/// The ring `[start, start + bytes)` of the title's constants is memory the GPU only reads. With `apply` false only
/// the state is reported (`check` mode).
pub fn declare(start: usize, bytes: usize, apply: bool) -> Declared {
    if bytes == 0 {
        return Declared::Not;
    }
    if crate::shadow::gpu_readonly_covered(start, bytes) {
        return Declared::Already;
    }
    if !apply || !crate::shadow::gpu_ro_skip() {
        return Declared::Not;
    }
    crate::title_memory_gpu_readonly(start, bytes);
    Declared::Now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_noted_by_protection_is_already() {
        let at = 0x7e40_0000_0000usize;
        crate::title_memory_gpu_readonly(at, 0x40_0000);
        assert_eq!(declare(at, 0x40_0000, true), Declared::Already);
        crate::title_memory_gpu_writable(at, 0x40_0000);
    }

    #[test]
    fn a_ring_not_noted_is_declared_unless_checking() {
        let at = 0x7e50_0000_0000usize;
        assert_eq!(declare(at, 0x10_0000, false), Declared::Not);
        assert_eq!(declare(at, 0x10_0000, true), Declared::Now);
        assert_eq!(declare(at, 0x10_0000, true), Declared::Already);
        crate::title_memory_gpu_writable(at, 0x10_0000);
    }
}
