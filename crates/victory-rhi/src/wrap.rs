//! Wrapping a function of the title: our function runs in its place and can call the title's through a trampoline.
//!
//! The site is checked, the stub (the moved start of the function and a jump back) built, and only then is the jump
//! written over the function's start (`tramp::plan`). A site that does not check leaves the function untouched.

use super::tramp::{self, ShadowSite};

unsafe extern "system" {
    fn VirtualProtect(addr: *mut u8, size: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: isize, addr: *const u8, size: usize) -> i32;
    fn GetCurrentProcess() -> isize;
}

/// Installs the wrapper over the title's function: makes the stub, then writes the jump. Returns the stub's address
/// (the title's original, callable) or why not; on failure the function is untouched.
pub(super) fn install(base: usize, size: usize, s: &ShadowSite, wrapper: usize) -> Result<usize, String> {
    let site = &s.site;
    let end = site.rva.checked_add(site.expected.len()).filter(|&e| e <= size);
    if end.is_none() {
        return Err(format!("{}: the site at {:#x} lies outside the image", site.name, site.rva));
    }
    let at = base + site.rva;
    // SAFETY: inside the mapped image (checked above); title code has not run yet.
    let actual = unsafe { std::slice::from_raw_parts(at as *const u8, site.expected.len()) };
    // The block comes first: its address is part of the plan. Stub: moved bytes + 14; island: 12.
    let stub_at = tramp::take(base + size, 64).ok_or_else(|| format!("{}: no room for a stub", site.name))?;
    let island_at = tramp::take(base + size, 16).ok_or_else(|| format!("{}: no room for a stub", site.name))?;
    let plan = tramp::plan(s, actual, at, stub_at, island_at, wrapper)?;
    if plan.stub.len() > 64 {
        return Err(format!("{}: the stub is too long", site.name));
    }
    // SAFETY: both places are ours (an executable block of our own), large enough.
    unsafe {
        std::ptr::copy_nonoverlapping(plan.stub.as_ptr(), stub_at as *mut u8, plan.stub.len());
        if let Some(island) = &plan.island {
            std::ptr::copy_nonoverlapping(island.as_ptr(), island_at as *mut u8, island.len());
        }
        FlushInstructionCache(GetCurrentProcess(), stub_at as *const u8, 64);
        FlushInstructionCache(GetCurrentProcess(), island_at as *const u8, 16);
    }
    let mut old = 0u32;
    // SAFETY: made writable for the copy and put back; the range was checked.
    unsafe {
        if VirtualProtect(at as *mut u8, plan.patch.len(), 0x40, &mut old) == 0 {
            return Err(format!("{}: the page could not be made writable", site.name));
        }
        std::ptr::copy_nonoverlapping(plan.patch.as_ptr(), at as *mut u8, plan.patch.len());
        VirtualProtect(at as *mut u8, plan.patch.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const u8, plan.patch.len());
    }
    Ok(stub_at)
}
