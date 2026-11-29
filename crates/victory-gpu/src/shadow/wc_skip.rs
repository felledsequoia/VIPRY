//! Policy for skipping GPU-to-CPU write-back on large write-combined title
//! memory pools (`VICTORY_WC_NO_BACK`, `VICTORY_WC_NO_BACK_MIN_KB`).
//!
//! Static analysis of memory init (`0x01e1cf60`) shows the title allocates its
//! main 2.2 GiB (Series X) / 1.28 GiB (Series S) GPU buffer pool with
//! write-combined protection (`0x2404`). Reads from write-combined memory are
//! uncached on the console, so CPU readbacks live in cacheable pools (`0x22004`)
//! or small dedicated buffers (< 1 MiB, such as exposure readbacks).
//!
//! Enabling write-back skip by default for write-combined buffers `>= 1 MiB`
//! eliminates hundreds of MB/frame of GPU compare, hash, and readback work
//! while preserving small readback buffers. Turn off with `VICTORY_WC_NO_BACK=0`
//! or override the threshold with `VICTORY_WC_NO_BACK_MIN_KB=<kb>`.

use std::sync::OnceLock;

/// Default minimum buffer size (1 MiB) below which write-combined buffers
/// still perform GPU-to-CPU write-back (protects small readbacks such as
/// exposure).
pub(super) const DEFAULT_MIN_KB: u64 = 1024;

/// Whether GPU-to-CPU write-back skip is enabled for large write-combined
/// copies (on by default; disable with `VICTORY_WC_NO_BACK=0`).
pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("VICTORY_WC_NO_BACK").is_none_or(|v| v != "0");
        if on {
            tracing::info!(
                min_kb = min_bytes() / 1024,
                "VICTORY_WC_NO_BACK enabled: skipping GPU write-back on large write-combined buffers"
            );
        }
        on
    })
}

/// Minimum buffer size in bytes for [`enabled`] to skip write-back
/// (`VICTORY_WC_NO_BACK_MIN_KB`; defaults to [`DEFAULT_MIN_KB`]).
pub(super) fn min_bytes() -> u64 {
    static MIN: OnceLock<u64> = OnceLock::new();
    *MIN.get_or_init(|| {
        std::env::var("VICTORY_WC_NO_BACK_MIN_KB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_MIN_KB)
            .saturating_mul(1024)
    })
}

/// Pure helper for unit tests.
#[cfg(test)]
fn should_skip(on: bool, len: u64, min_bytes: u64) -> bool {
    on && len >= min_bytes
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_MIN_KB, should_skip};

    #[test]
    fn default_threshold_keeps_small_readbacks_and_skips_large_pools() {
        let min = DEFAULT_MIN_KB * 1024;
        assert!(!should_skip(true, 4096, min));
        assert!(!should_skip(true, 512 * 1024, min));
        assert!(should_skip(true, 1024 * 1024, min));
        assert!(should_skip(true, 2200 * 1024 * 1024, min));
    }

    #[test]
    fn disabled_never_skips() {
        let min = DEFAULT_MIN_KB * 1024;
        assert!(!should_skip(false, 2200 * 1024 * 1024, min));
    }
}
