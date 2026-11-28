//! Refuse typed unordered views in formats the host cannot store to
//! (`VICTORY_TYPED_UAV_CHECK=1`, off by default).
//!
//! A view in a format the host does not list for typed unordered access
//! removes the device when it is made. The check asks the host once per
//! format and keeps the answer, so a view in such a format is left null and
//! its writes are dropped rather than losing the whole run.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_FEATURE_DATA_FORMAT_SUPPORT, D3D12_FEATURE_FORMAT_SUPPORT, D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW,
};

/// Whether the check is asked for.
pub(crate) fn on() -> bool {
    std::env::var("VICTORY_TYPED_UAV_CHECK").is_ok_and(|v| v.trim() == "1")
}

/// Whether `format` is typed (its family starts with a typeless format).
pub(crate) fn typed(format: u32) -> bool {
    let family = crate::resource::family(format);
    !(family == format && crate::resource::family(format + 1) == format)
}

/// Whether the host stores to typed unordered views of `format`.
pub(crate) fn supports(format: u32) -> bool {
    static SUPPORT: OnceLock<Mutex<HashMap<u32, bool>>> = OnceLock::new();
    let support = SUPPORT.get_or_init(|| Mutex::new(HashMap::new()));
    let mut support = support.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&ok) = support.get(&format) {
        return ok;
    }
    let mut data = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(format as i32),
        ..Default::default()
    };
    // SAFETY: a plain query into a struct of its own size.
    let ok = crate::host::host().is_some_and(|h| {
        unsafe {
            h.device.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&raw mut data).cast(),
                size_of_val(&data) as u32,
            )
        }
        .is_ok()
            && data.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
    });
    tracing::info!(format, ok, "host support for a typed unordered view");
    support.insert(format, ok);
    ok
}
