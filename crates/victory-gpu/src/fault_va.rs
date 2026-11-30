//! `VICTORY_FAULT_VA=<address>[,<address>...]` (diagnostics builds): which of
//! our buffers and textures held a card address the kernel names in a fault.
//!
//! On this host the device-removed data has no faulting address (vkd3d gives
//! none), but the kernel's line has it (`NVRM: Xid ... 31 ... faulted @
//! 0x5_8d249000`, `journalctl -k`). Card addresses are given out in the same
//! order run after run, so the address of one run's fault names the same
//! thing in the next. With the switch, the book ([`crate::book`]) is kept,
//! and:
//!
//! - each time something of ours is made or goes in the 2 MiB of card
//!   memory around an address (a fault of type FAULT_PDE has no page table
//!   there at all), a line says what, where and when;
//! - when the host device goes, the book says who holds each address now and
//!   who held it before;
//! - each descriptor heap, buffer, block and window in card memory the CPU
//!   maps (`VICTORY_WINDOWS_BAR_MB`) gets one line with its
//!   card range when it is made ([`range`]; the first 20,000, then only those
//!   in the 2 MiB of an address), marked when it holds an address;
//! - a root view set in the 2 MiB of an address is said, with whether the
//!   book has something live there (none: freed or never mapped).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::ID3D12DescriptorHeap;

/// The log target: under `victory_gpu::host`, which the usual log settings
/// let through.
const TARGET: &str = "victory_gpu::host::fault_va";

/// The card memory one entry of the top page table stands for.
const REGION: u64 = 2 << 20;

/// The addresses asked about (none: the switch is off).
fn addresses() -> &'static [u64] {
    static AT: OnceLock<Vec<u64>> = OnceLock::new();
    AT.get_or_init(|| {
        let Ok(text) = std::env::var("VICTORY_FAULT_VA") else {
            return Vec::new();
        };
        text.split(',')
            .filter_map(|a| {
                let a = a.trim().replace('_', "");
                let a = a.strip_prefix("0x").unwrap_or(&a);
                u64::from_str_radix(a, 16).ok()
            })
            .filter(|&a| a != 0)
            .collect()
    })
}

/// Whether any address is asked about.
pub(crate) fn on() -> bool {
    !addresses().is_empty()
}

/// Something of ours, `what`, at card address `start` and `size` bytes long,
/// was made (`made`) or went, at `at_ms` (milliseconds of the run).
pub(crate) fn told(made: bool, what: &str, start: u64, size: u64, at_ms: u64) {
    for &va in addresses() {
        let region = va & !(REGION - 1);
        if start >= region + REGION || start.saturating_add(size) <= region {
            continue;
        }
        let holds = va >= start && va - start < size;
        tracing::info!(
            target: TARGET,
            "fault address {va:#x}: {} at {:.3} s: {what} {start:#x}+{size:#x}, {}",
            if made { "made" } else { "gone" },
            at_ms as f64 / 1e3,
            if holds {
                format!("holds it at offset {:#x}", va - start)
            } else {
                "in its 2 MiB".to_owned()
            }
        );
    }
}

/// When the host device goes: who holds each address and who held it.
pub(crate) fn log_at_loss() {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !on() || SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    for &va in addresses() {
        tracing::error!(target: TARGET, "fault address {va:#x} when the host device went{}", crate::book::at_loss(va));
    }
}

/// Whether `start`+`size` lies in the 2 MiB of an asked address.
pub(crate) fn near(start: u64, size: u64) -> bool {
    addresses().iter().any(|&va| {
        let region = va & !(REGION - 1);
        start < region + REGION && start.saturating_add(size) > region
    })
}

/// One line for something of ours, `kind` and `what`, at card range
/// `start`+`size`, as it is made.
pub(crate) fn range(kind: &str, what: &str, start: u64, size: u64) {
    static LINES: AtomicU64 = AtomicU64::new(0);
    if !on() || start == 0 {
        return;
    }
    if LINES.fetch_add(1, Ordering::Relaxed) >= 20_000 && !near(start, size) {
        return;
    }
    let holds: Vec<String> = addresses()
        .iter()
        .filter(|&&va| va >= start && va - start < size)
        .map(|&va| format!("{va:#x} at offset {:#x}", va - start))
        .collect();
    tracing::info!(
        target: TARGET,
        "card range at {:.3} s: {kind} {start:#x}+{size:#x} ({what}){}",
        crate::host::now_ms() as f64 / 1e3,
        if holds.is_empty() { String::new() } else { format!(", HOLDS {}", holds.join(", ")) }
    );
}

/// A shader-visible descriptor heap was made: its card start and size.
pub(crate) fn descriptor_heap(what: &str, heap: &ID3D12DescriptorHeap) {
    if !on() {
        return;
    }
    // SAFETY: plain queries of a live heap and the device.
    let (desc, start) = unsafe { (heap.GetDesc(), heap.GetGPUDescriptorHandleForHeapStart().ptr) };
    let step = crate::host::made_host()
        // SAFETY: a plain query.
        .map_or(0, |h| unsafe { h.device.GetDescriptorHandleIncrementSize(desc.Type) });
    range("descriptor heap", &format!("{what}, {} slots of {step} bytes", desc.NumDescriptors), start, u64::from(desc.NumDescriptors) * u64::from(step));
}

/// A root view was set at card address `gpu`, `bytes` long; `live` is
/// whether the book has something live at that address.
pub(crate) fn root(gpu: u64, bytes: u64, live: impl FnOnce() -> bool) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !on() || !near(gpu, bytes) || SAID.fetch_add(1, Ordering::Relaxed) >= 64 {
        return;
    }
    let live = live();
    tracing::info!(
        target: TARGET,
        "card range at {:.3} s: root view {gpu:#x}+{bytes:#x} set, {}",
        crate::host::now_ms() as f64 / 1e3,
        if live { "the book has something live there" } else { "NOTHING LIVE in the book there (freed or never mapped)" }
    );
}
