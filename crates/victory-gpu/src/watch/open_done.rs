//! A write fault on a block another thread is opening waits for that one's
//! change of protection by a bit, not by asking Windows whether the address
//! is writable (`VICTORY_FAULT_OPEN_DONE`, on; `=0`: asks, as before).
//!
//! `VirtualQuery` took 0.3 to 0.4 ms a call on the title's threads in a
//! cutscene, 35 to 46 calls a frame (11 to 15 ms a frame in the fork this is
//! from), because it waits for the address space behind the opening fault's
//! change of protection (and on Wine it takes the virtual mutex). The bit
//! the opening fault sets once the change is made answers the question;
//! the write is then made again with no question asked, a few times in a
//! row for one address, after which the old asking decides.
//!
//! Ported from readmet3xt-lab/foxhound 4349ab56e (GPL-3.0), reimplemented
//! in a module of its own against this tree's fault handler.

use super::Bits;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Of the blocks in `OPENING`, those whose protection the fault has changed:
/// read-write from here until the fault is settled. Set after the change,
/// cleared by `settle` before `OPENING`'s bit is.
static OPEN_DONE: Bits = Bits::new();

/// Whether the bit answers a waiting fault (`VICTORY_FAULT_OPEN_DONE=0`:
/// Windows is asked, as before).
pub(super) fn on() -> bool {
    crate::toggled!("VICTORY_FAULT_OPEN_DONE")
}

/// The opening fault changed the block's protection.
pub(super) fn done(block: usize) {
    OPEN_DONE.set(block);
}

/// The opening fault is settled (or never changed anything).
pub(super) fn clear(block: usize) {
    OPEN_DONE.clear(block);
}

thread_local! {
    /// The address this thread's last write fault was sent back to without a
    /// question to Windows, how often in a row, and when last.
    static AGAIN: Cell<(usize, u32, Option<Instant>)> = const { Cell::new((0, 0, None)) };
}

/// Write faults sent back by [`again`] since the last [`faults_again`].
static FAULTS_AGAIN: AtomicU64 = AtomicU64::new(0);

/// Whether this thread's write to `at`, which faulted, is made again with no
/// question asked: the block is open by what our bits say, so the write goes
/// through. `most` times in a row for one address (each within a millisecond
/// of the one before); after that `false`, and the caller asks Windows, as
/// before: what is read-only for another reason than ours faults `most`
/// times more and is then looked at as it always was.
pub(super) fn again(at: usize, most: u32) -> bool {
    const NEAR: Duration = Duration::from_millis(1);
    let now = Instant::now();
    let (last, times, when) = AGAIN.get();
    let times = if last == at && when.is_some_and(|when| now.duration_since(when) < NEAR) { times } else { 0 };
    if times >= most {
        AGAIN.set((at, times, Some(now)));
        return false;
    }
    AGAIN.set((at, times + 1, Some(now)));
    FAULTS_AGAIN.fetch_add(1, Ordering::Relaxed);
    true
}

/// [`again`]'s count since the last call, for a line of the log.
#[allow(dead_code)]
pub(crate) fn faults_again() -> u64 {
    FAULTS_AGAIN.swap(0, Ordering::Relaxed)
}

/// Waits for another thread's opening of `block` (which `at` is in) and says
/// whether the write is to be made again: the opening is done and this
/// thread's write has not come back more than a few times. `false`: the
/// caller goes on to the lock, as when the wait ran out. Waits 2 ms at most,
/// spinning for the first 100 microseconds, then giving up the processor
/// between looks (the change itself took 0.6 to 0.75 ms where the address
/// space was busy).
pub(super) fn wait(block: usize, at: usize, opening: &Bits, mine: bool) -> bool {
    const LONGEST: u128 = 2_000;
    const MOST: u32 = 8;
    let began = Instant::now();
    while opening.any(block, block + 1) {
        if OPEN_DONE.any(block, block + 1) {
            return mine && again(at, MOST);
        }
        let us = began.elapsed().as_micros();
        if us >= LONGEST {
            break;
        }
        if us < 100 {
            for _ in 0..64 {
                std::hint::spin_loop();
            }
        } else {
            std::thread::yield_now();
        }
    }
    false
}
