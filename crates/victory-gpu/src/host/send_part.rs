//! `VICTORY_SEND_PART_MB=<n>` (off by default): a submission's own sends
//! ([`super::send`]) lie in several upload memories of at most `n` MiB
//! each, a copy's sends in one of them (a copy alone may send more).
//! Unset, they lie in one memory as large as all of them, as before.
//!
//! After advantyx/VIctyx `crates/victory-gpu/src/host/send.rs` (d202114,
//! GPL-3.0), reimplemented; there it is on at 512.
//!
//! Why: one memory is the sum of the sends rounded up to a power of two.
//! With windows of title memory on the card and their CPU sides in memory
//! of our own, loading a big save sent more than 2 GiB in one submission
//! upstream; the 4 GiB buffer asked for ended the device.

use std::sync::OnceLock;

/// The most bytes one memory holds; `u64::MAX` (one memory) when unset.
pub(super) fn most() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| parse(std::env::var("VICTORY_SEND_PART_MB").ok().as_deref()))
}

fn parse(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| mb > 0 && mb < 1 << 20)
        .map_or(u64::MAX, |mb| mb << 20)
}

/// Whether a copy sending `size` bytes starts the next memory, with `at`
/// bytes of the present one used: when it would take that one past `most`
/// (never in an empty one).
pub(super) fn starts_next(at: u64, size: u64, most: u64) -> bool {
    at != 0 && at.saturating_add(size) > most
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_or_bad_values_keep_one_memory() {
        assert_eq!(parse(None), u64::MAX);
        assert_eq!(parse(Some("0")), u64::MAX);
        assert_eq!(parse(Some("x")), u64::MAX);
        assert_eq!(parse(Some(" 512 ")), 512 << 20);
    }

    #[test]
    fn copies_go_to_the_next_memory_only_past_the_most() {
        let most = 512 << 20;
        assert!(!starts_next(0, 3 << 30, most), "a copy alone may send more");
        assert!(!starts_next(256 << 20, 256 << 20, most));
        assert!(starts_next(256 << 20, (256 << 20) + 16, most));
        assert!(!starts_next(4 << 30, 4 << 30, u64::MAX), "unset: one memory");
    }

    #[test]
    fn a_plan_splits_into_parts_under_the_most() {
        let most = 100;
        let mut sizes = Vec::new();
        let mut at = 0;
        for size in [60, 30, 20, 150, 10] {
            if starts_next(at, size, most) {
                sizes.push(at);
                at = 0;
            }
            at += size;
        }
        sizes.push(at);
        assert_eq!(sizes, [90, 20, 150, 10]);
    }
}
