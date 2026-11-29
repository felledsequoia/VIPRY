//! Upload memory from the process heap when no arena fits in the reachable
//! window (`VICTORY_UPLOAD_FALLBACK=1`, off by default).
//!
//! [4 GiB, 2^37) can be full of the title's and other modules' mappings. A
//! refused arena used to answer null to the title's allocation and end the
//! run. With the switch, the request is served from the process heap, as with
//! `VICTORY_UPLOAD_LOW=0`: a shader that reads the memory by address reads
//! zeros, but the title goes on.
//!
//! Ported from brothernog/rota 765f736590 (GPL-3.0), whose fallback came from
//! proneonn/Vertex 6f8e345 (GPL-3.0). Reimplemented in its own module; the
//! call site in `upload.rs` only asks for the fallback.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether a refused arena falls back to the heap (`VICTORY_UPLOAD_FALLBACK=1`).
/// Read once.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_UPLOAD_FALLBACK").is_some_and(|v| v == "1"))
}

/// Gives the request from the process heap, or `None` if the switch is off.
pub(super) fn heap(len: usize, bytes: usize) -> Option<super::Upload> {
    if !on() {
        return None;
    }
    static FALLBACKS: AtomicU64 = AtomicU64::new(0);
    let n = FALLBACKS.fetch_add(1, Relaxed) + 1;
    if n <= 8 || n.is_power_of_two() {
        tracing::warn!(
            bytes,
            fallbacks = n,
            error = super::last_error(),
            "no room for lists' upload memory below 2^37: from the process heap"
        );
    }
    Some(allocate(len))
}

/// Zeroed heap memory of `len` bytes.
fn allocate(len: usize) -> super::Upload {
    super::Upload(super::Kind::Heap(vec![0; len]))
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Upload};

    /// The fallback's memory is zeroed, as a fresh arena is.
    #[test]
    fn heap_memory_is_zeroed() {
        let Upload(Kind::Heap(ref bytes)) = super::allocate(8) else {
            panic!("expected heap memory");
        };
        assert_eq!(bytes.as_slice(), &[0; 8]);
    }
}
