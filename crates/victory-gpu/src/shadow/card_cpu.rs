//! `VICTORY_CARD_CPU_HEAP=1` (off by default): the CPU's side of a copy in
//! the card's memory (title buffers, windows of title memory with a card
//! side, copies by address) is memory of our own (`VirtualAlloc`) instead
//! of a D3D12 buffer in the PC's memory shared with the card.
//!
//! After advantyx/VIctyx `crates/victory-gpu/src/shadow.rs` (7f5497c,
//! GPL-3.0; after RAZDA4A-XEN 76b58130 by crossducking, as VIctory-LITE
//! e66dcc25 carries it), reimplemented in a module of its own.
//!
//! The shared buffer is never read by the card when a submission sends
//! what changed from memory of its own (`crate::host::send`, on by
//! default): it is only where title memory is copied to and compared. As a
//! D3D12 buffer it is committed whole and kept in RAM by the system; as
//! plain memory only the pages written take RAM, and the working set's
//! trim can let them go. Not with `VICTORY_SEND_OWN=0` or
//! `VICTORY_UPCOPY_CHECK=1`, which read that side on the card. A send that
//! cannot take memory of its own leaves such a copy's ranges unsent, with
//! one warning (`crate::host`). With it, `VICTORY_SEND_PART_MB` keeps a big
//! submission's sends in buffers the card can have.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// Whether the switch is on (read once).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        allowed(
            std::env::var("VICTORY_CARD_CPU_HEAP").ok().as_deref(),
            std::env::var("VICTORY_SEND_OWN").ok().as_deref(),
            crate::host::upcheck::on(),
        )
    })
}

fn allowed(heap: Option<&str>, send_own: Option<&str>, upcheck: bool) -> bool {
    heap == Some("1") && send_own != Some("0") && !upcheck
}

/// Bytes alive of CPU sides in memory of our own.
static OWN_BYTES: AtomicU64 = AtomicU64::new(0);

/// MB alive of CPU sides in memory of our own, for the frame line.
pub(crate) fn own_mb() -> u64 {
    OWN_BYTES.load(Ordering::Relaxed) >> 20
}

/// The CPU's side of a copy in the card's memory.
pub(super) enum CardCpu {
    /// A buffer in the PC's memory shared with the card, mapped.
    Shared(ID3D12Resource),
    /// Memory of our own, which nothing on the card can read.
    Own(#[allow(dead_code)] OwnBytes),
}

impl CardCpu {
    /// The buffer a card list can read, if any.
    pub(super) fn buffer(&self) -> Option<&ID3D12Resource> {
        match self {
            CardCpu::Shared(buffer) => Some(buffer),
            CardCpu::Own(_) => None,
        }
    }
}

/// Zeroed memory of our own, by whole pages.
pub(super) struct OwnBytes(*mut u8, u64);

// SAFETY: plain memory; who may write where is the copy's business.
unsafe impl Send for OwnBytes {}
// SAFETY: as above.
unsafe impl Sync for OwnBytes {}

impl OwnBytes {
    fn new(size: u64) -> Option<Self> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        // SAFETY: memory of our own is asked for.
        let at = unsafe { VirtualAlloc(std::ptr::null(), size.max(1) as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        if at.is_null() {
            return None;
        }
        OWN_BYTES.fetch_add(size, Ordering::Relaxed);
        Some(Self(at.cast(), size))
    }
}

impl Drop for OwnBytes {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Memory::{MEM_RELEASE, VirtualFree};
        // SAFETY: what `new` got, released once.
        unsafe { VirtualFree(self.0.cast(), 0, MEM_RELEASE) };
        OWN_BYTES.fetch_sub(self.1, Ordering::Relaxed);
    }
}

/// A new copy's buffers.
pub(super) enum Sides {
    /// In the card's memory (the buffer shaders see), its CPU side, and
    /// where the CPU writes.
    Card(ID3D12Resource, CardCpu, *mut u8),
    /// One buffer in the PC's memory shared with the card, and where it is
    /// mapped.
    One(ID3D12Resource, *mut u8),
}

/// The buffers of a copy of `size` bytes: `on_card` makes its side in the
/// card's memory if there is room, `shared` a buffer in the PC's memory.
/// With the switch, the CPU's side of a copy on the card is memory of our
/// own; a copy with one side keeps the buffer, which the card reads.
pub(super) fn sides(
    size: u64,
    on_card: impl FnOnce() -> Option<ID3D12Resource>,
    shared: impl FnOnce() -> Option<(ID3D12Resource, *mut u8)>,
) -> Option<Sides> {
    if on()
        && let Some(own) = OwnBytes::new(size)
    {
        if let Some(card) = on_card() {
            let data = own.0;
            return Some(Sides::Card(card, CardCpu::Own(own), data));
        }
        drop(own);
        let (buffer, data) = shared()?;
        return Some(Sides::One(buffer, data));
    }
    let (buffer, data) = shared()?;
    Some(match on_card() {
        Some(card) => Sides::Card(card, CardCpu::Shared(buffer), data),
        None => Sides::One(buffer, data),
    })
}

/// The CPU's side of a copy by address of `size` bytes, which always has a
/// card side: memory of our own with the switch, else what `shared` makes.
pub(super) fn cpu(size: u64, shared: impl FnOnce() -> Option<(ID3D12Resource, *mut u8)>) -> Option<(CardCpu, *mut u8)> {
    if on()
        && let Some(own) = OwnBytes::new(size)
    {
        let data = own.0;
        return Some((CardCpu::Own(own), data));
    }
    let (buffer, data) = shared()?;
    Some((CardCpu::Shared(buffer), data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_only_with_the_send_of_our_own_and_no_upload_check() {
        assert!(allowed(Some("1"), None, false));
        assert!(allowed(Some("1"), Some("1"), false));
        assert!(!allowed(None, None, false));
        assert!(!allowed(Some("0"), None, false));
        assert!(!allowed(Some("1"), Some("0"), false));
        assert!(!allowed(Some("1"), None, true));
    }

    #[test]
    fn own_memory_is_zeroed_writable_and_counted() {
        let before = OWN_BYTES.load(Ordering::Relaxed);
        let own = OwnBytes::new(3 << 20).expect("memory of our own");
        assert!(OWN_BYTES.load(Ordering::Relaxed) >= before + (3 << 20));
        // SAFETY: 3 MiB just committed.
        let bytes = unsafe { std::slice::from_raw_parts_mut(own.0, 3 << 20) };
        assert!(bytes.iter().all(|&b| b == 0));
        bytes[(3 << 20) - 1] = 7;
        assert_eq!(bytes[(3 << 20) - 1], 7);
        drop(own);
    }
}
