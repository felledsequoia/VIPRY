//! One switch for DXGI tearing presents: `VICTORY_TEARING=1`, off by default.
//!
//! With the switch and DXGI support, our own swap chain is created with
//! `DXGI_FEATURE_PRESENT_ALLOW_TEARING` and presents use
//! `Present(0, DXGI_PRESENT_ALLOW_TEARING)`, so a frame is shown as soon as it
//! is presented instead of waiting for the next refresh. A refused present of
//! that kind turns them off for the rest of the run and is logged; the frame
//! is presented again at the next refresh. Frame generation's swap chain is
//! left alone, as is resize, which must keep the chain's flags.
//!
//! Sources, all GPL-3.0: trustno1-coder/VIctory-NVIDIA
//! `8fc22547c81a0ae6e2e9d0669f776854016fb8a1` (there on by default; a window
//! in front waited a refresh per frame, about 2 fps fewer than one behind
//! another, and an RTX 5070 showed white when these presents were refused);
//! VIctory-Lite `8fc22547c81a0ae6e2e9d0669f776854016fb8a1`; MiniVI
//! `076c60ff58b85d7f79c5619e463544b197661ae8`; ProjectLeonida/mandy
//! `4c4fb8b9af6d2b1b2edb27563ccd82450f85b008`; klbf-lab
//! `47b86212bfb69237c32ec20b0e0d84526a94dc3f`. Unmeasured on Proton/DXVK:
//! the flag's effect depends on vkd3d-proton and the compositor; do not
//! claim a frame-time win for it.

use std::sync::OnceLock;

use windows::Win32::Graphics::Dxgi::{
    DXGI_FEATURE_PRESENT_ALLOW_TEARING, DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING, IDXGIFactory2, IDXGIFactory5,
};
use windows::core::{BOOL, HRESULT, Interface};

/// `VICTORY_TEARING=1`; off by default until an A/B run on Proton.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TEARING").is_some_and(|v| v == "1"))
}

/// Whether our own swap chain may show frames as soon as they are presented.
pub(crate) fn supported(factory: &IDXGIFactory2) -> bool {
    if !on() {
        return false;
    }
    let Ok(factory) = factory.cast::<IDXGIFactory5>() else {
        tracing::info!("VICTORY_TEARING=1: the factory has no IDXGIFactory5; presents wait for the refresh");
        return false;
    };
    let mut allowed = BOOL(0);
    // SAFETY: a BOOL-sized answer for this feature.
    let asked = unsafe {
        factory.CheckFeatureSupport(
            DXGI_FEATURE_PRESENT_ALLOW_TEARING,
            (&raw mut allowed).cast(),
            std::mem::size_of_val(&allowed) as u32,
        )
    };
    let yes = asked.is_ok() && allowed.as_bool();
    tracing::info!(supported = yes, "VICTORY_TEARING=1: frames shown as soon as presented where DXGI allows it");
    yes
}

/// Flags for the swap chain, also used by `ResizeBuffers`, which may not
/// change them.
pub(crate) fn chain_flags(tearing: bool) -> DXGI_SWAP_CHAIN_FLAG {
    if tearing { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING } else { DXGI_SWAP_CHAIN_FLAG(0) }
}

/// Flags of a Present.
pub(crate) fn present_flags(tearing: bool) -> DXGI_PRESENT {
    if tearing { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) }
}

/// Tearing needs an interval of 0. Otherwise keep the present sync the host
/// was already using.
pub(crate) fn interval(tearing: bool, sync: u32) -> u32 {
    if tearing { 0 } else { sync }
}

/// A tearing Present was refused: turn them off for the rest of the run.
pub(crate) fn on_refused(presents: &mut bool, code: HRESULT) {
    tracing::warn!(%code, "a present shown at once was refused; presenting at the next refresh for the rest of the run (VICTORY_TEARING)");
    *presents = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tearing_uses_zero_interval_and_the_allow_flag() {
        assert_eq!(chain_flags(false), DXGI_SWAP_CHAIN_FLAG(0));
        assert_eq!(chain_flags(true), DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING);
        assert_eq!(present_flags(false), DXGI_PRESENT(0));
        assert_eq!(present_flags(true), DXGI_PRESENT_ALLOW_TEARING);
        assert_eq!(interval(false, 2), 2);
        assert_eq!(interval(true, 2), 0);
    }
}
