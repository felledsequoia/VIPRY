//! Configurable worker count for `shadow::wide` (`VICTORY_WIDE_THREADS=<n>`).
//!
//! When unset or invalid, keeps the default `cores / 4` clamped to `2..=6`.

use std::sync::OnceLock;

/// Default worker count when `VICTORY_WIDE_THREADS` is unset or invalid.
fn default_count() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get() / 4).clamp(2, 6)
}

/// Parses `VICTORY_WIDE_THREADS` if present and valid, clamping to `0..=64`.
fn parse(val: Option<&str>) -> Option<usize> {
    val?.trim().parse::<usize>().ok().map(|n| n.min(64))
}

/// Number of `victory-wide-*` worker threads to spawn and wake.
pub(super) fn count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| {
        parse(std::env::var("VICTORY_WIDE_THREADS").ok().as_deref()).unwrap_or_else(default_count)
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_and_clamps() {
        assert_eq!(parse(None), None);
        assert_eq!(parse(Some("")), None);
        assert_eq!(parse(Some("abc")), None);
        assert_eq!(parse(Some("0")), Some(0));
        assert_eq!(parse(Some("8")), Some(8));
        assert_eq!(parse(Some(" 12 ")), Some(12));
        assert_eq!(parse(Some("999")), Some(64));
    }
}
