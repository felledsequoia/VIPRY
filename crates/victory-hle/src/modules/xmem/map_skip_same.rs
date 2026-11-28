//! Skip unmap + remap in `XMemMapPhysicalPages` when the exact same physical
//! pages are already mapped at the same address (`VICTORY_MAP_SKIP_SAME=1`,
//! off by default).

use std::sync::Arc;

use super::{PAGE, Physical, Slice};

/// Whether `VICTORY_MAP_SKIP_SAME=1` is enabled (off by default).
pub(super) fn on() -> bool {
    #[cfg(all(windows, feature = "diagnostics"))]
    if let Some(on) = victory_gpu::switched("VICTORY_MAP_SKIP_SAME") {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MAP_SKIP_SAME").is_some_and(|v| v == "1"))
}

/// Returns `true` if every requested slice in `slices` is already mapped at
/// `base + i * PAGE` in `physical`.
pub(super) fn already_mapped(physical: &Physical, base: usize, slices: &[Option<Slice>]) -> bool {
    slices.iter().enumerate().all(|(i, want)| {
        let Some(want) = want else {
            return false;
        };
        physical.slice_at(base + i * PAGE).is_some_and(|cur| {
            Arc::ptr_eq(&cur.section, &want.section) && cur.index == want.index
        })
    })
}
