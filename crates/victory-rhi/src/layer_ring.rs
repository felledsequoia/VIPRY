//! Step 2, the constant ring (`VICTORY_LAYER_RING`: unset or `1` on, `0` off, `check`; `docs/rhi-replacement-plan.md`,
//! "Step 2"). Found by reading `title.exe` (RVAs of the retail build checked here), written down for the next step.
//!
//! **Carving** `0x1E86440(a, b, ring, d, e)` (called from `0x2478440` with sizes the title chose): one placeholder
//! `XMemVirtualAlloc` (`0x5F3FCC0`) of `a + b + ring + d + e` bytes, split by `VirtualFree(.., MEM_PRESERVE_PLACEHOLDER)`
//! into five consecutive parts, each then replaced with `XMemVirtualAlloc(part, size, 0x20406000, 0x27, protection)`:
//! - `[0x75DF188]` the start of parts A and B (descriptor memory; `[0x75DF190]` = `a + b`), protections `0x1004`
//!   and `0x1404` (GPU read-only);
//! - `[0x75DF140]` = `[0x75DF138]` the **ring**, `ring` bytes, protection `0x8404` (`PAGE_GRAPHICS_EXECUTE_READ`: the
//!   GPU never writes it); `[0x75DF148]` = its end and the start of part D (`0x2404`, `[0x75DF150]` its end, the start
//!   of E with `0x2004`; the pools shaders write). The pieces are then mapped to physical pages by
//!   `XMemMapPhysicalPages` (`0x5F3FCE0`) and the whole is made one buffer (device slot `0x428`, `[0x75DF108]` its
//!   resource; `[0x75DF120]` = the ring's GPU base at the end).
//! - So the ring, `[ [0x75DF140], [0x75DF148] )`, is a part of its own, and `victory-gpu`'s `gpu_ro` already leaves it
//!   out of the shader write declarations when `xmem` notes `0x8404` (read-only). This module makes it certain.
//!
//! **Users of the ring base and the CPU-to-GPU delta** (every RIP-relative reference in the image's code to
//! `[0x75DF138]` GPU base, `[0x75DF140]` CPU base, `[0x75DF1B8]` delta base, found by a scan for the displacement,
//! 76 sites):
//! - the carver `0x1E86513`, `0x1E8651A`, `0x1E86547`, `0x1E86578`, `0x1E868B4` (copy to `[0x75DF120]`);
//! - the zeroing of the globals `0x2470F80` (ymm store over `0x75DF138..0x75DF158`), `0x2481C77`, `0x248BA61`;
//! - the delta base setter `0x247AC20(cpu_base, size, ..)`: `mov [0x75DF1B8], rcx` (`0x247AC2A`), read by
//!   `0x188466`, `0x2472E89`, `0x2474AC6`, `0x4D9D9A7`, `0x4D9F423`, `0x4D9F569`, `0x4DA9F53`, `0x4E3CC07`, `0x4EECD09`,
//!   `0x4F4380`, `0x4F45C8`, `0x517A2A8`, `0x555E576`;
//! - GPU address = `[0x75DF138] + (cpu - [0x75DF1B8])` in `0x4D9F510` (`0x4D9F569`..`0x4D9F5A1`), `0x4EECD00`,
//!   `0x517A33A`, `0x517A3D0`, `0x555E5A0`, `0x248D71A`/`0x248D7CA`, `0x37901`, `0x4C141`;
//! - argument offset = `cpu - [0x75DF140]` with resource `[0x75DF108]` (indirect arguments from the ring):
//!   `0x248CCF4`, `0x248CDBF`, `0x248D30A`, `0x248D65A`, `0x4DA8E13`, `0x4E6CDF7`, `0x555E946`; also `0x24730CC`..`0x2473174`
//!   and `0x24792F9` (the `[0x75DF148]` / `[0x75DF150]` pools and the ring in the pool setup), `0x5EB2480`, `0x5EB249C`.
//!
//! Moving the ring to host upload memory changes `[0x75DF138]` (and `[0x75DF108]`, the resource) for all of those at
//! once, which only the title's allocator can do before the carver runs. In this emulation GPU address = CPU address
//! (`[0x75DF138] == [0x75DF140]`, the delta cancels), the card reads title memory through the layer's copies, so the
//! cost of the ring is the wait, not the copy: this layer removes the wait by making sure the ring is GPU-read-only
//! (`victory_gpu::constant_ring_declare`) and does not move it. Moving it stays open: it needs the carver replaced
//! and the 76 sites above agreed with the new base.
//!
//! The call comes from layer 1's wrapper of the title's init (`0x2478440`), so it runs once, when the ring exists. The
//! globals' layout and the bytes of the carver's stores and of `0x4D9F510`'s address arithmetic are checked first; on
//! any difference nothing is declared and one line says why.

