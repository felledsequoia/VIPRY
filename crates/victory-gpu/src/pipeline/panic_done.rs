//! Finish a pipeline build that panics (`VICTORY_PIPELINE_PANIC_DONE=1`, off
//! by default).
//!
//! A worker that panics while making a host pipeline leaves the queue entry
//! empty, so threads waiting on it keep waiting. With the switch on, a panic
//! records the default result instead and the entry is completed like any
//! other.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;

/// Whether panics are caught.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_PIPELINE_PANIC_DONE").is_ok_and(|v| v.trim() == "1"))
}

/// Runs `build`, returning its default value instead of unwinding when it
/// panics and the switch is on.
pub(crate) fn caught<T: Default>(build: impl FnOnce() -> T) -> T {
    caught_with(on(), build)
}

fn caught_with<T: Default>(on: bool, build: impl FnOnce() -> T) -> T {
    if !on {
        return build();
    }
    match catch_unwind(AssertUnwindSafe(build)) {
        Ok(value) => value,
        Err(_) => {
            tracing::warn!("a host pipeline build panicked; the entry is finished without a pipeline");
            T::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panicking_build_is_finished_only_when_asked() {
        assert_eq!(caught_with::<Option<u32>>(false, || Some(7)), Some(7));
        assert_eq!(caught_with::<Option<u32>>(true, || Some(7)), Some(7));
        assert_eq!(caught_with::<Option<u32>>(true, || panic!("synthetic")), None);
    }
}
