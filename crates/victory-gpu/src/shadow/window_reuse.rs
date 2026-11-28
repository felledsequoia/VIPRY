//! Opt-in loose-window reuse via key aliasing and immediate reclamation of
//! superseded unused windows (`VICTORY_WINDOW_REUSE=1`, fxceless#1362; off by
//! default, flippable via `VICTORY_AB`).
//!
//! Ported from VIPRY pre-merge `fb9d45559^1`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{Shadow, WINDOW, holder};

/// Whether loose-window reuse via key aliasing is enabled.
#[inline]
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_WINDOW_REUSE")
}

/// Largest loose window length allocated so far, so range searches for a
/// containing window also find windows larger than `WINDOW`.
static MAX_LOOSE_LEN: AtomicU64 = AtomicU64::new(WINDOW);

/// Since the start (`VICTORY_WINDOW_REUSE=1`): duplicate windows avoided via
/// key aliasing, their bytes, unused superseded windows reclaimed right away,
/// and their bytes.
static WINDOW_REUSED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub(crate) fn max_len() -> u64 {
    MAX_LOOSE_LEN.load(Ordering::Relaxed)
}

pub(crate) fn canonical_in<'a>(
    map: &'a BTreeMap<(u64, u64), Arc<Shadow>>,
    from: u64,
    to: u64,
) -> impl Iterator<Item = (u64, u64)> + 'a {
    map.range((from, 0)..=(to, u64::MAX))
        .filter(|&(&(ks, kl), s)| ks == s.start && kl == s.len)
        .map(|(&k, _)| k)
}

/// If an existing canonical loose window already covers `named`, alias `named`
/// to it and return it.
pub(crate) fn try_alias(
    map: &mut BTreeMap<(u64, u64), Arc<Shadow>>,
    named: (u64, u64),
    note: impl FnOnce(&Shadow),
) -> Option<Arc<Shadow>> {
    if let Some(shadow) = map.get(&named) {
        note(shadow);
        return Some(shadow.clone());
    }
    let from = named.0.saturating_sub(max_len());
    let existing = holder(canonical_in(map, from, named.0), named.0, named.0 + named.1)?;
    let shadow = map.get(&existing).cloned()?;
    note(&shadow);
    map.insert(named, shadow.clone());
    let n = WINDOW_REUSED[0].fetch_add(1, Ordering::Relaxed) + 1;
    let saved = WINDOW_REUSED[1].fetch_add(named.1, Ordering::Relaxed) + named.1;
    if n == 1 || n.is_multiple_of(64) {
        tracing::info!(
            "loose windows reused via alias (VICTORY_WINDOW_REUSE=1): {n} duplicate buffers avoided ({} MB saved), {} superseded windows reclaimed ({} MB)",
            saved >> 20,
            WINDOW_REUSED[2].load(Ordering::Relaxed),
            WINDOW_REUSED[3].load(Ordering::Relaxed) >> 20,
        );
    }
    Some(shadow)
}

fn strictly_inside(windows: impl Iterator<Item = (u64, u64)>, start: u64, len: u64) -> Vec<(u64, u64)> {
    let end = start.saturating_add(len);
    windows
        .filter(|&(ks, kl)| ks >= start && ks.saturating_add(kl) <= end && (ks, kl) != (start, len))
        .collect()
}

fn reclaim_superseded(map: &mut BTreeMap<(u64, u64), Arc<Shadow>>, start: u64, len: u64) -> Vec<Arc<Shadow>> {
    let end = start.saturating_add(len);
    let inner_canonical = strictly_inside(
        map.range((start, 0)..(end, 0))
            .filter(|&(&(ks, kl), s)| ks == s.start && kl == s.len)
            .map(|(&k, _)| k),
        start,
        len,
    );
    if inner_canonical.is_empty() {
        return Vec::new();
    }
    let inner_ptrs: HashSet<usize> = inner_canonical
        .iter()
        .filter_map(|k| map.get(k).map(|s| Arc::as_ptr(s) as usize))
        .collect();
    let mut by_ptr: HashMap<usize, Vec<(u64, u64)>> = HashMap::new();
    for (&k, s) in map.range((start, 0)..(end, 0)) {
        let ptr = Arc::as_ptr(s) as usize;
        if inner_ptrs.contains(&ptr) {
            by_ptr.entry(ptr).or_default().push(k);
        }
    }
    let unused = |s: &Arc<Shadow>, in_map: usize| {
        Arc::strong_count(s) == in_map && crate::host::references(&s.buffer) == 1
    };
    let candidates: Vec<Vec<(u64, u64)>> = by_ptr
        .into_values()
        .filter(|keys| map.get(&keys[0]).is_some_and(|s| unused(s, keys.len())))
        .collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut gone = Vec::new();
    for keys in candidates {
        if map.get(&keys[0]).is_some_and(|s| unused(s, keys.len())) {
            let mut removed = None;
            for key in keys {
                if let Some(s) = map.remove(&key) {
                    removed.get_or_insert(s);
                }
            }
            if let Some(s) = removed {
                WINDOW_REUSED[2].fetch_add(1, Ordering::Relaxed);
                WINDOW_REUSED[3].fetch_add(s.len, Ordering::Relaxed);
                gone.push(s);
            }
        }
    }
    gone
}

/// Insert a new loose window and, when `reuse` is on, reclaim any unused
/// canonical windows strictly inside it. Caller must drop the `LOOSE` lock
/// before calling [`retire_all`] on the returned shadows.
pub(crate) fn insert(
    map: &mut BTreeMap<(u64, u64), Arc<Shadow>>,
    key: (u64, u64),
    shadow: Arc<Shadow>,
    reuse: bool,
) -> Vec<Arc<Shadow>> {
    MAX_LOOSE_LEN.fetch_max(key.1, Ordering::Relaxed);
    map.insert(key, shadow);
    if reuse {
        reclaim_superseded(map, key.0, key.1)
    } else {
        Vec::new()
    }
}

pub(crate) fn retire_all(retired: Vec<Arc<Shadow>>) {
    for old in retired {
        crate::host::retire(old);
    }
}
