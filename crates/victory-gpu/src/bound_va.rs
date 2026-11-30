//! Diagnostics (`VICTORY_FAULT_VA` set): every card address we hand the host
//! in a constant buffer view, a root view, a vertex or index buffer view, is
//! checked against the book. One that names nothing live, or lies in the
//! 2 MiB of an asked fault address, is said with what bound it.
//!
//! Why: the title's Xid 31 (`GPCCLIENT_GCC faulted @ 0x6_01492000`, FAULT_PDE)
//! reads through the constant cache at an address that is a title address
//! (title copies lie at 0x6_xxxx_xxxx, ours below 0x3_6000_0000), and
//! nothing of ours was ever made in its 2 MiB. Something hands the host an
//! address that is not a host one.

use std::sync::atomic::{AtomicU64, Ordering};

/// Lines said at most, for addresses that name nothing live (those in an
/// asked address's 2 MiB are always said).
const LINES: u64 = 400;

/// `kind` (what bound it) handed the host card address `gpu`, `bytes` long.
pub(crate) fn bound(kind: &str, gpu: u64, bytes: u64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !crate::fault_va::on() || gpu == 0 {
        return;
    }
    let near = crate::fault_va::near(gpu, bytes.max(1));
    if !near && crate::book::alive_at(gpu) {
        return;
    }
    if !near && SAID.fetch_add(1, Ordering::Relaxed) >= LINES {
        return;
    }
    tracing::error!(
        target: "victory_gpu::host::fault_va",
        "bound va at {:.3} s: {kind} {gpu:#x}+{bytes:#x}: {}{}",
        crate::host::now_ms() as f64 / 1e3,
        if crate::book::alive_at(gpu) { "live" } else { "NOTHING LIVE THERE" },
        if near { ", IN THE 2 MiB OF A FAULT ADDRESS" } else { "" },
    );
}

/// A shader reads root view `slot` (`kind`) and nothing is bound for it:
/// the host reads whatever its root argument held before.
pub(crate) fn unbound(kind: &str, slot: u16, pipeline: u64) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !crate::fault_va::on() || SAID.fetch_add(1, Ordering::Relaxed) >= LINES {
        return;
    }
    tracing::error!(
        target: "victory_gpu::host::fault_va",
        "bound va at {:.3} s: {kind} slot {slot} LEFT UNBOUND, pipeline {pipeline:#x}",
        crate::host::now_ms() as f64 / 1e3,
    );
}
