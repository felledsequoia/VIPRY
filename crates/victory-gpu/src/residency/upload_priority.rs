//! Highest residency priority for card memory the CPU maps
//! (`VICTORY_UMA_UPLOAD_PRIORITY=1`; off by default).
//!
//! Over its video memory budget Windows demotes heaps to system memory. These
//! buffers are read by shaders through the resizable BAR: if one is demoted,
//! those reads cross the bus. The switch asks the driver to demote other heaps
//! first. Opt-in because it changes which heaps stay in the card's memory.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESIDENCY_PRIORITY_MAXIMUM, ID3D12Device, ID3D12Device1, ID3D12Pageable, ID3D12Resource,
};
use windows::core::Interface;

fn wanted_from(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Whether the switch is on (read once).
fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted_from(std::env::var("VICTORY_UMA_UPLOAD_PRIORITY").ok().as_deref()))
}

static WARNED: AtomicBool = AtomicBool::new(false);
static SAID: AtomicBool = AtomicBool::new(false);

/// Ask for `resource` to stay resident when the card's memory is over budget.
/// Only called for a buffer in a `D3D12_HEAP_TYPE_GPU_UPLOAD` heap.
pub(crate) fn apply(device: &ID3D12Device, resource: &ID3D12Resource, size: u64) {
    if !wanted() {
        return;
    }
    let (device, object) = match device
        .cast::<ID3D12Device1>()
        .and_then(|d| resource.cast::<ID3D12Pageable>().map(|p| (d, p)))
    {
        Ok(pair) => pair,
        Err(e) => {
            warn_once(format_args!("no device with SetResidencyPriority: {e}"));
            return;
        }
    };
    let objects = [Some(object)];
    let priorities = [D3D12_RESIDENCY_PRIORITY_MAXIMUM];
    // SAFETY: one live pageable of this device, and one priority for it.
    let set = unsafe {
        device.SetResidencyPriority(objects.len() as u32, objects.as_ptr(), priorities.as_ptr())
    };
    match set {
        Ok(()) => {
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::info!(
                    mib = size >> 20,
                    "VICTORY_UMA_UPLOAD_PRIORITY: a GPU_UPLOAD buffer has the highest residency priority"
                );
            }
        }
        Err(e) => warn_once(format_args!("SetResidencyPriority: {e}")),
    }
}

fn warn_once(message: std::fmt::Arguments<'_>) {
    if !WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(%message, "VICTORY_UMA_UPLOAD_PRIORITY: could not prioritize a GPU_UPLOAD buffer");
    }
}

#[cfg(test)]
mod tests {
    use super::wanted_from;

    #[test]
    fn only_one_turns_it_on() {
        assert!(wanted_from(Some("1")));
        assert!(wanted_from(Some(" 1 ")));
        assert!(!wanted_from(Some("0")));
        assert!(!wanted_from(Some("true")));
        assert!(!wanted_from(None));
    }
}
