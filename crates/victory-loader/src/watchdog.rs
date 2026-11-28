//! The title's own hang check, kept from ending a slow start
//! (`VICTORY_TITLE_WATCHDOG=1`, off by default).
//!
//! The title starts a thread that once a second reads a counter, sleeps, and
//! reads it again. Unless a heartbeat written by its main loop has moved, a
//! count from 30 goes down; at zero the thread stores to address 0 and the
//! process ends. A start that stands more than 30 seconds without a frame
//! (shader translation, or the host paging while the title commits its
//! memory) can end that way. Recording a frame can too.
//!
//! Two branches test a "suspended" byte, one in each of the thread's loops.
//! When the switch is on, both branches become no-ops, so every round takes
//! the heartbeat anew and the count does not run out. The bytes around each
//! branch are checked first; both or neither are changed, so a build whose
//! code differs is left whole.

/// One branch: its offset in the image.
struct Site {
    at: usize,
}

/// The two branches, one in each loop.
const SITES: [Site; 2] = [Site { at: 0x2215b59 }, Site { at: 0x2215cfd }];

/// The instructions expected from 9 bytes before each branch to 2 after it,
/// as encodings with the rip-relative displacement left open (`None`):
/// `mov cl, [rip + disp32]`, `test cl, 1`, `je +0x11` and the REX.W prefix of
/// the `mov` it jumps over.
const EXPECT: [Option<u8>; 12] = [
    Some(0x8a),
    Some(0x0d),
    None,
    None,
    None,
    None,
    Some(0xf6),
    Some(0xc1),
    Some(0x01),
    Some(0x74),
    Some(0x11),
    Some(0x48),
];

/// Where the branch is in [`EXPECT`].
const BRANCH: usize = 9;

/// Whether the title's check is left as it is.
pub fn kept() -> bool {
    std::env::var("VICTORY_TITLE_WATCHDOG").is_ok_and(|v| v.trim() == "1")
}

/// The sites of `image` (its bytes, at offset 0) that hold the expected code,
/// in [`SITES`] order.
fn found(image: &[u8]) -> Vec<usize> {
    SITES
        .iter()
        .filter_map(|s| {
            let from = s.at.checked_sub(BRANCH)?;
            let bytes = image.get(from..from + EXPECT.len())?;
            bytes.iter().zip(EXPECT).all(|(&b, e)| e.is_none_or(|e| e == b)).then_some(s.at)
        })
        .collect()
}

/// Makes the title's check wait instead of ending the run, in the image
/// mapped at `base` (`size` bytes), when asked. Returns how many branches were
/// changed.
///
/// # Safety
/// `base..base + size` is the title's mapped image, and none of it runs yet.
pub unsafe fn quiet(base: usize, size: usize) -> usize {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    if kept() {
        return 0;
    }
    // SAFETY: by the caller.
    let image = unsafe { std::slice::from_raw_parts(base as *const u8, size) };
    let sites = found(image);
    if sites.len() != SITES.len() {
        tracing::info!(found = sites.len(), "the title's hang check: not the code expected, left as it is");
        return 0;
    }
    let mut done = 0;
    for at in sites {
        let p = base + at;
        let mut old = 0;
        // SAFETY: two bytes of the image, checked above; made writable for
        // the store and put back.
        unsafe {
            if VirtualProtect(p as *const _, 2, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                continue;
            }
            std::ptr::write_volatile(p as *mut [u8; 2], [0x90, 0x90]);
            VirtualProtect(p as *const _, 2, old, &mut old);
        }
        done += 1;
    }
    tracing::info!(done, "the title's hang check kept from ending slow starts (VICTORY_TITLE_WATCHDOG=1: as the title has it)");
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both sites are found in an image holding the expected bytes, none in
    /// one that differs.
    #[test]
    fn the_sites_are_checked_before_they_are_changed() {
        let mut image = vec![0u8; 0x2215d20];
        for s in &SITES {
            let from = s.at - BRANCH;
            for (k, e) in EXPECT.iter().enumerate() {
                image[from + k] = e.unwrap_or(0x5a);
            }
        }
        assert_eq!(found(&image), vec![0x2215b59, 0x2215cfd]);
        image[0x2215b59] = 0x75;
        assert_eq!(found(&image), vec![0x2215cfd]);
        assert!(found(&image[..0x1000]).is_empty());
    }
}
