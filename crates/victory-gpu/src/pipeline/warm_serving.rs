//! A warm library serving the run, and workers raised for a waiting draw.
//!
//! Port of trustno1 293eda4d5 (reimplemented against this tree).
//!
//! The slow list only grows: a pipeline once slow to make stays on it. From
//! a library an earlier run saved (and the host took) the slow ones load as
//! quickly as the others, so throttling them to a quarter of the workers at
//! the lowest priority lets hundreds of cached early pipelines spill into
//! world entry, where draws wait for them. With a warm library the limit is
//! lifted (`VICTORY_PIPELINE_SLOW=1` keeps it; `=0` never has it).
//!
//! Workers run at the lowest priority; the title keeps every core busy at
//! world entry and a draw waiting for a pipeline can stall behind a starved
//! worker. While a draw waits, the worker making its pipeline runs at normal
//! priority (`VICTORY_PIPELINE_BOOST=0`: off).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, OpenThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    THREAD_PRIORITY_LOWEST, THREAD_PRIORITY_NORMAL, THREAD_SET_LIMITED_INFORMATION,
};

/// This run's library: not open yet (0), new or refused (1), made from one an
/// earlier run saved that the host took (2).
static OPENED: AtomicU8 = AtomicU8::new(0);

/// Noted by the library when it opens.
pub(super) fn opened(warm: bool) {
    let _ = OPENED.compare_exchange(0, if warm { 2 } else { 1 }, Ordering::Relaxed, Ordering::Relaxed);
}

pub(super) fn warm() -> bool {
    OPENED.load(Ordering::Relaxed) == 2
}

/// A warm library serves the run when at most one pipeline in four that came
/// in so far was made afresh by the driver.
fn serving() -> bool {
    use super::library::{LOADED, MADE};
    warm() && MADE.load(Ordering::Relaxed) * 4 <= LOADED.load(Ordering::Relaxed)
}

/// `asked`: `Some(false)` no limit, `Some(true)` the cold limit always.
pub(super) fn slow_limit(cold: usize) -> usize {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| match std::env::var_os("VICTORY_PIPELINE_SLOW") {
        Some(v) if v == "0" => Some(false),
        Some(v) if v == "1" => Some(true),
        _ => None,
    });
    limit_for(asked, serving(), cold)
}

fn limit_for(asked: Option<bool>, warm: bool, cold: usize) -> usize {
    match asked {
        Some(false) => usize::MAX,
        Some(true) => cold,
        None if warm => usize::MAX,
        None => cold,
    }
}

fn boosting() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIPELINE_BOOST").is_none_or(|v| v != "0"))
}

/// A worker's own priority between boosts.
pub(super) fn base_priority(screens_only: bool) -> i32 {
    let lowest = !screens_only && std::env::var_os("VICTORY_PIPELINE_LOWEST").is_none_or(|v| v != "0");
    if lowest { THREAD_PRIORITY_LOWEST } else { THREAD_PRIORITY_BELOW_NORMAL }
}

/// Workers raised for a waiting draw, since the start.
static BOOSTED: AtomicU64 = AtomicU64::new(0);

pub(super) fn boosted() -> u64 {
    BOOSTED.load(Ordering::Relaxed)
}

/// Who makes a pipeline and how many draws wait for it.
#[derive(Default)]
pub(super) struct Boost {
    /// The worker's thread id, plus `1 << 32` for a screens-only worker; 0: none.
    maker: AtomicU64,
    waiters: AtomicU32,
}

impl Boost {
    /// The calling worker starts making this pipeline.
    pub(super) fn begin(&self, screens_only: bool) {
        // SAFETY: plain calls on our own thread.
        let me = unsafe { u64::from(GetCurrentThreadId()) } | (u64::from(screens_only) << 32);
        self.maker.store(me, Ordering::SeqCst);
        // Set at every pipeline: a waiting draw may have raised this thread
        // during the last one.
        let priority = if boosting() && self.waiters.load(Ordering::SeqCst) > 0 {
            BOOSTED.fetch_add(1, Ordering::Relaxed);
            THREAD_PRIORITY_NORMAL
        } else {
            base_priority(screens_only)
        };
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), priority) };
    }

    pub(super) fn end(&self) {
        self.maker.store(0, Ordering::SeqCst);
    }

    /// A draw starts waiting.
    pub(super) fn wait_begins(&self) {
        if self.waiters.fetch_add(1, Ordering::SeqCst) == 0 {
            self.set(true);
        }
    }

    /// A draw stops waiting; `unmade`: the pipeline is still being made.
    pub(super) fn wait_ends(&self, unmade: bool) {
        if self.waiters.fetch_sub(1, Ordering::SeqCst) == 1 && unmade {
            self.set(false);
        }
    }

    fn set(&self, up: bool) {
        if !boosting() {
            return;
        }
        let maker = self.maker.load(Ordering::SeqCst);
        if maker == 0 {
            return;
        }
        let (id, screens_only) = (maker as u32, maker >> 32 != 0);
        // SAFETY: a thread of this process by id; the handle is closed here.
        // A worker that moved on takes its base again at its next pipeline.
        unsafe {
            let thread = OpenThread(THREAD_SET_LIMITED_INFORMATION, 0, id);
            if thread.is_null() {
                return;
            }
            let priority = if up { THREAD_PRIORITY_NORMAL } else { base_priority(screens_only) };
            if SetThreadPriority(thread, priority) != 0 && up {
                BOOSTED.fetch_add(1, Ordering::Relaxed);
            }
            windows_sys::Win32::Foundation::CloseHandle(thread);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slow_limit_is_lifted_with_a_warm_library() {
        assert_eq!(limit_for(None, false, 3), 3);
        assert_eq!(limit_for(None, true, 3), usize::MAX);
        assert_eq!(limit_for(Some(true), true, 3), 3);
        assert_eq!(limit_for(Some(false), false, 3), usize::MAX);
    }
}
