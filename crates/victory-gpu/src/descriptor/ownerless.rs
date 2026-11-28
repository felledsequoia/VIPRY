//! Caps table entries for ownerless views (constant buffer views and placed
//! views that did not fit a compact record) so they cannot grow unboundedly
//! over long sessions (`VICTORY_OWNERLESS_VIEWS=<n>`, off by default).
//!
//! Ported from `CHECK6960/Victory-Nvidia-optimized` (`db418cc`, GPL-3.0).
//! Complements `descriptor/unpadded.rs` (which stops stack-padding from
//! multiplying placed-view shapes).

use std::collections::VecDeque;
use std::sync::OnceLock;

/// Default cap when enabled with `VICTORY_OWNERLESS_VIEWS=1`.
pub(super) const DEFAULT_CAP: usize = 1 << 20;

/// Configured cap on ownerless view entries (`0`: off / unlimited, default).
/// Accepts `1` (meaning `1 << 20`) or an explicit entry count `<n>`.
pub(super) fn cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("VICTORY_OWNERLESS_VIEWS")
            .ok()
            .and_then(|v| parse_cap(&v))
            .unwrap_or(0)
    })
}

fn parse_cap(spec: &str) -> Option<usize> {
    let n: usize = spec.trim().parse().ok()?;
    Some(if n == 1 { DEFAULT_CAP } else { n })
}

/// FIFO queue of `(index, generation)` for ownerless entries in `Views`.
pub(super) struct Ownerless {
    queue: VecDeque<(u32, u32)>,
}

impl Ownerless {
    pub(super) const fn new() -> Self {
        Self { queue: VecDeque::new() }
    }

    /// Records a newly created ownerless entry and evicts the oldest entries
    /// beyond `cap` (if `cap != 0`), invoking `evict(index, generation)`.
    pub(super) fn record(&mut self, i: u32, generation: u32, cap: usize, mut evict: impl FnMut(u32, u32)) {
        if cap == 0 {
            return;
        }
        self.queue.push_back((i, generation));
        while self.queue.len() > cap {
            if let Some((old_i, old_gen)) = self.queue.pop_front() {
                evict(old_i, old_gen);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cap_handles_off_default_and_explicit() {
        assert_eq!(parse_cap("0"), Some(0));
        assert_eq!(parse_cap("1"), Some(DEFAULT_CAP));
        assert_eq!(parse_cap("4096"), Some(4096));
        assert_eq!(parse_cap("nope"), None);
    }

    #[test]
    fn cap_zero_keeps_everything() {
        let mut o = Ownerless::new();
        let mut freed = Vec::new();
        for i in 0..10 {
            o.record(i, 1, 0, |idx, generation| freed.push((idx, generation)));
        }
        assert!(freed.is_empty());
        assert!(o.queue.is_empty());
    }

    #[test]
    fn cap_evicts_oldest_fifo() {
        let mut o = Ownerless::new();
        let mut freed = Vec::new();
        for i in 0..5 {
            o.record(i, i + 1, 3, |idx, generation| freed.push((idx, generation)));
        }
        assert_eq!(freed, vec![(0, 1), (1, 2)]);
        assert_eq!(o.queue.len(), 3);
    }
}