use super::Mode;

const BASE: usize = 0x75D_F000;
/// (rva, bytes expected there): `mov [0x75DF140], r15`, `mov [0x75DF138], r15`, `mov [0x75DF148], rbx`, the delta
/// base setter, and the address arithmetic of `0x4D9F510`.
const CHECKS: &[(usize, &[u8])] = &[
    (0x1E8_6513, &[0x4C, 0x89, 0x3D, 0x26, 0x8C, 0x75, 0x05]),
    (0x1E8_651A, &[0x4C, 0x89, 0x3D, 0x17, 0x8C, 0x75, 0x05]),
    (0x1E8_6547, &[0x48, 0x89, 0x1D, 0xFA, 0x8B, 0x75, 0x05]),
    (0x247_AC2A, &[0x48, 0x89, 0x0D, 0x87, 0x45, 0x16, 0x05]),
    (0x4D9_F569, &[0x4C, 0x2B, 0x35, 0x48, 0xFC, 0x83, 0x02]),
    (0x4D9_F570, &[0x48, 0x8B, 0x15, 0xC1, 0xFB, 0x83, 0x02]),
];

/// The switch.
pub fn mode() -> Mode {
    Mode::parse_default_on(std::env::var("VICTORY_LAYER_RING").ok().as_deref())
}

/// The ring `(start, bytes)` the title's globals describe, or why they do not: the GPU base equals the CPU base (the
/// delta cancels), the end lies after the start, 64 KiB aligned, at most 1 GiB.
pub fn ring_of(gpu: usize, cpu: usize, end: usize) -> Result<(usize, usize), String> {
    if cpu == 0 || end <= cpu {
        return Err(format!("the ring is not carved (start {cpu:#x}, end {end:#x})"));
    }
    if gpu != cpu {
        return Err(format!("the ring's GPU base {gpu:#x} is not its CPU base {cpu:#x}"));
    }
    if cpu & 0xFFFF != 0 || end & 0xFFFF != 0 || end - cpu > 1 << 30 {
        return Err(format!("the ring {cpu:#x}..{end:#x} is not 64 KiB aligned or is over 1 GiB"));
    }
    Ok((cpu, end - cpu))
}

/// Declares the ring GPU-read-only once the title's init has made it. `base` is the title image's address; `read`
/// reads the title's memory (a function, for tests).
pub(super) fn after_init(base: usize, read8: impl Fn(usize) -> usize, bytes_at: impl Fn(usize, usize) -> Vec<u8>) {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    for &(rva, expected) in CHECKS {
        if bytes_at(base + rva, expected.len()) != expected {
            eprintln!("VIctory: constant ring layer (VICTORY_LAYER_RING) not applied: the bytes at {rva:#x} are not the expected ones (another build of the title)");
            return;
        }
    }
    let (gpu, cpu, end) = (read8(base + BASE + 0x138), read8(base + BASE + 0x140), read8(base + BASE + 0x148));
    let (start, bytes) = match ring_of(gpu, cpu, end) {
        Ok(r) => r,
        Err(why) => {
            eprintln!("VIctory: constant ring layer (VICTORY_LAYER_RING) not applied: {why}");
            return;
        }
    };
    let how = victory_gpu::constant_ring_declare(start, bytes, mode == Mode::On);
    eprintln!(
        "VIctory: constant ring layer (VICTORY_LAYER_RING={}): ring {start:#x}..{:#x} ({} KiB): {}",
        if mode == Mode::Check { "check" } else { "on" },
        start + bytes,
        bytes >> 10,
        match how {
            victory_gpu::ConstantRing::Already => "already GPU-read-only through the title's protection (fills do not wait for shader writes)",
            victory_gpu::ConstantRing::Now => "declared GPU-read-only here; the protection path had not (fills do not wait for shader writes)",
            victory_gpu::ConstantRing::Not => "NOT GPU-read-only (check mode, or VICTORY_GPU_RO_SKIP=0): fills of it still wait for shader writes",
        }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_must_be_one_aligned_piece_with_equal_bases() {
        assert_eq!(ring_of(0x1_0000_0000, 0x1_0000_0000, 0x1_01B0_0000), Ok((0x1_0000_0000, 0x1B0_0000)));
        assert!(ring_of(0, 0, 0).is_err());
        assert!(ring_of(0x2_0000_0000, 0x1_0000_0000, 0x1_0010_0000).is_err());
        assert!(ring_of(0x1_0000_0000, 0x1_0000_0000, 0x1_0000_1000).is_err());
        assert!(ring_of(0x1_0000_0000, 0x1_0000_0000, 0x1_0000_0000).is_err());
    }
}
