//! The ray-tracing structure builder's parent-link stores, left out of the two
//! box rehydration programs by default. Ported from Xeltax/VIcky a549f398b
//! (GPL-3.0); only the per-program hook it needs, not that fork's whole
//! `per_program` module.
//!
//! The programs are #caa78b8ca62bc3d6 (16-bit boxes, 64-byte nodes) and
//! #28918b7150a7aad5 (32-bit boxes, 128-byte nodes). Each thread writes one
//! node in place over the compressed data, then, for each child whose type
//! takes one, a dword: its node's address at
//! `c1 + ((((child << 3) & !63) - c2) >> 4 & 0x0ffffffc)`. The offset comes from
//! the child pointer alone. With the builder on (RTX 4080, 32-lane waves) loading
//! a chapter-1 save made the title read all ones at `+0x108557`, an object a few
//! KiB past a rehydrated structure. Per Xeltax's runs, skipping the four
//! rehydration stages, or only these two, or only these 16 stores, did not crash.
//! The translations match the console's code (read through, and run on the
//! card over synthetic data), so the pointers are most likely wrong in the data
//! the programs are given.
//!
//! Lost: the parent links of rehydrated structures. A refit walks up them;
//! traversal does not. `VICTORY_BVH_LINK_STORES=keep` keeps the stores.
//!
//! Per program: the shader cache keys these two programs' translations apart
//! (`victory-gpu`'s `shader_cache::bvh_links`), so only they translate again.

use std::cell::RefCell;

thread_local! {
    /// The hash of the container being translated on this thread ([`for_program`]).
    static PROGRAM: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// (program hash, console offsets of its parent-link stores).
pub(super) const BVH_LINK_STORES: [(&str, [usize; 8]); 2] = [
    ("caa78b8ca62bc3d6", [0xb44, 0xb90, 0xbcc, 0xc18, 0xc54, 0xca0, 0xcdc, 0xd28]),
    ("28918b7150a7aad5", [0x904, 0x950, 0x98c, 0x9d8, 0xa14, 0xa60, 0xa9c, 0xae8]),
];

#[cfg(test)]
thread_local! {
    /// A test's value of `VICTORY_BVH_LINK_STORES` (`Some(None)`: unset), for its thread only.
    pub(super) static TEST_LINKS: std::cell::Cell<Option<Option<&'static str>>> =
        const { std::cell::Cell::new(None) };
}

/// Runs `f`, the translation of the container whose hash (the first 16 hex
/// digits of its BLAKE3) is `hash`.
pub fn for_program<T>(hash: &str, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PROGRAM.set(self.0.take());
        }
    }
    let _restore = Restore(PROGRAM.replace(Some(hash.to_owned())));
    f()
}

/// Whether `value` (`VICTORY_BVH_LINK_STORES`, `None` unset) keeps the stores: only `keep` does.
fn kept(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("keep"))
}

fn setting() -> Option<String> {
    #[cfg(test)]
    if let Some(value) = TEST_LINKS.get() {
        return value.map(str::to_owned);
    }
    static VALUE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    VALUE.get_or_init(|| std::env::var("VICTORY_BVH_LINK_STORES").ok()).clone()
}

/// The console offsets of the stores left out of the program `hash`, empty for
/// all but the two above (or with `VICTORY_BVH_LINK_STORES=keep`).
pub fn dropped_stores(hash: &str) -> &'static [usize] {
    if kept(setting().as_deref()) {
        return &[];
    }
    BVH_LINK_STORES
        .iter()
        .find(|(h, _)| *h == hash)
        .map_or(&[][..], |(_, offsets)| &offsets[..])
}

/// Whether the store at console offset `offset` of the program being translated
/// on this thread ([`for_program`]) is left out.
pub(crate) fn store_dropped_here(offset: usize) -> bool {
    PROGRAM.with_borrow(|p| p.as_deref().is_some_and(|hash| dropped_stores(hash).contains(&offset)))
}
