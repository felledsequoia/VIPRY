//! Idle card-side window buffers kept for reuse (`VICTORY_WINDOW_CARD_SPARE=1`; off by default).
//!
//! Reimplemented from an external GPL-3.0 fork (commit `4d51f6b`). A device-local
//! window buffer is costly to create and make resident. When a window copy is
//! dropped and nothing else holds its buffer, the buffer is kept until a new
//! window needs one, so creation and its mapping wait are avoided. Only buffers
//! made for the card's own side of a window are kept.

use std::sync::Mutex;

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use super::WINDOW;

const MOST: usize = 16;
/// The share of the card's budget that must still be free to keep a buffer.
const HEADROOM: u64 = 92;

static SPARE: Mutex<Vec<ID3D12Resource>> = Mutex::new(Vec::new());
/// Raw addresses of buffers made for [`super::window_room_for`], so a buffer
/// of another heap type is never put into the spare.
static MADE: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Whether idle card windows are kept.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_WINDOW_CARD_SPARE")
}

/// Whether a dropped copy's buffer may be kept, checked before taking a lock.
fn can_keep(window: bool, mapped: bool, size: u64, references: u32, vram: Option<[u64; 4]>) -> bool {
    window
        && !mapped
        && size == WINDOW
        && references == 1
        && vram.is_none_or(|[budget, used, ..]| used + WINDOW <= budget / 100 * HEADROOM)
}

/// Remembers a buffer made for a window's card side, or one taken from the spare.
pub(crate) fn made(buffer: &ID3D12Resource) {
    if on() {
        let raw = windows::core::Interface::as_raw(buffer) as usize;
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if !made.contains(&raw) {
            made.push(raw);
        }
    }
}

/// A kept buffer of `size` bytes, if one is there and the switch is on.
pub(crate) fn take(size: u64) -> Option<ID3D12Resource> {
    if !on() || size != WINDOW {
        return None;
    }
    let buffer = SPARE.lock().unwrap_or_else(|e| e.into_inner()).pop()?;
    made(&buffer);
    Some(buffer)
}

/// Offers a dropped copy's buffer to the spare, returning true if it was kept.
pub(crate) fn give(
    buffer: &ID3D12Resource,
    window: bool,
    mapped: bool,
    size: u64,
    references: u32,
    vram: Option<[u64; 4]>,
) -> bool {
    if !on() {
        return false;
    }
    let raw = windows::core::Interface::as_raw(buffer) as usize;
    let known = {
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        made.iter().position(|&at| at == raw).map(|at| made.remove(at)).is_some()
    };
    if !known || !can_keep(window, mapped, size, references, vram) {
        return false;
    }
    let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
    if spare.len() >= MOST {
        return false;
    }
    spare.push(buffer.clone());
    true
}

/// Drops every kept buffer, used when the card's headroom tightens.
pub(crate) fn clear() {
    let freed = std::mem::take(&mut *SPARE.lock().unwrap_or_else(|e| e.into_inner()));
    drop(freed);
}

#[cfg(test)]
mod tests {
    use super::can_keep;

    #[test]
    fn keep_only_idle_full_windows_with_headroom() {
        let room = Some([100 << 20, 50 << 20, 0, 0]);
        assert!(can_keep(true, false, super::WINDOW, 1, room));
        assert!(can_keep(true, false, super::WINDOW, 1, None));
        assert!(!can_keep(false, false, super::WINDOW, 1, room));
        assert!(!can_keep(true, true, super::WINDOW, 1, room));
        assert!(!can_keep(true, false, super::WINDOW + 1, 1, room));
        assert!(!can_keep(true, false, super::WINDOW, 2, room));
        assert!(!can_keep(true, false, super::WINDOW, 1, Some([100 << 20, 95 << 20, 0, 0])));
    }
}
