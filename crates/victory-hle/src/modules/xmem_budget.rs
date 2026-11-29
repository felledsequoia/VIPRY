//! Memory budget and GPU-optimal usage calculation for
//! `XMemGetWorkingSetStatistics` (`VICTORY_TITLE_MEMORY_MB`).
//!
//! Static analysis of the title's memory init (`0x01e1ced0`, `0x01e1cf60`) and
//! working-set callers (`0x02474500`, `0x02215fd0`) shows that the title reads
//! `title_limit`, `title_used`, `gpu_optimal_limit`, and `gpu_optimal_used`.
//! Reporting `gpu_optimal_used` from tracked title memory (instead of 0) and
//! supporting an optional `VICTORY_TITLE_MEMORY_MB` cap keeps the title's
//! memory-pressure checks accurate.

use std::sync::OnceLock;

const MIB: usize = 1 << 20;

/// Optional cap on total reported title memory in bytes
/// (`VICTORY_TITLE_MEMORY_MB`; unset or 0 = no cap).
pub(crate) fn cap_bytes() -> Option<usize> {
    static CAP: OnceLock<Option<usize>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let mb = std::env::var("VICTORY_TITLE_MEMORY_MB")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&mb| mb > 0)?;
        let bytes = mb.saturating_mul(MIB);
        tracing::info!(cap_mb = mb, "VICTORY_TITLE_MEMORY_MB enabled: capping reported title memory limit");
        Some(bytes)
    })
}

/// Computes `(title_limit, gpu_optimal_limit, gpu_optimal_used)` given the
/// console's `(gpu_optimal, standard)` memory, transferred bytes, optional cap,
/// and tracked title-held bytes (when `VICTORY_TITLE_USED` is active).
pub(crate) fn compute(
    gpu_optimal: usize,
    standard: usize,
    transferred: usize,
    cap: Option<usize>,
    held: Option<usize>,
) -> (usize, usize, usize) {
    let raw_limit = (gpu_optimal + standard).saturating_sub(transferred);
    let title_limit = cap.map_or(raw_limit, |c| raw_limit.min(c));
    let gpu_optimal_limit = gpu_optimal.min(title_limit);
    let gpu_optimal_used = held.map_or(0, |h| h.min(gpu_optimal_limit));
    (title_limit, gpu_optimal_limit, gpu_optimal_used)
}

#[cfg(test)]
mod tests {
    use super::compute;

    const GIB: usize = 1 << 30;

    #[test]
    fn uncapped_tracks_gpu_optimal_used() {
        let (limit, gpu_lim, gpu_used) = compute(10 * GIB, 7 * GIB / 2, 0, None, Some(6 * GIB));
        assert_eq!(limit, 13 * GIB + GIB / 2);
        assert_eq!(gpu_lim, 10 * GIB);
        assert_eq!(gpu_used, 6 * GIB);
    }

    #[test]
    fn cap_clamps_both_limits_and_usage() {
        let (limit, gpu_lim, gpu_used) = compute(10 * GIB, 7 * GIB / 2, 0, Some(8 * GIB), Some(9 * GIB));
        assert_eq!(limit, 8 * GIB);
        assert_eq!(gpu_lim, 8 * GIB);
        assert_eq!(gpu_used, 8 * GIB);
    }

    #[test]
    fn disabled_held_reports_zero_gpu_optimal_used() {
        let (limit, gpu_lim, gpu_used) = compute(10 * GIB, 7 * GIB / 2, 0, None, None);
        assert_eq!(limit, 13 * GIB + GIB / 2);
        assert_eq!(gpu_lim, 10 * GIB);
        assert_eq!(gpu_used, 0);
    }
}
