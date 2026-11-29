//! A compile the memory guard put off is made again later, not refused.
//!
//! The driver's compiler runs inside our process and takes gigabytes for a
//! large program; where it finds no memory it ends the process. The guard
//! (`crate::compilemem`) does not let a compile start while the PC is short,
//! and the maker is told ([`crate::memguard::take_deferred`]). Such a
//! pipeline is not recorded as refused: it is queued again by the next ask
//! after [`RETRY_AFTER_MS`], and a draw does not wait for it meanwhile.
//! `VICTORY_COMPILE_MEMORY=0` turns the guard off.
//!
//! Port of trustno1 60a08ef20.

use std::sync::atomic::{AtomicU64, Ordering};

use super::{NOT_QUEUED, Pending};

/// How long a put-off pipeline waits before it is tried again.
const RETRY_AFTER_MS: u64 = 1000;

impl Pending {
    /// Whether a put-off compile waits for its time to be tried again.
    pub(super) fn retry_waits(&self) -> bool {
        let at = self.retry_at.load(Ordering::Relaxed);
        at != 0 && crate::host::now_ms() < at
    }
}

/// The build of `p` was put off for the PC's low memory.
pub(super) fn put_off(p: &Pending) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
    if n == 1 || n.is_power_of_two() {
        tracing::warn!(
            shaders = ?p.shaders,
            so_far = n,
            "host pipeline not made: the PC is short of memory (memory guard); it is tried again {RETRY_AFTER_MS} ms later, its draws are dropped until then"
        );
    }
    p.retry_at.store(crate::host::now_ms() + RETRY_AFTER_MS, Ordering::Relaxed);
    // The worker gives its slow place back from what it read before the make.
    p.was_slow.store(false, Ordering::Relaxed);
    p.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
}
