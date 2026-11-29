//! The bit mask in `VICTORY_PAGE_WRITES`, and what its bits ask for. Bit 8 is
//! new: a finished plain read makes the placed textures under it due again
//! without opening the guards, as DirectStorage's physical-page writes with
//! bit 2 already do. Unset, the old bit 1 stays in force.

use std::sync::OnceLock;

/// Bits: 1 open the guarded blocks under a write; 2 make placed textures
/// under it due; 4 do both for plain reads when they finish; 8 make only the
/// placed textures under a finished plain read due.
pub(crate) fn mode() -> u8 {
    static MODE: OnceLock<u8> = OnceLock::new();
    *MODE.get_or_init(|| {
        match std::env::var("VICTORY_PAGE_WRITES").as_deref().map(str::trim) {
            Ok("0") => 0,
            Ok("1") => 3,
            Ok("slots") => 2,
            Ok("all") => 7,
            // Bit 8 without bit 2 would have no texture to make due.
            Ok("8") => 2 | 8,
            Ok(value) => value.parse::<u8>().ok().filter(|&v| v <= 15).unwrap_or(11),
            Err(_) => 11,
        }
    })
}

/// Whether a finished plain read makes placed textures under it due without
/// touching the guards (bit 8).
pub(crate) fn plain_read_slots(mode: u8) -> bool {
    mode & 8 != 0
}

#[cfg(test)]
mod tests {
    use super::plain_read_slots;

    #[test]
    fn only_the_new_bit_asks_for_plain_read_slots() {
        assert!(!plain_read_slots(1));
        assert!(!plain_read_slots(3));
        assert!(!plain_read_slots(7));
        assert!(plain_read_slots(11));
        assert!(plain_read_slots(15));
    }
}
