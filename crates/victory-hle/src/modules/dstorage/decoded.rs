//! Kept decoded results of DirectStorage requests from files
//! (`VICTORY_DSTORAGE_CACHE_MB`, in MiB; 0: off).
//!
//! While the camera turns, the title asks for the same compressed chunks
//! again and again (same file, offset, sizes and options). Decoding them
//! again keeps the DirectStorage workers busy. The decoded bytes of a
//! request are kept and copied into later requests instead.
//!
//! Package files do not change while the title runs, so a file id, offset,
//! sizes and options name one result. Requests from memory are never kept:
//! their source can change at any time. Two generations make a cache that
//! forgets results nobody asks for again: a hit in the old generation
//! moves back to the new one, and when the new one is half the budget the
//! old one is dropped.
//!
//! Reimplemented from PastiiJay/klbf-lab `ca67a9db1ff3407cf31040c57b7c5cbe5886f82a`
//! (GPL-3.0), credit kroeeee-eeee.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use super::{BCPACK, MEMORY_SOURCE, Request, ZLIB};

/// File id, offset, source size, destination size, options.
type Key = (u64, u64, u32, u32, u64);

/// An id no other file object gets, for keys that outlive the file object.
pub(super) fn next_file_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Bytes kept, as MiB from the environment times MiB. Read once.
fn budget() -> usize {
    static MB: OnceLock<usize> = OnceLock::new();
    *MB.get_or_init(|| {
        let mb = std::env::var("VICTORY_DSTORAGE_CACHE_MB")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(0);
        tracing::info!(mb, "dstorage: decoded-result cache budget in MiB (0: off)");
        mb.saturating_mul(1 << 20)
    })
}

/// Whether this request's result may be kept. Small results only: one
/// request of a whole file would push out the chunks the title repeats.
fn eligible(request: &Request, budget: usize) -> bool {
    budget != 0
        && request.options & (ZLIB | BCPACK) != 0
        && request.options & MEMORY_SOURCE == 0
        && request.destination_size as usize <= budget / 64
}

/// The name of one result. Kept separate from [`key`] so it can be tested
/// without a file object.
fn key_for(id: u64, request: &Request) -> Key {
    (
        id,
        request.offset,
        request.source_size,
        request.destination_size,
        request.options,
    )
}

/// The request's key, if its result may be kept.
pub(super) fn key(request: &Request) -> Option<Key> {
    if !eligible(request, budget()) || request.source.is_null() {
        return None;
    }
    // SAFETY: a file object we created, which the title keeps open while
    // its requests run.
    let id = unsafe { &*request.source.cast::<super::Instance<super::File>>() }.state.id;
    Some(key_for(id, request))
}

#[derive(Default)]
struct Cache {
    young: HashMap<Key, Arc<[u8]>>,
    old: HashMap<Key, Arc<[u8]>>,
    young_bytes: usize,
}

impl Cache {
    fn get(&mut self, key: &Key, budget: usize) -> Option<Arc<[u8]>> {
        if let Some(bytes) = self.young.get(key) {
            return Some(bytes.clone());
        }
        let bytes = self.old.remove(key)?;
        self.young_bytes += bytes.len();
        self.young.insert(*key, bytes.clone());
        self.roll(budget);
        Some(bytes)
    }

    fn put(&mut self, key: Key, bytes: &[u8], budget: usize) {
        if self.young.contains_key(&key) {
            return;
        }
        self.young_bytes += bytes.len();
        self.young.insert(key, Arc::from(bytes));
        self.roll(budget);
    }

    /// The new generation is half full: the old one goes.
    fn roll(&mut self, budget: usize) {
        if self.young_bytes >= (budget / 2).max(1) {
            self.old = std::mem::take(&mut self.young);
            self.young_bytes = 0;
        }
    }
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

pub(super) fn get(key: &Key) -> Option<Arc<[u8]>> {
    CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()?
        .get(key, budget())
}

pub(super) fn put(key: Key, bytes: &[u8]) {
    CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Cache::default)
        .put(key, bytes, budget());
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::*;

    fn request(options: u64, destination_size: u32) -> Request {
        Request {
            options,
            destination: ptr::null_mut(),
            page_offset: 0,
            destination_size,
            source: ptr::null(),
            offset: 0x1000,
            source_size: 0x200,
            intermediate_size: 0,
            tag: 0,
            name: ptr::null(),
        }
    }

    #[test]
    fn cache_key_names_one_result() {
        let a = request(ZLIB, 256);
        let mut b = a;
        b.offset += 1;
        let mut c = a;
        c.source_size += 1;
        let mut d = a;
        d.destination_size += 1;
        let mut e = a;
        e.options = ZLIB | BCPACK;
        assert_eq!(key_for(7, &a), (7, 0x1000, 0x200, 256, ZLIB));
        assert_ne!(key_for(7, &a), key_for(8, &a));
        assert_ne!(key_for(7, &a), key_for(7, &b));
        assert_ne!(key_for(7, &a), key_for(7, &c));
        assert_ne!(key_for(7, &a), key_for(7, &d));
        assert_ne!(key_for(7, &a), key_for(7, &e));
    }

    #[test]
    fn only_small_compressed_file_results_are_kept() {
        let budget = 1 << 20; // 1 MiB: the largest result is 16 KiB.
        assert!(eligible(&request(ZLIB, 256), budget));
        assert!(eligible(&request(BCPACK | 2, 256), budget));
        assert!(!eligible(&request(0, 256), budget));
        assert!(!eligible(&request(MEMORY_SOURCE | ZLIB, 256), budget));
        assert!(!eligible(&request(ZLIB, 16 * 1024 + 1), budget));
        assert!(!eligible(&request(ZLIB, 256), 0));
    }

    #[test]
    fn two_generations_evict_unused_results() {
        let k = |n| (1, n, 10, 4, ZLIB);
        let mut cache = Cache::default();
        // Budget 16 bytes: the young generation rolls at 8 bytes.
        cache.put(k(0), &[1; 4], 16);
        assert_eq!(&*cache.get(&k(0), 16).unwrap(), &[1; 4]);
        cache.put(k(1), &[2; 4], 16);
        assert!(cache.young.is_empty() && cache.old.len() == 2);
        // A hit in the old generation moves back to the young one.
        assert_eq!(&*cache.get(&k(1), 16).unwrap(), &[2; 4]);
        assert!(cache.young.contains_key(&k(1)) && !cache.old.contains_key(&k(1)));
        cache.put(k(2), &[3; 4], 16);
        // k(0), never asked for again, is gone.
        assert!(cache.get(&k(0), 16).is_none());
        assert!(cache.get(&k(1), 16).is_some() && cache.get(&k(2), 16).is_some());
    }
}
