//! Release large texture upload staging buffers after they have been idle.
//!
//! A staging buffer is a copy of a title texture, kept so that an unchanged
//! texture need not be detiled and uploaded again. Large ones hold system
//! memory for a long time: with `VICTORY_KEEP_FREED=1` the general sweep keeps
//! them for five minutes. This module, enabled by
//! `VICTORY_TEXTURE_UPLOAD_TRIM=1`, drops a staging buffer of at least 64 MiB
//! after 20 seconds without a list recording an upload from it. The texture's
//! list allocators, fences and other synchronization objects are untouched;
//! the next list that samples the texture makes a staging buffer anew.
//!
//! Reimplemented from XCL commit
//! 39874bf73f5a1d0e8428b4455956b246610067c0 (GPL-3.0-or-later).

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use super::Staging;

/// Milliseconds without a recorded upload before a large buffer is dropped.
pub(crate) const IDLE_MS: u64 = 20_000;
/// Smallest buffer this policy drops.
pub(crate) const MIN_BYTES: u64 = 64 << 20;

/// Whether the policy is on. Read once, off by default.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TEXTURE_UPLOAD_TRIM").is_some_and(|v| v == "1"))
}

/// Whether a buffer of `bytes`, last used at `last_ms`, may be dropped at
/// `now_ms`. A buffer held by a list (`in_flight`) is never dropped: its copy
/// still reads it until that list is reset.
pub(crate) fn should_release(last_ms: u64, now_ms: u64, bytes: u64, in_flight: bool) -> bool {
    !in_flight && bytes >= MIN_BYTES && last_ms != 0 && now_ms.saturating_sub(last_ms) >= IDLE_MS
}

/// The time part of a `host::moment` stamp, in milliseconds. The stamp's high
/// half counts frames, which this policy does not use.
fn used_ms(moment: u64) -> u64 {
    (moment & 0xffff_ffff) * 100
}

/// Drop idle large staging buffers from the texture's cache. The map lock
/// keeps a list from taking a buffer between the check and its removal.
pub(crate) fn trim() {
    if !on() {
        return;
    }
    let now = crate::host::coarse_ms();
    let mut guard = super::STAGING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(map) = guard.as_mut() else {
        return;
    };
    let (mut freed, mut bytes) = (0u64, 0u64);
    map.retain(|_, s: &mut Arc<Staging>| {
        let release = should_release(used_ms(s.used.load(Relaxed)), now, s.bytes, Arc::strong_count(s) > 1);
        if release {
            freed += 1;
            bytes += s.bytes;
        }
        !release
    });
    if freed > 0 {
        tracing::info!("texture uploads: released {freed} idle staging buffers ({} MiB)", bytes >> 20);
    }
}

#[cfg(test)]
mod tests {
    use super::{IDLE_MS, MIN_BYTES, should_release, used_ms};

    #[test]
    fn idle_threshold_is_twenty_seconds() {
        let now = 1_000_000;
        assert!(!should_release(now - IDLE_MS + 1, now, MIN_BYTES, false));
        assert!(should_release(now - IDLE_MS, now, MIN_BYTES, false));
        assert!(should_release(now - IDLE_MS - 1, now, MIN_BYTES, false));
    }

    #[test]
    fn small_and_never_used_buffers_are_kept() {
        let now = 1_000_000;
        assert!(!should_release(0, now, MIN_BYTES, false));
        assert!(!should_release(now - IDLE_MS, now, MIN_BYTES - 1, false));
        assert!(!should_release(now - IDLE_MS, now, 0, false));
    }

    #[test]
    fn buffers_in_flight_are_kept() {
        let now = 1_000_000;
        assert!(!should_release(now - 10 * IDLE_MS, now, 4 * MIN_BYTES, true));
    }

    #[test]
    fn moment_stamp_reads_its_time_half() {
        let moment = (7u64 << 32) | 12_345;
        assert_eq!(used_ms(moment), 12_345 * 100);
    }
}
