//! A pipeline whose worker thread ended while making it.
//!
//! Under Wine a stack overflow in vkd3d-proton's DXIL-to-SPIR-V conversion
//! ends the thread without unwinding: no `Drop` runs and no panic is caught.
//! On this PC seven compute pipelines do it in every run (the log of
//! 2026-11-29: seven of eight workers "overflowed", then "(7 being made)" on
//! every frame line for the rest of the run). Three things stayed wrong:
//!
//! - the pipeline was made inside its `OnceLock`'s initialisation, which the
//!   dead thread held for good: no thread could complete it, and a caller
//!   that made it itself ([`super::now`]) waited for ever;
//! - nobody counted the pipeline as done, so "being made" never fell, and
//!   the slow-list place the worker held was never given back;
//! - the seven workers were gone: the title's pipelines were made by what
//!   was left.
//!
//! Now a worker notes what it is making ([`Slot`]); a watch looks every
//! half second whether a worker's thread has ended ([`reap`]). A pipeline of
//! a dead worker is made once more on a thread with a 4 GiB stack (reserved
//! only), and given up (`failed`: draws go without it, nobody waits for it)
//! if that thread ends too. The worker is started again. A plain fix, on by
//! default; `VICTORY_PIPELINE_RESCUE=0` gives such pipelines up at once.
//!
//! Reimplemented from coolfox 5e7faabe7 and 42b95b990 (GPL-3.0) onto this
//! tree's queue.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::{DONE, Pending, WAITING};
use crate::pipeline::host::HostPipeline;

/// The stack of the thread that makes a pipeline again: reserved only.
const RESCUE_STACK: usize = 4 << 30;

/// How often the watch looks, and how often a waiting caller does.
const LOOK_EVERY: Duration = Duration::from_millis(500);
const WAITER_LOOKS_EVERY: Duration = Duration::from_secs(1);

fn rescues() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PIPELINE_RESCUE").is_none_or(|v| v != "0"))
}

struct Job {
    pipeline: Arc<Pending>,
    /// From the slow list: its place in the slow count is given back.
    slow: bool,
}

/// What one pipeline thread is making.
pub(super) struct Slot {
    /// `Some(screens_only)` for a worker, started again if it ends.
    worker: Option<bool>,
    thread: AtomicU32,
    job: Mutex<Option<Job>>,
}

#[derive(Default)]
struct Registry {
    slots: Mutex<Vec<Arc<Slot>>>,
    /// Pipelines being made again, and the thread doing it.
    rescuing: Mutex<Vec<(Arc<Pending>, u32)>>,
}

static REGISTRY: Registry = Registry {
    slots: Mutex::new(Vec::new()),
    rescuing: Mutex::new(Vec::new()),
};

impl Registry {
    fn slot(&self, worker: Option<bool>) -> Arc<Slot> {
        let slot = Arc::new(Slot { worker, thread: AtomicU32::new(0), job: Mutex::new(None) });
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).push(slot.clone());
        slot
    }
}

fn current_thread() -> u32 {
    // SAFETY: a plain query of this thread.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

impl Slot {
    /// A slot for the calling thread (`worker`: a pipeline worker, `Some`
    /// whether it makes passes over the screen alone); starts the watch.
    pub(super) fn enter(worker: Option<bool>) -> Arc<Slot> {
        let slot = REGISTRY.slot(worker);
        slot.thread.store(current_thread(), Ordering::Release);
        watch();
        slot
    }

    pub(super) fn begin(&self, p: &Arc<Pending>, slow: bool) {
        *self.job.lock().unwrap_or_else(|e| e.into_inner()) = Some(Job { pipeline: p.clone(), slow });
    }

    pub(super) fn end(&self) {
        *self.job.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The thread leaves on purpose (a spare took its place).
    pub(super) fn leave(&self) {
        self.end();
        REGISTRY
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|s| !std::ptr::eq(s.as_ref(), self));
    }
}

fn watch() {
    static WATCH: OnceLock<()> = OnceLock::new();
    WATCH.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("victory-pipelines-reap".into()).spawn(|| {
            loop {
                std::thread::sleep(LOOK_EVERY);
                reap();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no watch of the pipeline workers' threads");
        }
    });
}

/// Whether thread `id` has ended (or cannot be opened: gone).
fn ended(id: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenThread, WaitForSingleObject};
    // SAFETY: plain calls; the handle is closed here.
    unsafe {
        let handle = OpenThread(0x0010_0000, 0, id); // SYNCHRONIZE
        if handle.is_null() {
            return true;
        }
        let ended = WaitForSingleObject(handle, 0) == WAIT_OBJECT_0;
        CloseHandle(handle);
        ended
    }
}

