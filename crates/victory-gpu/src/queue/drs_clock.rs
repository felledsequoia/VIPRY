//! Synthetic GPU timestamp scaling for dynamic resolution control
//! (`VICTORY_GPU_TIMESTAMP_DIV`).
//!
//! The title computes its GPU frame time from timestamp query deltas using the
//! queue's reported frequency (`GetTimestampFrequency`). When wall-clock
//! elapsed time is written for `Written::GpuTimestamp`, CPU and translation
//! overhead makes GPU intervals look longer than the frame-time target, which
//! drives dynamic resolution down. Dividing the synthetic tick counter by an
//! integer factor (> 1) keeps reported GPU intervals under the target so the
//! title stays at full resolution. Off by default (`1`).

use std::sync::OnceLock;

/// Integer divisor read from `VICTORY_GPU_TIMESTAMP_DIV`. Values <= 1 or
/// unparseable disable scaling (return `1`).
pub(super) fn divisor() -> u64 {
    static DIV: OnceLock<u64> = OnceLock::new();
    *DIV.get_or_init(|| {
        let div = std::env::var("VICTORY_GPU_TIMESTAMP_DIV")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(1)
            .max(1);
        if div > 1 {
            tracing::info!(divisor = div, "VICTORY_GPU_TIMESTAMP_DIV enabled: scaling synthetic GPU timestamps");
        }
        div
    })
}

/// Scales a raw monotonic GPU tick count by `div`, preserving non-zero values
/// so zero-initialized query slots still read as written.
#[inline]
pub(super) fn scale(ticks: u64, div: u64) -> u64 {
    if div <= 1 {
        ticks
    } else {
        (ticks / div).max(u64::from(ticks != 0))
    }
}

#[cfg(test)]
mod tests {
    use super::scale;

    #[test]
    fn identity_when_off() {
        assert_eq!(scale(0, 1), 0);
        assert_eq!(scale(123_456, 1), 123_456);
        assert_eq!(scale(123_456, 0), 123_456);
    }

    #[test]
    fn divides_and_preserves_nonzero() {
        assert_eq!(scale(0, 8), 0);
        assert_eq!(scale(3, 8), 1);
        assert_eq!(scale(12_000_000, 8), 1_500_000);
    }
}
