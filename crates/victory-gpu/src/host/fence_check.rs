//! Reject a fence that did not reach its target (`VICTORY_FENCE_CHECK=1`,
//! off by default).
//!
//! A background worker that waits on our fence can wake with the device
//! removed. The completed value then reports the removal sentinel instead
//! of a target, and publishing the waiting work as landed loses the
//! submission. With the switch on, the worker reports the failed wait
//! instead.

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};

/// Whether failed completions are rejected.
pub(crate) fn on() -> bool {
    std::env::var("VICTORY_FENCE_CHECK").is_ok_and(|v| v.trim() == "1")
}

/// Whether `completed` shows that a fence reached `target`.
pub(crate) fn reached(completed: u64, target: u64) -> bool {
    completed != u64::MAX && completed >= target
}

/// Waits for `target` on `fence` with this thread's private `event`, then
/// checks the value the fence reports.
///
/// # Safety
/// `event` and `fence` stay alive and owned by the caller for the wait.
pub(crate) unsafe fn wait(fence: &ID3D12Fence, target: u64, event: HANDLE) -> Result<(), String> {
    // SAFETY: by the caller.
    if let Err(e) = unsafe { fence.SetEventOnCompletion(target, event) } {
        return Err(format!("SetEventOnCompletion({target}) failed: {e}"));
    }
    let status = unsafe { WaitForSingleObject(event, INFINITE) };
    if status != WAIT_OBJECT_0 {
        return Err(format!("fence wait failed: {status:#x}"));
    }
    let completed = unsafe { fence.GetCompletedValue() };
    if !reached(completed, target) {
        return Err(format!("fence {completed} did not reach {target}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_removal_sentinel_is_not_a_completion() {
        assert!(!reached(u64::MAX, 1));
        assert!(!reached(6, 7));
        assert!(reached(7, 7));
        assert!(reached(8, 7));
    }
}
