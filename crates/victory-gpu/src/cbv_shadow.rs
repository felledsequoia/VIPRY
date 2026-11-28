//! `VICTORY_CBV_SHADOW=1` (off by default; with renderer port 5,
//! `VICTORY_PORT_CBV=1`): a table's constant buffer in a title buffer with
//! a host copy (not in place) is read by the card in that copy, brought up
//! to date at submission like a root view's range, instead of filled on the
//! CPU into upload memory of its own. With `VICTORY_AB` naming it
//! (diagnostics builds), on and off while the title runs.
//!
//! After advantyx/VIctyx `crates/victory-gpu/src/port_cbv.rs` and
//! `draw.rs` (GPL-3.0), reimplemented in a module of its own.
//!
//! Why: a fill reads title memory on the CPU at submission, so where a copy
//! of the title's done on the card writes those bytes, the submission waits
//! for the flights to land (upstream: 13-15 ms a frame standing in the
//! street; "same average, quicker slow frames"). Read in the host copy, the
//! bytes are what the card's copies left there when the draw runs, in the
//! queue's order, as for every other buffer view of the title's; the refresh
//! brings what the title's CPU wrote.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::descriptor::host::HostHeap;
use crate::host::HostList;

/// Whether the switch is on (and the port under it).
pub(crate) fn on() -> bool {
    crate::port_cbv::on() && crate::asked_for!("VICTORY_CBV_SHADOW")
}

/// Constant buffers read in their host copy, and their bytes.
static STATS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A table's constant buffer of `size` bytes at title address `address`,
/// for dynamic slot `index` of `host`: made as a raw view of its host copy,
/// brought up to date in `list` (`true`), else `false` and the caller fills
/// it as before.
pub(crate) fn read_in_copy(
    list: &HostList,
    host: &HostHeap,
    index: u32,
    address: u64,
    size: u32,
) -> bool {
    if !on() {
        return false;
    }
    let Some(shadow) = crate::shadow::find(address, u64::from(size)).filter(|s| !s.in_place())
    else {
        return false;
    };
    shadow.refresh(list, address, u64::from(size));
    if !host.constant_raw_at(index, &shadow.buffer, shadow.gpu(address), size) {
        return false;
    }
    STATS[0].fetch_add(1, Relaxed);
    STATS[1].fetch_add(u64::from(size), Relaxed);
    true
}

/// For the frame-rate line.
pub(crate) fn log(frames: f64) {
    if !on() {
        return;
    }
    let [n, bytes] = per_frame(&STATS, frames);
    tracing::info!(
        "VICTORY_CBV_SHADOW per frame: {n:.0} tables' constant buffers read in their host copy ({:.1} KB not filled on the CPU)",
        bytes / 1024.0
    );
}

/// The counts per frame, and back to zero.
fn per_frame(stats: &[AtomicU64; 2], frames: f64) -> [f64; 2] {
    stats
        .each_ref()
        .map(|s| s.swap(0, Relaxed) as f64 / frames.max(1e-9))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_go_per_frame_and_back_to_zero() {
        let stats = [AtomicU64::new(30), AtomicU64::new(30 * 1024)];
        assert_eq!(per_frame(&stats, 3.0), [10.0, 10240.0]);
        assert_eq!(per_frame(&stats, 3.0), [0.0, 0.0]);
        assert_eq!(per_frame(&stats, 0.0), [0.0, 0.0]);
    }
}
