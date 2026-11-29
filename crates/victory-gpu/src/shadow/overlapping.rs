//! The host copies whose title addresses overlap a range (for the narrowed
//! barriers, `list::narrow`). Ported from trustno1-coder/VIctory-NVIDIA
//! 5cd5faff9d (GPL-3.0).

use super::*;

/// All live host copies (title buffer shadows and loose windows) whose title
/// address range overlaps `[address, address + len)`.
pub(crate) fn peek_overlapping(address: u64, len: u64) -> Vec<Arc<Shadow>> {
    let Some(end) = address.checked_add(len.max(1)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    {
        let map = buffers_read();
        for (_, entry) in map.range((address, 0)..(end, 0)) {
            if let Some(shadow) = &entry.shadow {
                out.push(shadow.clone());
            }
        }
        for (_, entry) in map.range(..(address, 0)).rev().take(64) {
            if entry.end > address
                && let Some(shadow) = &entry.shadow
            {
                out.push(shadow.clone());
            }
        }
    }
    {
        let map = LOOSE.read().unwrap_or_else(|e| e.into_inner());
        for (_, shadow) in map.range((address, 0)..(end, 0)) {
            out.push(shadow.clone());
        }
        for (&(start, bytes), shadow) in map.range(..(address, 0)).rev().take(32) {
            if start.saturating_add(bytes) > address {
                out.push(shadow.clone());
            }
        }
    }
    out
}
