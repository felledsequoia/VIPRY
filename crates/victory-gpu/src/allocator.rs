//! Global allocator choice for builds that include the optional allocator.
//!
//! The `mimalloc` feature builds the other allocator in; `VICTORY_ALLOC=mimalloc`
//! selects it at run time. Off by default, so ordinary builds use the system
//! allocator. Diagnostics builds keep the counting allocator in `copystat`,
//! which forwards here; release builds with the feature use `Selected`.

/// `VICTORY_ALLOC` in UTF-16, followed by a zero.
const NAME: [u16; 14] = [86, 73, 67, 84, 79, 82, 89, 95, 65, 76, 76, 79, 67, 0];
/// `mimalloc` in UTF-16, without a zero.
const MIMALLOC: [u16; 8] = [109, 105, 109, 97, 108, 108, 111, 99];

#[cfg(feature = "mimalloc")]
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
}

/// Read the switch without allocating: this runs from the global allocator.
#[cfg(feature = "mimalloc")]
fn asked_for_mimalloc() -> bool {
    static PICK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PICK.get_or_init(|| {
        let mut value = [0u16; 16];
        // SAFETY: the name is zero-terminated; the buffer is ours and its
        // length is passed to the host.
        let len = unsafe { GetEnvironmentVariableW(NAME.as_ptr(), value.as_mut_ptr(), value.len() as u32) };
        len > 0 && (len as usize) < value.len() && value[..len as usize] == MIMALLOC
    })
}

/// The allocator to use. The system allocator is the default.
#[cfg(feature = "mimalloc")]
pub(crate) fn backing() -> &'static (dyn std::alloc::GlobalAlloc + Send + Sync) {
    static SYSTEM: std::alloc::System = std::alloc::System;
    static OTHER: mimalloc::MiMalloc = mimalloc::MiMalloc;
    if asked_for_mimalloc() {
        &OTHER
    } else {
        &SYSTEM
    }
}

/// The system allocator, when the optional one was not built in.
#[cfg(not(feature = "mimalloc"))]
pub(crate) fn backing() -> &'static (dyn std::alloc::GlobalAlloc + Send + Sync) {
    static SYSTEM: std::alloc::System = std::alloc::System;
    &SYSTEM
}

/// The global allocator of a release build with the optional allocator built
/// in. Diagnostics builds use `copystat::Counting` instead.
#[cfg(all(feature = "mimalloc", not(feature = "diagnostics")))]
struct Selected;

// SAFETY: every call goes to the chosen allocator unchanged.
#[cfg(all(feature = "mimalloc", not(feature = "diagnostics")))]
unsafe impl std::alloc::GlobalAlloc for Selected {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe { backing().alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe { backing().alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: the caller's contract, passed on.
        unsafe { backing().dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the caller's contract, passed on.
        unsafe { backing().realloc(ptr, layout, new_size) }
    }
}

#[cfg(all(feature = "mimalloc", not(feature = "diagnostics")))]
#[global_allocator]
static HEAP: Selected = Selected;

#[cfg(all(test, feature = "mimalloc"))]
mod tests {
    #[test]
    fn the_switch_selects_the_other_allocator() {
        let asked = std::env::var("VICTORY_ALLOC").ok().as_deref() == Some("mimalloc");
        assert_eq!(super::asked_for_mimalloc(), asked);
    }
}
