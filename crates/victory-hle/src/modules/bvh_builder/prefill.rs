//! Conservative CPU prefill for ray-tracing compacted-size readback slots
//! (`VICTORY_BVH_PREFILL_SIZE`).
//!
//! The title reads the 8-byte postbuild compacted-size slot on the CPU one to
//! two frames after recording a build, without waiting on a per-build fence.
//! When GPU postbuild writes land late, the slot still holds 0 or a stale
//! value from an earlier structure, causing overlapping compacted copies.
//!
//! When enabled, this module writes the 256-byte-aligned uncompacted
//! `PrebuildInfo.result` size (already computed on the CPU in `extents()`)
//! into the postbuild slot at build time with zero GPU stall. If the GPU
//! postbuild shader finishes before the title reads the slot, it overwrites
//! this conservative upper bound with the exact compacted size; otherwise the
//! title allocates enough room so structures never overlap. Off by default.

use std::sync::OnceLock;

/// Whether `VICTORY_BVH_PREFILL_SIZE` is enabled.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let enabled = std::env::var("VICTORY_BVH_PREFILL_SIZE")
            .ok()
            .is_none_or(|v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"));
        if enabled {
            tracing::info!("VICTORY_BVH_PREFILL_SIZE enabled: prefilling BVH compacted-size slots from prebuild info");
        }
        enabled
    })
}

/// Conservative upper bound for a compacted ray-tracing structure, rounded up
/// to the 256-byte alignment required for acceleration structures.
#[inline]
pub(super) fn conservative_size(uncompacted: u64) -> u64 {
    if uncompacted == 0 {
        0
    } else {
        uncompacted.saturating_add(255) & !255
    }
}

/// Writes the conservative compacted size into the title's 8-byte postbuild
/// slot if `VICTORY_BVH_PREFILL_SIZE` is enabled.
pub(super) fn write_if_enabled(slot: u64, uncompacted: u64) {
    if !on() || slot == 0 {
        return;
    }
    let size = conservative_size(uncompacted);
    if size == 0 {
        return;
    }
    write_u64_safe(slot, size);
}

#[cfg(windows)]
fn write_u64_safe(address: u64, value: u64) {
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    let mut written: usize = 0;
    // SAFETY: `WriteProcessMemory` validates the target range and fails
    // cleanly without faulting if the title address is unmapped or read-only.
    unsafe {
        let _ = WriteProcessMemory(
            GetCurrentProcess(),
            address as *mut std::ffi::c_void,
            (&raw const value).cast(),
            size_of::<u64>(),
            &raw mut written,
        );
    }
}

#[cfg(not(windows))]
fn write_u64_safe(_address: u64, _value: u64) {}

#[cfg(test)]
mod tests {
    use super::conservative_size;

    #[test]
    fn zero_stays_zero() {
        assert_eq!(conservative_size(0), 0);
    }

    #[test]
    fn aligns_up_to_256() {
        assert_eq!(conservative_size(1), 256);
        assert_eq!(conservative_size(256), 256);
        assert_eq!(conservative_size(257), 512);
        assert_eq!(conservative_size(4096), 4096);
    }
}
