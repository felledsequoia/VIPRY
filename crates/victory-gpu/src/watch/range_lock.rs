//! Byte ranges held by reads of title memory in place and by changes of its
//! mapping. A read and a change wait for each other only where their bytes
//! meet. A change that waits keeps new reads of its bytes out, so one read
//! after another cannot keep it waiting.
//!
//! Ported from the range lock in Proudnoob4/victory-perf
//! (`0de9fb05e7afb03ea44b074ba320a5d257e0059c`, GPL-3.0), which ports the
//! DexNom per-range memory remap lock. The writer-drain rule also appears in
//! CCS03 (`812ce325d5097c7ad6d48bccf160a1feab1912e7`, GPL-3.0). Off unless
//! `VICTORY_MAPPING_RANGES=1`; with the switch off the old lock over all of
//! title memory is used and this module is never entered.

use std::ops::Range;
use std::sync::{Condvar, Mutex, MutexGuard};

struct Mapping {
    /// The bytes of a change under way, or of one waiting for readers. Only
    /// one change is active at a time; `WRITER` serialises them.
    changing: Option<Range<usize>>,
    /// The bytes held by reads in place.
    readers: Vec<Range<usize>>,
}

static MAPPING: Mutex<Mapping> = Mutex::new(Mapping {
    changing: None,
    readers: Vec::new(),
});
static WRITER: Mutex<()> = Mutex::new(());
static CHANGED: Condvar = Condvar::new();

/// Whether reads and changes hold only the bytes they touch. Read once.
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_MAPPING_RANGES")
}

fn meets(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start.max(b.start) < a.end.min(b.end)
}

fn lock() -> MutexGuard<'static, Mapping> {
    MAPPING.lock().unwrap_or_else(|e| e.into_inner())
}

/// One change of mapping under way. The `WRITER` guard is held until drop,
/// so a change that waits for readers has already claimed its bytes.
pub(crate) struct Remapping(#[allow(dead_code)] MutexGuard<'static, ()>);

/// Announce `[at, at + len)` before waiting for the reads over those bytes,
/// and hold it until drop.
pub(crate) fn remap(range: Range<usize>) -> Remapping {
    let writer = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = lock();
    state.changing = Some(range.clone());
    drop(
        CHANGED
            .wait_while(state, |s| s.readers.iter().any(|r| meets(r, &range)))
            .unwrap_or_else(|e| e.into_inner()),
    );
    Remapping(writer)
}

impl Drop for Remapping {
    fn drop(&mut self) {
        lock().changing = None;
        CHANGED.notify_all();
    }
}

/// The bytes held by a read in place, given up when dropped.
pub(crate) struct Reading(Range<usize>);

impl Drop for Reading {
    fn drop(&mut self) {
        let mut state = lock();
        if let Some(i) = state.readers.iter().position(|r| *r == self.0) {
            state.readers.swap_remove(i);
        }
        if state.changing.as_ref().is_some_and(|w| meets(w, &self.0)) {
            CHANGED.notify_all();
        }
    }
}

/// Wait for a change of `[at, at + len)` to end, then hold those bytes.
pub(crate) fn read(range: Range<usize>) -> Reading {
    let state = lock();
    let mut state = CHANGED
        .wait_while(state, |s| s.changing.as_ref().is_some_and(|w| meets(w, &range)))
        .unwrap_or_else(|e| e.into_inner());
    state.readers.push(range.clone());
    Reading(range)
}

/// Hold `[at, at + len)` now if no change of it is under way or waiting.
pub(crate) fn try_read(range: Range<usize>) -> Option<Reading> {
    let mut state = match MAPPING.try_lock() {
        Ok(state) => state,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    if state.changing.as_ref().is_some_and(|w| meets(w, &range)) {
        return None;
    }
    state.readers.push(range.clone());
    Some(Reading(range))
}

#[cfg(test)]
mod tests {
    use super::{read, remap, try_read};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    const AT: usize = 0x7e00_0000_0000;

    /// A change waits for a read of its bytes; a read waits for a change.
    #[test]
    fn overlapping_ranges_wait_for_each_other() {
        let reading = read(AT..AT + 0x2000);
        let changed = Arc::new(AtomicBool::new(false));
        let (began, wait) = mpsc::channel();
        let change = {
            let changed = changed.clone();
            std::thread::spawn(move || {
                began.send(()).unwrap();
                let _changing = remap(AT + 0x1000..AT + 0x3000);
                changed.store(true, Ordering::SeqCst);
            })
        };
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!changed.load(Ordering::SeqCst), "mapping changed under a read");
        drop(reading);
        change.join().unwrap();
        assert!(changed.load(Ordering::SeqCst));

        let changing = remap(AT..AT + 0x1000);
        let read_done = Arc::new(AtomicBool::new(false));
        let (began, wait) = mpsc::channel();
        let reader = {
            let read_done = read_done.clone();
            std::thread::spawn(move || {
                began.send(()).unwrap();
                let _reading = read(AT + 8..AT + 16);
                read_done.store(true, Ordering::SeqCst);
            })
        };
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(!read_done.load(Ordering::SeqCst), "read began under a change");
        drop(changing);
        reader.join().unwrap();
        assert!(read_done.load(Ordering::SeqCst));
    }

    /// Disjoint reads and changes go on at the same time.
    #[test]
    fn disjoint_ranges_go_on() {
        let reading = read(AT..AT + 0x1000);
        let (done, finished) = mpsc::channel();
        let change = std::thread::spawn(move || {
            let _changing = remap(AT + 0x1000..AT + 0x2000);
            done.send(()).unwrap();
        });
        assert_eq!(finished.recv_timeout(Duration::from_secs(10)), Ok(()), "disjoint bytes waited");
        change.join().unwrap();
        drop(reading);

        let changing = remap(AT..AT + 0x1000);
        let (done, finished) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let _reading = read(AT + 0x1000..AT + 0x2000);
            done.send(()).unwrap();
        });
        assert_eq!(finished.recv_timeout(Duration::from_secs(10)), Ok(()), "disjoint bytes waited");
        reader.join().unwrap();
        drop(changing);
    }

    /// A change that waits keeps new reads of its bytes out, not of others.
    #[test]
    fn waiting_change_keeps_new_reads_of_its_bytes_out() {
        let reading = read(AT..AT + 0x1000);
        let changed = Arc::new(AtomicBool::new(false));
        let (began, wait) = mpsc::channel();
        let change = {
            let changed = changed.clone();
            std::thread::spawn(move || {
                began.send(()).unwrap();
                let _changing = remap(AT + 8..AT + 16);
                changed.store(true, Ordering::SeqCst);
            })
        };
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(try_read(AT + 10..AT + 12).is_none(), "a read began over a change that waits");
        assert!(try_read(AT + 0x1000..AT + 0x1008).is_some());
        assert!(!changed.load(Ordering::SeqCst));
        drop(reading);
        change.join().unwrap();
        assert!(changed.load(Ordering::SeqCst));
    }
}
