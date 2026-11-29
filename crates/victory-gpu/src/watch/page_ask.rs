//! A fault asks Windows about its one page before the region around it
//! (`VICTORY_PAGE_ASK=0`: the region only, as before).
//!
//! `VirtualQuery` answers for the whole run of pages around an address that are alike and walks to
//! the end of it to say how long it is, with the address space held against every change of
//! protection meanwhile; a title thread whose write faulted on a block another thread had just
//! opened asks so (`writable`), as does a read that met a change of mapping (`readable_view`).
//! `QueryWorkingSetEx` says what one page is and walks nothing. The answer is the same, so nothing
//! that is drawn changes; where Windows does not have the page in memory the region is asked.
//!
//! From mandy 8361d0374 (GPL-3.0), after KyleS98/VIctory-Neo 0fb1e38; reimplemented here, without
//! the counters.

/// Whether the one page is asked about first.
pub(super) fn page_ask() -> bool {
    crate::toggled!("VICTORY_PAGE_ASK")
}

/// What Windows says of the one page `at` lies in, where it has that page in memory: its protection,
/// and whether it is a page that can be shared (a view's). `None`: the page is not in memory (never
/// touched, trimmed, reserved, free), or Windows would not say; the region says then.
pub(super) fn page_protection(at: usize) -> Option<(u32, bool)> {
    use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: plain data, the address asked about in it.
    let mut info: PSAPI_WORKING_SET_EX_INFORMATION = unsafe { std::mem::zeroed() };
    info.VirtualAddress = at as *mut _;
    // SAFETY: our own process; one record of that size.
    let ok = unsafe {
        K32QueryWorkingSetEx(GetCurrentProcess(), std::ptr::from_mut(&mut info).cast(), size_of_val(&info) as u32)
    } != 0;
    // SAFETY: every form of the answer is these bits.
    let flags = unsafe { info.VirtualAttributes.Flags };
    // Bit 0: the page is in memory; then bits 4 to 14 are its protection and bit 15 says that it can
    // be shared.
    (ok && flags & 1 != 0).then(|| (((flags >> 4) & 0x7ff) as u32, flags >> 15 & 1 != 0))
}
