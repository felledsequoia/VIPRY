//! Retry queue for texture slots passed over unmapped (`VICTORY_UNMAPPED_RETRY=1`;
//! off by default).
//!
//! When `draw::heap_textures` passes over a placed-texture slot with `mapped == 0`,
//! the slot's `[address, address + len)` is recorded here. When xmem maps a range
//! (`watch::title_memory_remapped`) overlapping any waiting slot, that slot is
//! moved to `ready` so the next texture pass makes it due immediately in
//! `TextureQueue` without waiting for `Told::Later` exponential backoff.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_UNMAPPED_RETRY").is_some_and(|v| v == "1"))
}

#[derive(Clone, Copy)]
struct WaitingSlot {
    write: u64,
    start: u64,
    end: u64,
}

#[derive(Default)]
struct State {
    waiting: HashMap<u32, WaitingSlot>,
    ready: Vec<(u32, u64)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WAITING: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicUsize = AtomicUsize::new(0);
static WOKEN: AtomicU64 = AtomicU64::new(0);

/// Record that `slot` (at queue `write`) was passed over unmapped for `[address, address + len)`.
pub(crate) fn note_unmapped(slot: u32, write: u64, address: u64, len: u64) {
    if !on() || len == 0 {
        return;
    }
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(State::default);
    state.waiting.insert(
        slot,
        WaitingSlot { write, start: address, end: address.saturating_add(len) },
    );
    WAITING.store(state.waiting.len(), Relaxed);
}

/// Remove `slot` from the unmapped-waiting set (now mapped or stale).
pub(crate) fn clear(slot: u32) {
    if !on() || WAITING.load(Relaxed) == 0 {
        return;
    }
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(state) = guard.as_mut()
        && state.waiting.remove(&slot).is_some()
    {
        WAITING.store(state.waiting.len(), Relaxed);
    }
}

/// Called from `watch::title_memory_remapped(at, len)` when xmem maps a range.
pub(crate) fn remapped(at: usize, len: usize) {
    if !on() || WAITING.load(Relaxed) == 0 || len == 0 {
        return;
    }
    let start = at as u64;
    let end = at.saturating_add(len) as u64;
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(state) = guard.as_mut() else {
        return;
    };
    let mut hit = Vec::new();
    for (&slot, w) in &state.waiting {
        if w.start < end && w.end > start {
            hit.push((slot, w.write));
        }
    }
    if hit.is_empty() {
        return;
    }
    for &(slot, _) in &hit {
        state.waiting.remove(&slot);
    }
    state.ready.extend(hit);
    WAITING.store(state.waiting.len(), Relaxed);
    READY.store(state.ready.len(), Relaxed);
}

/// Drain slots whose memory was mapped by xmem since the last pass.
pub(crate) fn take_ready() -> Vec<(u32, u64)> {
    if !on() || READY.load(Relaxed) == 0 {
        return Vec::new();
    }
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(state) = guard.as_mut() else {
        return Vec::new();
    };
    let out = std::mem::take(&mut state.ready);
    READY.store(0, Relaxed);
    out
}

/// Record how many slots were actually woken in `TextureQueue`.
pub(crate) fn note_woken(n: usize) {
    if n > 0 {
        WOKEN.fetch_add(n as u64, Relaxed);
    }
}

/// Periodic 5-second summary from `host.rs`.
pub(crate) fn log() {
    if !on() {
        return;
    }
    let waiting = WAITING.load(Relaxed);
    let woken = WOKEN.load(Relaxed);
    if waiting > 0 || woken > 0 {
        tracing::info!(
            waiting,
            woken,
            "unmapped texture retry (VICTORY_UNMAPPED_RETRY=1)"
        );
    }
}
