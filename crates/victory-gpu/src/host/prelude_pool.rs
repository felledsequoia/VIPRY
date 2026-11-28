//! `VICTORY_PRELUDE_POOL=1` (off by default): host lists' preludes come
//! from one shared pool instead of one kept by each host list.
//!
//! After advantyx/VIctyx `crates/victory-gpu/src/host.rs` (770ae7a,
//! GPL-3.0; from skornuta/victory-fork's memory stack, 4b8ff9e9),
//! reimplemented in a module of its own.
//!
//! A prelude (the transitions, twin copies and uploads a list needs before
//! it) runs in one submission only, but each host list kept an allocator
//! and a list of its own for one as long as it lived (upstream: 1,210 of
//! them, about 0.85 MB each once used). With the switch a prelude is taken
//! from the pool when a submission records one, is tagged with that
//! submission's fence value when it is sent ([`sent`]), and is taken again
//! once the fence has passed it; idle ones past [`IDLE`] are let go.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::{ID3D12CommandAllocator, ID3D12GraphicsCommandList};

/// Whether the switch is on (read once).
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PRELUDE_POOL").is_some_and(|v| v == "1"))
}

/// The most idle preludes the pool keeps.
const IDLE: usize = 64;

/// Not sent yet: recorded for the submission being made.
const UNSENT: u64 = u64::MAX;

/// A prelude of the pool: allocator, list, and the fence value of the
/// submission that last ran it (0: never sent; [`UNSENT`]).
struct Pooled(ID3D12CommandAllocator, ID3D12GraphicsCommandList, u64);

// SAFETY: D3D12 objects are free-threaded; one is recorded only by the
// thread that took it out of the pool.
unsafe impl Send for Pooled {}

static POOL: Mutex<Vec<Pooled>> = Mutex::new(Vec::new());

/// Preludes of the pool alive, and made so far.
static STATS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A prelude whose last submission has run (fence at `completed`), out of
/// the pool until [`put`] gives it back; `None`: the caller makes one and
/// tells [`made`].
pub(super) fn take(completed: u64) -> Option<(ID3D12CommandAllocator, ID3D12GraphicsCommandList)> {
    let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
    let at = free_at(pool.iter().map(|p| p.2), completed)?;
    let Pooled(allocator, list, _) = pool.swap_remove(at);
    Some((allocator, list))
}

/// A new prelude was made for the pool.
pub(super) fn made() {
    STATS[0].fetch_add(1, Ordering::Relaxed);
    STATS[1].fetch_add(1, Ordering::Relaxed);
}

/// A prelude recorded for the submission being made, back in the pool.
pub(super) fn put(allocator: ID3D12CommandAllocator, list: ID3D12GraphicsCommandList) {
    POOL.lock().unwrap_or_else(|e| e.into_inner()).push(Pooled(allocator, list, UNSENT));
}

/// The submission being made is sent, `fence` signalled behind it (fence
/// at `completed` now): its preludes run under that value; idle ones past
/// [`IDLE`] are let go.
pub(super) fn sent(fence: u64, completed: u64) {
    if !on() {
        return;
    }
    let gone: Vec<Pooled> = {
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        for p in pool.iter_mut().filter(|p| p.2 == UNSENT) {
            p.2 = fence;
        }
        let mut extra = pool.iter().filter(|p| p.2 <= completed).count().saturating_sub(IDLE);
        let mut gone = Vec::new();
        let mut i = 0;
        while extra > 0 && i < pool.len() {
            if pool[i].2 <= completed {
                gone.push(pool.swap_remove(i));
                extra -= 1;
            } else {
                i += 1;
            }
        }
        gone
    };
    STATS[0].fetch_sub(gone.len() as u64, Ordering::Relaxed);
    // Let go outside the lock; their submissions have run.
    drop(gone);
}

/// For the frame-rate line.
pub(super) fn log() {
    if on() {
        tracing::info!(
            "preludes of the shared pool (VICTORY_PRELUDE_POOL): {} alive, {} made",
            STATS[0].load(Ordering::Relaxed),
            STATS[1].load(Ordering::Relaxed)
        );
    }
}

/// The first prelude of fence values `tags` that is free: sent, and its
/// submission run.
fn free_at(tags: impl Iterator<Item = u64>, completed: u64) -> Option<usize> {
    tags.enumerate().find(|&(_, t)| t != UNSENT && t <= completed).map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_preludes_sent_and_run_are_free() {
        assert_eq!(free_at([UNSENT, 9, 5].into_iter(), 7), Some(2));
        assert_eq!(free_at([UNSENT, 9].into_iter(), 7), None);
        assert_eq!(free_at([0].into_iter(), 0), Some(0), "never sent is free");
        assert_eq!(free_at([UNSENT].into_iter(), u64::MAX - 1), None);
    }
}
