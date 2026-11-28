//! Per-slot cache of how many bytes of a placed texture's memory are mapped
//! (`VICTORY_MAPPED_CACHE=1`; off by default).
//!
//! Avoids repeated `VirtualQuery` walks in `texture::mapped_bytes` for slots
//! whose memory range has not been touched by `watch::title_memory_remapped`
//! or `watch::title_memory_unmapping`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub(crate) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(v) = crate::ab::pick("VICTORY_MAPPED_CACHE") {
        return v;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MAPPED_CACHE").is_some_and(|v| v == "1"))
}

#[derive(Clone, Copy)]
struct Entry {
    start: u64,
    end: u64,
    mapped: u64,
}

static CACHE: Mutex<Option<HashMap<u32, Entry>>> = Mutex::new(None);
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Return how many bytes of `[address, address + len)` are mapped for `slot`,
/// using the per-slot cache when `VICTORY_MAPPED_CACHE=1`.
pub(crate) fn mapped_bytes(slot: u32, address: u64, len: u64) -> u64 {
    if !on() {
        return crate::texture::mapped_bytes(address as *const u8, len as usize);
    }
    let end = address.saturating_add(len);
    {
        let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(map) = guard.as_ref()
            && let Some(entry) = map.get(&slot)
            && entry.start == address
            && entry.end == end
        {
            return entry.mapped;
        }
    }
    let mapped = crate::texture::mapped_bytes(address as *const u8, len as usize);
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(slot, Entry { start: address, end, mapped });
    COUNT.store(map.len(), Relaxed);
    mapped
}

fn invalidate_overlapping(map: &mut HashMap<u32, Entry>, start: u64, end: u64) {
    map.retain(|_, entry| !(entry.start < end && entry.end > start));
}

/// Invalidate any cached slot whose range overlaps `[at, at + len)`.
/// Called from `watch::title_memory_remapped` and `watch::title_memory_unmapping`.
pub(crate) fn remapped(at: usize, len: usize) {
    if len == 0 || COUNT.load(Relaxed) == 0 {
        return;
    }
    let start = at as u64;
    let end = at.saturating_add(len) as u64;
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        invalidate_overlapping(map, start, end);
        COUNT.store(map.len(), Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidate_overlapping_only_drops_touched_slots() {
        let mut map = HashMap::new();
        map.insert(1, Entry { start: 0x1000, end: 0x3000, mapped: 0x2000 });
        map.insert(2, Entry { start: 0x4000, end: 0x6000, mapped: 0x1000 });
        map.insert(3, Entry { start: 0x2000, end: 0x5000, mapped: 0 });
        invalidate_overlapping(&mut map, 0x2800, 0x3800);
        assert!(!map.contains_key(&1));
        assert!(map.contains_key(&2));
        assert!(!map.contains_key(&3));
    }
}