/// Looks at the threads that make pipelines; see the module's text.
pub(super) fn reap() {
    reap_in(&REGISTRY, &rescue);
}

fn reap_in(registry: &Registry, rescuer: &dyn Fn(Arc<Pending>) -> Option<u32>) {
    let dead: Vec<Arc<Slot>> = {
        let mut slots = registry.slots.lock().unwrap_or_else(|e| e.into_inner());
        let (dead, alive) = std::mem::take(&mut *slots)
            .into_iter()
            .partition(|s| matches!(s.thread.load(Ordering::Acquire), id if id != 0 && ended(id)));
        *slots = alive;
        dead
    };
    for slot in dead {
        let job = slot.job.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(Job { pipeline: p, slow }) = job {
            if slow {
                super::slow_released();
            }
            let _ = WAITING.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |w| Some(w.saturating_sub(1)));
            if p.made.get().is_none() {
                let made_again = rescues() && !p.rescued.swap(true, Ordering::AcqRel) && {
                    match rescuer(p.clone()) {
                        Some(thread) => {
                            registry.rescuing.lock().unwrap_or_else(|e| e.into_inner()).push((p.clone(), thread));
                            true
                        }
                        None => false,
                    }
                };
                tracing::warn!(
                    pipeline = %super::hashes(&p),
                    key = %p.key,
                    made_again,
                    "a pipeline worker ended while making a pipeline (a stack overflow in the host's compiler?): \
                     made again on a thread with a larger stack if `made_again` (VICTORY_PIPELINE_RESCUE=0: not), \
                     else its draws go without it; the worker is started again"
                );
                if !made_again {
                    give_up(&p);
                }
            }
        }
        if let Some(screens_only) = slot.worker {
            static STARTED: AtomicU32 = AtomicU32::new(0);
            let n = STARTED.fetch_add(1, Ordering::Relaxed) + 1;
            super::spawn_worker(format!("victory-pipelines-again-{n}"), screens_only);
        }
    }
    let gone: Vec<Arc<Pending>> = {
        let mut rescuing = registry.rescuing.lock().unwrap_or_else(|e| e.into_inner());
        let (gone, alive) =
            std::mem::take(&mut *rescuing).into_iter().partition(|(p, id)| p.made.get().is_some() || ended(*id));
        *rescuing = alive;
        gone.into_iter().map(|(p, _)| p).collect()
    };
    for p in gone {
        if p.made.get().is_none() {
            tracing::warn!(
                pipeline = %super::hashes(&p),
                key = %p.key,
                "making a pipeline ended its thread again, with a stack of 4 GiB: its draws go without it"
            );
            give_up(&p);
        }
    }
}

/// `p` is not made: its draws go without it and nobody waits for it.
fn give_up(p: &Pending) {
    p.failed.store(true, Ordering::Release);
    let (lock, done) = &DONE;
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    done.notify_all();
}

/// Makes `p` on a thread with [`RESCUE_STACK`]; the thread's id if it started.
fn rescue(p: Arc<Pending>) -> Option<u32> {
    rescue_with(p, |p| HostPipeline::new(&p.shaders, p.graphics.as_deref()))
}

fn rescue_with(
    p: Arc<Pending>,
    build: impl FnOnce(&Pending) -> Option<HostPipeline> + Send + 'static,
) -> Option<u32> {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("victory-pipeline-rescue".to_owned())
        .stack_size(RESCUE_STACK)
        .spawn(move || {
            let _ = tell.send(current_thread());
            let made = catch_unwind(AssertUnwindSafe(|| build(&p))).unwrap_or(None);
            let _ = p.made.set(made);
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        })
        .ok()?;
    told.recv().ok()
}

