//! `VICTORY_ALLOCATOR_TRIM=1` (off by default): host command allocators are
//! taken anew now and then.
//!
//! Ported from neverresetbr/ICONIC-GDK-NVIDIA ebf709a5a
//! (`crates/victory-gpu/src/host.rs`, `allocator_trim`, `allocator_refresh`;
//! GPL-3.0; from the VIctory team's memory stack 57fb136), reimplemented in a
//! module of its own.
//!
//! A D3D12 command allocator never gives back the memory of the most its
//! list ever recorded into it: a list that once took a loading frame's
//! commands keeps that for the run, and with some 1,600 host lists that was
//! about 2.3 GB of private memory beside the card's own. With the switch a
//! list's reset (the only moment its allocator holds nothing that runs) takes
//! a new allocator when the one it has is `VICTORY_ALLOCATOR_TRIM_S` seconds
//! old (30, 5 to 3600), and the old one goes behind the submissions still
//! running ([`super::retire`]). A list executed again without a reset keeps
//! its allocator: only resets swap.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::{D3D12_COMMAND_LIST_TYPE_DIRECT, ID3D12CommandAllocator};

/// After how many seconds an allocator is replaced at a reset; `None` with
/// the switch off.
pub(crate) fn seconds() -> Option<u64> {
    static S: OnceLock<Option<u64>> = OnceLock::new();
    *S.get_or_init(|| {
        std::env::var_os("VICTORY_ALLOCATOR_TRIM")
            .is_some_and(|v| v == "1")
            .then(|| seconds_of(std::env::var("VICTORY_ALLOCATOR_TRIM_S").ok().as_deref()))
    })
}

/// The age for a setting: a number of seconds from 5 to 3600, or 30.
fn seconds_of(setting: Option<&str>) -> u64 {
    setting.and_then(|v| v.trim().parse().ok()).unwrap_or(30u64).clamp(5, 3600)
}

/// Allocators taken anew since the start.
static REPLACED: AtomicU64 = AtomicU64::new(0);

/// Whether an allocator made at `made` is old enough at `now` (milliseconds).
fn old_enough(made: u64, now: u64, secs: u64) -> bool {
    now.saturating_sub(made) >= secs * 1000
}

/// With the switch: `allocator`, made at `made`, is replaced by a new one if
/// it is old enough, and the old one is retired. Whether it was (the new one
/// needs no reset). To be called only where the allocator's last commands
/// have run. Without the switch: nothing, `false`.
pub(super) fn refresh(allocator: &mut ID3D12CommandAllocator, made: &mut u64) -> bool {
    let Some(secs) = seconds() else {
        return false;
    };
    let now = super::now_ms();
    if !old_enough(*made, now, secs) {
        return false;
    }
    let Some(host) = super::host() else {
        return false;
    };
    // SAFETY: plain object creation.
    let fresh: windows::core::Result<ID3D12CommandAllocator> =
        unsafe { host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) };
    *made = now;
    match fresh {
        Ok(fresh) => {
            super::retire(std::mem::replace(allocator, fresh));
            REPLACED.fetch_add(1, Ordering::Relaxed);
            true
        }
        // No new one now: the old one serves on, and is asked again later.
        Err(_) => false,
    }
}

/// For the frame-rate line.
pub(super) fn log() {
    if let Some(secs) = seconds() {
        tracing::info!(
            "host command allocators taken anew at a reset once {secs} s old (VICTORY_ALLOCATOR_TRIM): {} since the start, {} idle lists let go",
            REPLACED.load(Ordering::Relaxed),
            crate::list::trimmed_lists()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_age_is_clamped_and_defaults_to_30() {
        assert_eq!(seconds_of(None), 30);
        assert_eq!(seconds_of(Some("x")), 30);
        assert_eq!(seconds_of(Some("1")), 5);
        assert_eq!(seconds_of(Some(" 90 ")), 90);
        assert_eq!(seconds_of(Some("99999")), 3600);
    }

    #[test]
    fn only_old_allocators_are_replaced() {
        assert!(!old_enough(1_000, 30_999, 30));
        assert!(old_enough(1_000, 31_000, 30));
        assert!(!old_enough(5_000, 1_000, 30), "a clock that went back is not old");
    }
}
