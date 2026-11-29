//! Shared pool of host-side shadow snapshot buffers (`VICTORY_SHADOW_POOL=1`;
//! off by default).
//!
//! Reimplemented from a public description of a "shared shadow pool with
//! smarter pool retention". The buffers here are plain host `Vec<u8>`
//! snapshots (`Shadow::before`). They are never GPU resources and no
//! descriptor, command list or fence refers to them: the GPU reads the card's
//! copy, not the snapshot, so reusing one needs no fence wait and cannot
//! make a freed-memory read by the card (Xid 31) more likely. A buffer enters
//! the pool only through [`give`], after its `Shadow` took it out of `before`
//! under that lock, so no other owner holds it. It leaves empty (`len == 0`),
//! so stale bytes are never visible.
//!
//! Differences from the default pool in `shadow.rs`:
//! - capacities are rounded to size classes (powers of two, four steps per
//!   doubling from 1 MiB), so a snapshot fits a kept buffer of its class
//!   instead of missing by a few bytes and allocating fresh memory;
//! - one byte budget (`VICTORY_SHADOW_POOL_MB`, default 512) is kept, and what
//!   goes over it is the least recently given buffer, not the smallest or the
//!   largest, so the working set stays and nothing is freed on a timer;
//! - the budget shrinks while host memory is pressured.

use std::sync::{Mutex, OnceLock};

const MIN_CLASS: usize = 64 << 10;
const DEFAULT_MB: usize = 512;

/// Whether the shared pool is on: unless `VICTORY_SHADOW_POOL=0`.
pub(crate) fn on() -> bool {
    crate::toggled!("VICTORY_SHADOW_POOL")
}

/// The configured budget in bytes.
fn budget() -> usize {
    static MB: OnceLock<usize> = OnceLock::new();
    let mb = *MB.get_or_init(|| {
        std::env::var("VICTORY_SHADOW_POOL_MB").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(DEFAULT_MB)
    });
    mb << 20
}

/// The budget now: none while the commit limit is near, a quarter while host
/// memory is pressured.
fn budget_now() -> usize {
    if crate::residency::critical_commit() {
        0
    } else if crate::residency::pressured() {
        budget() / 4
    } else {
        budget()
    }
}

/// The size class of `n` bytes: the smallest class that holds it.
pub(super) fn class(n: usize) -> usize {
    let n = n.max(MIN_CLASS);
    if n < (1 << 20) {
        return n.next_power_of_two();
    }
    let top = n.next_power_of_two();
    let step = top / 8; // four steps between top/2 and top
    let base = top / 2;
    base + (n - base).div_ceil(step) * step
}

struct Kept {
    buffer: Vec<u8>,
    stamp: u64,
}

/// Kept buffers and their bookkeeping; the budget is passed in so the logic
/// is testable.
pub(super) struct Pool {
    kept: Vec<Kept>,
    bytes: usize,
    clock: u64,
}

impl Pool {
    pub(super) const fn new() -> Pool {
        Pool { kept: Vec::new(), bytes: 0, clock: 0 }
    }

    /// An empty buffer of capacity at least `n`: the smallest kept one of the
    /// same class or the next one up, else a fresh one of the class.
    pub(super) fn take(&mut self, n: usize) -> Vec<u8> {
        let want = class(n);
        let fit = self
            .kept
            .iter()
            .enumerate()
            .filter(|(_, k)| k.buffer.capacity() >= n && k.buffer.capacity() <= want.saturating_add(want / 4))
            .min_by_key(|(_, k)| k.buffer.capacity())
            .map(|(i, _)| i);
        match fit {
            Some(i) => {
                let k = self.kept.swap_remove(i);
                self.bytes -= k.buffer.capacity();
                let mut v = k.buffer;
                v.clear();
                v
            }
            None => Vec::with_capacity(want),
        }
    }

