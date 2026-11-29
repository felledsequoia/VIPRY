//! `VICTORY_UNSEEN_ALIAS` (on by default, `0` turns it off; read once): a write the guards
//! do not see (our own write into title memory, a file read the kernel does)
//! also makes due the placed textures at the other addresses that show the
//! same pages.
//!
//! Without it only the textures under the written address are told of the
//! write; one viewed at an alias keeps its old bytes until a recheck finds it
//! changed ("a texture picked by index changed after its upload with nothing
//! to tell of it", every logged one with `blocks_shown_elsewhere` > 0; the
//! texture shows blurred until then). The guarded write path already tells
//! the other views (journal, `VICTORY_VIEW_GUARD`).
//!
//! Reimplemented from the description of coolfox 872c383c9 (GPL-3.0).

use super::BLOCK;

/// Whether `VICTORY_UNSEEN_ALIAS=1`.
fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_UNSEEN_ALIAS").is_none_or(|v| v != "0"))
}

/// The blocks named by `shown` (per written block, the blocks that show its
/// pages elsewhere), each once, in address order.
fn distinct(shown: Vec<(usize, Vec<usize>)>) -> Vec<usize> {
    let mut blocks: Vec<usize> = shown.into_iter().flat_map(|(_, others)| others).collect();
    blocks.sort_unstable();
    blocks.dedup();
    blocks
}

/// `[at, at + len)` was written in a way the guards do not see: tells the
/// texture pass of the range, and, with the switch on, of each 64 KiB block
/// at another address that shows its pages. Locks one mutex per range.
pub(super) fn written_unseen(at: usize, len: usize) {
    crate::descriptor::host::remapped(at, len);
    if !on() || len == 0 {
        return;
    }
    for other in distinct(super::elsewhere(at, len)) {
        crate::descriptor::host::remapped(other, BLOCK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_blocks_are_named_once_in_order() {
        let shown = vec![(0, vec![0x30000, 0x10000]), (0x10000, vec![0x10000, 0x20000])];
        assert_eq!(distinct(shown), vec![0x10000, 0x20000, 0x30000]);
        assert!(distinct(Vec::new()).is_empty());
    }

    #[test]
    fn on_unless_switched_off() {
        // (the test run leaves the switch unset)
        assert!(on());
    }
}
