//! Zero a guarded line with ordinary stores (on by default; `VICTORY_CLZERO_FAULT=0`
//! turns it off).
//!
//! The console's `clzero` faults like a store when the line is guarded; the
//! write-watch guard opens the block and the store completes. Our emulation
//! raises an illegal instruction instead, which that handler never sees, so
//! a `clzero` on a guarded line ended the run. With the switch on (the default), a line
//! the host marked read-only or reserved is zeroed with stores from the
//! handler: they fault into the same handler a title store would. Free
//! memory is still left to the title's exception.

/// Whether guarded lines are zeroed through a fault.
pub(crate) fn on() -> bool {
    std::env::var("VICTORY_CLZERO_FAULT").is_ok_and(|v| v.trim() != "0")
        || std::env::var_os("VICTORY_CLZERO_FAULT").is_none()
}

/// Zeroes the 64-byte line at `line` through ordinary stores. Returns false,
/// having written nothing, when the line is free memory.
///
/// # Safety
/// The title owns the line, as it owns the line of the instruction being
/// emulated. A fault here is resolved by the runtime's handlers or ends the
/// run, as a store of the title would.
pub(crate) unsafe fn zero(line: usize) -> bool {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let found = unsafe { VirtualQuery(line as *const _, &mut m, size_of_val(&m)) } != 0;
    if !found || (m.State != MEM_COMMIT && m.State != MEM_RESERVE) {
        return false;
    }
    let words = line as *mut u64;
    for i in 0..8 {
        // SAFETY: see the function's contract.
        unsafe { words.add(i).write_volatile(0) };
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    #[test]
    fn a_committed_line_is_zeroed_and_free_memory_is_left_alone() {
        // SAFETY: the test's own page, released at the end.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        // SAFETY: the committed page above.
        unsafe { std::slice::from_raw_parts_mut(base as *mut u8, 128) }.fill(0xaa);
        // SAFETY: the line is the test's, committed and writable.
        assert!(unsafe { zero(base + 0x20) });
        // SAFETY: read back after the stores above.
        let bytes = unsafe { std::slice::from_raw_parts(base as *const u8, 128) };
        assert!(bytes[0x20..0x60].iter().all(|&b| b == 0));
        assert!(bytes[..0x20].iter().chain(&bytes[0x60..]).all(|&b| b == 0xaa));
        // SAFETY: address 1 is not a line the test owns.
        assert!(!unsafe { zero(1) });
        // SAFETY: the test's own allocation.
        unsafe { VirtualFree(base as _, 0, MEM_RELEASE) };
    }
}
