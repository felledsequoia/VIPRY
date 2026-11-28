//! (`VICTORY_REFRESH_ONCE=1`, default off, flippable via `VICTORY_AB`)
//! A copy's range brought up to date in a submission is not asked again in it
//! until a step of ours writes title memory there.
//! `Batch::ahead` is cleared at every title copy; this one trims only the
//! ranges a title copy overlaps (the larger side of each stays), and takes in
//! what a flush brought up to date.
//!
//! Ported from VIPRY pre-merge `fb9d45559^1`.

use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::AddressHash;
use crate::shadow::Shadow;

type ByCopy<V> = HashMap<usize, V, BuildHasherDefault<AddressHash>>;

/// Whether `VICTORY_REFRESH_ONCE` is active.
#[inline]
pub(super) fn on() -> bool {
    crate::asked_for!("VICTORY_REFRESH_ONCE")
}

/// Since the last frame-rate line: refreshes skipped and their bytes.
static ONCE_SKIPPED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Per-submission tracker of copy ranges already brought up to date.
#[derive(Default)]
pub(super) struct Seen {
    ranges: ByCopy<(usize, usize)>,
}

impl Seen {
    pub(super) fn clear(&mut self) {
        self.ranges.clear();
    }

    /// Returns true if `[address, end)` of `key` was already refreshed in this
    /// submission and can be skipped.
    pub(super) fn check_and_skip(&self, key: usize, address: usize, end: usize) -> bool {
        if !on() {
            return false;
        }
        if self.ranges.get(&key).is_some_and(|&(from, to)| from <= address && end <= to) {
            let len = end - address;
            ONCE_SKIPPED[0].fetch_add(1, Ordering::Relaxed);
            ONCE_SKIPPED[1].fetch_add(len as u64, Ordering::Relaxed);
            return true;
        }
        false
    }

    /// Record that `refreshes` were just brought up to date by a flush.
    pub(super) fn note_flushed(&mut self, refreshes: &[(Arc<Shadow>, usize, usize)]) {
        if !on() {
            return;
        }
        for (shadow, from, to) in refreshes {
            if from < to {
                let key = Arc::as_ptr(shadow) as usize;
                join_once(self.ranges.entry(key).or_insert((*from, *to)), *from, *to);
            }
        }
    }

    /// Remove a copy from the tracker (e.g. before shaders write to it).
    pub(super) fn remove(&mut self, key: usize) {
        self.ranges.remove(&key);
    }

    /// Trim or clear tracked ranges after a title write.
    pub(super) fn title_written(&mut self, over: Option<&[(usize, usize)]>) {
        match over {
            Some(ranges) => {
                for &(at, end) in ranges {
                    let len = end.saturating_sub(at);
                    if len > 0 {
                        self.ranges.retain(|_, entry| trim_once(entry, at, len));
                    }
                }
            }
            None => self.ranges.clear(),
        }
    }
}

/// `entry`, a copy's range brought up to date in a submission, with `[from, to)`
/// brought up to date too: joined if they touch, else the larger of the two.
fn join_once(entry: &mut (usize, usize), from: usize, to: usize) {
    if from >= to {
        return;
    }
    if from <= entry.1 && entry.0 <= to {
        (entry.0, entry.1) = (entry.0.min(from), entry.1.max(to));
    } else if to - from > entry.1 - entry.0 {
        *entry = (from, to);
    }
}

/// `entry` without `[at, at + len)`, which a title write changed: the larger
/// part beside the write stays. False when nothing is left.
fn trim_once(entry: &mut (usize, usize), at: usize, len: usize) -> bool {
    let end = at + len;
    let (from, to) = *entry;
    if end <= from || to <= at {
        return true;
    }
    let (left, right) = (at.saturating_sub(from), to.saturating_sub(end));
    if left >= right {
        entry.1 = from + left;
    } else {
        entry.0 = end;
    }
    entry.0 < entry.1
}