    /// Keeps `v`, then returns what no longer fits `budget`, least recently
    /// given first. The caller drops those outside the lock.
    pub(super) fn give(&mut self, mut v: Vec<u8>, budget: usize) -> Vec<Vec<u8>> {
        v.clear();
        self.clock += 1;
        self.bytes += v.capacity();
        self.kept.push(Kept { buffer: v, stamp: self.clock });
        self.trim(budget)
    }

    pub(super) fn trim(&mut self, budget: usize) -> Vec<Vec<u8>> {
        let mut gone = Vec::new();
        while self.bytes > budget {
            let Some(i) = self.kept.iter().enumerate().min_by_key(|(_, k)| k.stamp).map(|(i, _)| i) else {
                break;
            };
            let k = self.kept.swap_remove(i);
            self.bytes -= k.buffer.capacity();
            gone.push(k.buffer);
        }
        gone
    }

    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.kept.len()
    }
}

static POOL: Mutex<Pool> = Mutex::new(Pool::new());

/// An empty snapshot buffer with room for `n` bytes.
pub(super) fn take(n: usize) -> Vec<u8> {
    POOL.lock().unwrap_or_else(|e| e.into_inner()).take(n)
}

/// Gives a snapshot buffer back; what goes over the budget is freed outside
/// the lock.
pub(super) fn give(v: Vec<u8>) {
    let gone = POOL.lock().unwrap_or_else(|e| e.into_inner()).give(v, budget_now());
    drop(gone);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_hold_and_bound_waste() {
        for n in [1usize, 65_536, 65_537, 1 << 20, (1 << 20) + 1, 5_000_000, 174 << 20] {
            let c = class(n);
            assert!(c >= n, "{n} -> {c}");
            assert!(c <= n.max(MIN_CLASS) * 5 / 4 + 1 || n < (1 << 20), "{n} -> {c}");
            assert_eq!(class(c), c);
        }
    }

    #[test]
    fn near_sizes_share_a_buffer() {
        let mut p = Pool::new();
        let a = p.take(5_000_000);
        let cap = a.capacity();
        assert!(p.give(a, 64 << 20).is_empty());
        let b = p.take(4_900_000);
        assert_eq!(b.capacity(), cap);
        assert_eq!(b.len(), 0);
        assert_eq!(p.len(), 0);
    }

    #[test]
    fn given_buffer_comes_back_empty() {
        let mut p = Pool::new();
        let mut a = p.take(100_000);
        a.extend_from_slice(&[7; 1000]);
        p.give(a, 1 << 30);
        assert!(p.take(100_000).is_empty());
    }

    #[test]
    fn small_copy_does_not_take_a_huge_buffer() {
        let mut p = Pool::new();
        let big = p.take(174 << 20);
        p.give(big, 1 << 30);
        let small = p.take(1 << 20);
        assert!(small.capacity() < 4 << 20);
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn least_recently_given_goes_first() {
        let mut p = Pool::new();
        let a = p.take(2 << 20);
        let b = p.take(2 << 20);
        let c = p.take(2 << 20);
        let each = a.capacity();
        let budget = each * 2;
        assert!(p.give(a, budget).is_empty());
        assert!(p.give(b, budget).is_empty());
        let gone = p.give(c, budget);
        assert_eq!(gone.len(), 1);
        assert_eq!(p.len(), 2);
        assert!(p.bytes() <= budget);
    }

    #[test]
    fn zero_budget_keeps_nothing() {
        let mut p = Pool::new();
        let a = p.take(1 << 20);
        assert_eq!(p.give(a, 0).len(), 1);
        assert_eq!(p.bytes(), 0);
    }

    #[test]
    fn shrinking_budget_trims() {
        let mut p = Pool::new();
        let vs: Vec<_> = (0..4).map(|_| p.take(1 << 20)).collect();
        for v in vs {
            p.give(v, usize::MAX);
        }
        assert_eq!(p.len(), 4);
        let gone = p.trim((1 << 20) * 2);
        assert_eq!(gone.len(), 2);
        assert_eq!(p.len(), 2);
    }
}
