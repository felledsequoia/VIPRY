//! `VICTORY_RT_ON` (on by default; `VICTORY_RT_ON=0` turns it off): the master switch for the title's own
//! ray tracing. It stands for what the separate switches would say for a run
//! with real structures:
//!
//! - every ray walk reads its nodes (`VICTORY_RT_MISS` is ignored: with a
//!   structure builder running, "every ray a miss" would throw the
//!   structures away);
//! - the NaN scrub runs (`VICTORY_NAN_SCRUB`): the ray programs' shading
//!   made black suns and black blobs on NVIDIA before it existed.
//!
//! `victory-gpu` reads the same switch for the passes: the structure builder
//! runs, the resolve and ray-activation passes run, and the lists of
//! ray-only passes in `scripts/rt_*` are not applied.
//!
//! Part of the translation: the shader cache keys on every `VICTORY_*` this
//! crate reads (`build.rs`).

/// Whether `value` (the switch's setting, `None` for unset) leaves it on: it
/// does unless it is `0`.
pub(super) fn decide(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

/// Whether ray tracing is on: unless `VICTORY_RT_ON=0`.
pub fn rt_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| decide(std::env::var_os("VICTORY_RT_ON").as_deref()))
}

/// What `VICTORY_RT_MISS` says once `VICTORY_RT_ON` has been decided: with
/// ray tracing off (`VICTORY_RT_ON=0`) it still applies.
pub(super) fn miss_with(rt_on: bool, miss: Option<&std::ffi::OsStr>) -> bool {
    !rt_on && miss.is_some_and(|v| v == "1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn only_zero_turns_it_off() {
        assert!(decide(Some(OsStr::new("1"))));
        assert!(!decide(Some(OsStr::new("0"))));
        assert!(decide(Some(OsStr::new("true"))));
        assert!(decide(None), "on by default");
    }

    #[test]
    fn rt_on_overrides_rt_miss() {
        let one = Some(OsStr::new("1"));
        assert!(miss_with(false, one));
        assert!(!miss_with(true, one));
        assert!(!miss_with(false, None));
        assert!(!miss_with(true, None));
    }
}
