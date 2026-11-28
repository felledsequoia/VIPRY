//! `VICTORY_READBACK_REUSE=1` (off by default): read-back buffers of texture
//! copies that have landed are kept, by size, for the next copies.
//!
//! Each read-back buffer was made anew: a committed resource of about a
//! megabyte, made on a thread that translates lists. Ported from
//! kyokyotosh/VIctory-6700XT f3c48099d8 (GPL-3.0): 11% of those threads'
//! samples in their profile. Few sizes come, one per kind copied back.
//!
//! A buffer is given back when its `texback::Back` is dropped. A `Back` goes
//! with its list's deferred work, which is let go only when every submission
//! of the list has run, so the card is done with the buffer.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

/// Spare buffers: (size in bytes, buffer).
static SPARE: Mutex<Vec<(u64, ID3D12Resource)>> = Mutex::new(Vec::new());
/// At most this many are kept.
const SPARE_MOST: usize = 64;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_READBACK_REUSE").is_some_and(|v| v == "1"))
}

/// A spare buffer of exactly `size` bytes, if one is kept.
pub(crate) fn take(size: u64) -> Option<ID3D12Resource> {
    if !on() {
        return None;
    }
    let size = size.max(1);
    let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
    let at = spare.iter().position(|(s, _)| *s == size)?;
    Some(spare.swap_remove(at).1)
}

/// Keeps `buffer` for a later copy of the same size.
pub(crate) fn give_back(buffer: &ID3D12Resource) {
    if !on() {
        return;
    }
    let mut spare = SPARE.lock().unwrap_or_else(|e| e.into_inner());
    if spare.len() < SPARE_MOST {
        // SAFETY: a live buffer of ours.
        let size = unsafe { buffer.GetDesc() }.Width;
        spare.push((size, buffer.clone()));
    }
}
