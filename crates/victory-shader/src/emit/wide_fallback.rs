//! The wave-wide form as the last resort (`VICTORY_WAVE_WIDE_FALLBACK=1`): a wave64 compute
//! program that no other form lowers on a host of 32-lane waves is translated once more as
//! `VICTORY_WAVE_WIDE=1` has it for every program ([`super::widen`]: the per-lane branches
//! the code around needs both host waves for are taken by the whole wave, at two group
//! barriers each).
//!
//! Only a program that would be dropped changes: `VICTORY_WAVE_WIDE=1` for all programs lost
//! the card on two that translate without it. From trustno1-coder 9bba2a208 (GPL-3.0; 77 of the
//! 79 programs the title's set had refused translated so), here off by default, without the
//! per-program skip list. The shader cache keys on the switch (`build.rs`).

use super::{HostShader, ShaderError, lower};

/// Whether `VICTORY_WAVE_WIDE_FALLBACK=1`.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_WAVE_WIDE_FALLBACK").is_some_and(|v| v == "1"))
}

thread_local! {
    /// [`with_wide`] is running.
    static ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A test's choice for [`on`], for its thread only.
    #[cfg(test)]
    pub(super) static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Whether the wide form is taken for every program now.
pub(super) fn active() -> bool {
    ACTIVE.get()
}

fn enabled() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    on()
}

/// Whether `r` is a wave64 program left at 64 lanes on a 32-lane host, and so dropped.
pub(super) fn refused(r: &Result<HostShader, ShaderError>) -> bool {
    matches!(r, Err(ShaderError::Unsupported { what, .. }) if *what == "no wave32 lowering for this wave64 program")
        && lower::host_max_wave() == 32
}

/// `first`, the translation as it is, or when that is refused and the switch is on the same
/// translation (`again`) with the wide form on, if that succeeds.
pub(super) fn or_wide(
    first: Result<HostShader, ShaderError>,
    again: impl FnOnce() -> Result<HostShader, ShaderError>,
) -> Result<HostShader, ShaderError> {
    if !(refused(&first) && enabled() && std::env::var_os("VICTORY_WAVE_WIDE").is_none()) {
        return first;
    }
    let was = ACTIVE.replace(true);
    let wide = again();
    ACTIVE.set(was);
    if wide.is_ok() { wide } else { first }
}
