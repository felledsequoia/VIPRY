//! Lockless dynamic-descriptor slot wait (`VICTORY_DYNAMIC_WAIT=1` or `=alt`,
//! off by default, flippable via `VICTORY_AB`).
//!
//! Ported from `CHECK6960/Victory-Nvidia-optimized` (`52dfd12` / `f299fba`,
//! GPL-3.0). When enabled, a draw that finds no free dynamic descriptor slot
//! waits on `LINE_LANDED` without holding the submission lock until a landing
//! frees slots, falling back to `settle_for_fence` only if nothing is flying.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Off,
    On,
    Alt,
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_DYNAMIC_WAIT").ok().as_deref().map(str::trim) {
        Some("1") => Mode::On,
        Some("alt") => Mode::Alt,
        _ => Mode::Off,
    })
}

/// Whether lockless landing wait is active right now (`=alt` toggles every 30 s).
pub(super) fn active() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_DYNAMIC_WAIT") {
        return on;
    }
    match mode() {
        Mode::Off => false,
        Mode::On => true,
        Mode::Alt => {
            static START: OnceLock<Instant> = OnceLock::new();
            (START.get_or_init(Instant::now).elapsed().as_secs() / 30) % 2 == 1
        }
    }
}

/// Counts since last frame-rate line: draws with no slot, wait us, satisfied
/// by landing, settled under submission lock, still went without.
static STATS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

pub(super) fn wait_for_slots(
    relay_on: bool,
    mut wait_landing: impl FnMut() -> bool,
    mut settle: impl FnMut(),
    mut take: impl FnMut() -> Option<u32>,
) -> Option<u32> {
    let began = Instant::now();
    STATS[0].fetch_add(1, Ordering::Relaxed);
    let mut found = None;
    if active() && relay_on {
        let _waiting = crate::timeline::span("waiting for landings: dynamic descriptor slots");
        loop {
            let nothing = !wait_landing();
            found = take();
            if found.is_some() || nothing {
                break;
            }
        }
    }
    if found.is_some() {
        STATS[2].fetch_add(1, Ordering::Relaxed);
    } else {
        STATS[3].fetch_add(1, Ordering::Relaxed);
        settle();
        found = take();
        if found.is_none() {
            STATS[4].fetch_add(1, Ordering::Relaxed);
        }
    }
    STATS[1].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    found
}

pub(super) fn log(frames: f64, relay_on: bool) {
    let w: Vec<f64> = STATS.iter().map(|s| s.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    let low = crate::descriptor::host::DYNAMIC_LOW[0].swap(u32::MAX, Ordering::Relaxed);
    if low == u32::MAX && w[0] <= 0.0 {
        return;
    }
    tracing::info!(
        "dynamic descriptor slots: fewest free {} of {}; per frame {:.2} waited {:.1} ms \
         ({:.2} landing, {:.2} settled, {:.2} dropped; VICTORY_DYNAMIC_WAIT={})",
        if low == u32::MAX { 0 } else { low },
        crate::descriptor::host::DYNAMIC_LOW[1].load(Ordering::Relaxed),
        w[0],
        w[1] / 1000.0,
        w[2],
        w[3],
        w[4],
        if active() && relay_on { "on" } else { "off" },
    );
}

pub(super) const WAIT_STEP: Duration = Duration::from_millis(1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_settle_when_off() {
        let settled = std::cell::Cell::new(false);
        let got = wait_for_slots(
            false,
            || false,
            || settled.set(true),
            || settled.get().then_some(42),
        );
        assert!(settled.get());
        assert_eq!(got, Some(42));
    }
}