/// Makes `p` with `build` unless it is made; or waits for the thread making
/// it until it is made or given up. Not inside `made`'s initialisation: a
/// thread that ends there holds it for good.
pub(super) fn make_with(p: &Pending, build: impl FnOnce() -> Option<HostPipeline>) {
    if p.made.get().is_some() {
        return;
    }
    if p.building.swap(true, Ordering::AcqRel) {
        let (lock, done) = &DONE;
        let mut looked = Instant::now();
        while p.made.get().is_none() && !p.failed.load(Ordering::Acquire) {
            {
                let held = lock.lock().unwrap_or_else(|e| e.into_inner());
                if p.made.get().is_some() || p.failed.load(Ordering::Acquire) {
                    break;
                }
                // (timed: a notification may come between the test and the wait)
                let _ = done.wait_timeout(held, Duration::from_millis(50));
            }
            if looked.elapsed() >= WAITER_LOOKS_EVERY {
                reap();
                looked = Instant::now();
            }
        }
        return;
    }
    // A build that unwinds hands the claim back: the next caller makes it.
    struct Claim<'a>(&'a Pending, bool);
    impl Drop for Claim<'_> {
        fn drop(&mut self) {
            if self.1 {
                self.0.building.store(false, Ordering::Release);
            }
        }
    }
    let mut claim = Claim(p, true);
    crate::memguard::take_deferred();
    let made = build();
    // A compile the memory guard put off is not a refusal: made again later.
    if made.is_none() && crate::memguard::take_deferred() {
        super::defer::put_off(p);
        return;
    }
    let _ = p.made.set(made);
    claim.1 = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that ends while making a pipeline without unwinding
    /// (ExitThread: what a stack overflow in vkd3d-proton does under Wine)
    /// leaves it "being made". A second caller waits; the rescue makes it
    /// and wakes it, or, ending its thread too, [`reap_in`] gives it up.
    #[test]
    fn a_pipeline_whose_maker_ended_is_made_again_or_given_up() {
        for rescue_ends_too in [false, true] {
            let registry = Arc::new(Registry::default());
            let p = Arc::new(Pending::new(Vec::new(), None));
            WAITING.fetch_add(1, Ordering::Relaxed);
            let slot = registry.slot(None);
            let (maker, slot2, registry2) = (p.clone(), slot.clone(), registry.clone());
            std::thread::spawn(move || {
                slot2.thread.store(current_thread(), Ordering::Release);
                slot2.begin(&maker, false);
                let _ = &registry2;
                make_with(&maker, || {
                    // SAFETY: ends this test thread, which holds nothing but `maker`'s claim.
                    unsafe { windows::Win32::System::Threading::ExitThread(0) }
                });
            });
            let started = Instant::now();
            while !p.building.load(Ordering::Acquire) && started.elapsed() < Duration::from_secs(10) {
                std::thread::yield_now();
            }
            let (tell, told) = std::sync::mpsc::channel();
            let q = p.clone();
            std::thread::spawn(move || {
                make_with(&q, || panic!("the second caller must not make it too"));
                let _ = tell.send(q.made.get().is_some());
            });
            assert!(told.recv_timeout(Duration::from_millis(300)).is_err(), "the second caller waits");
            let rescuer = move |p: Arc<Pending>| {
                rescue_with(p, move |_| {
                    if rescue_ends_too {
                        // SAFETY: as above, the rescue thread.
                        unsafe { windows::Win32::System::Threading::ExitThread(0) }
                    }
                    None
                })
            };
            let started = Instant::now();
            while !(p.made.get().is_some() || p.failed.load(Ordering::Acquire)) && started.elapsed() < Duration::from_secs(10) {
                reap_in(&registry, &rescuer);
                std::thread::sleep(Duration::from_millis(20));
            }
            if rescue_ends_too {
                assert!(p.failed.load(Ordering::Acquire), "given up once the rescue ended too");
                assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(false));
            } else {
                assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(true), "made by the rescue");
                assert!(!p.failed.load(Ordering::Acquire));
            }
        }
    }
}
