//! `VICTORY_MAPPED_WAVE=1` (off by default): callers of [`super::mapped`]
//! that come while another one waits for the card share its fence wait.
//!
//! Ported from neverresetbr/ICONIC-GDK-NVIDIA ebf709a5a
//! (`crates/victory-gpu/src/host.rs`, `mapped`; GPL-3.0), reimplemented in a
//! module of its own.
//!
//! Without the switch every new block of card memory takes the one lock,
//! sends a copy to the side queue and waits for it with the lock held: ten
//! threads making memory in the same tenth of a second wait ten fences, one
//! after the other. A copy sent after memory was made maps all memory made
//! before it, so with the switch one caller sends and waits (the lock is
//! free during the wait) and the others, whose memory was made before that
//! copy was sent, wait only for it. A caller whose request came after the
//! copy was sent starts the next wave.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

use super::*;

/// Whether the switch is on.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MAPPED_WAVE").is_some_and(|v| v == "1"))
}

struct State {
    aside: Option<Aside>,
    /// One caller is sending and waiting.
    flushing: bool,
    /// The newest request number whose memory is mapped.
    done: u64,
}

static STATE: Mutex<State> = Mutex::new(State { aside: None, flushing: false, done: 0 });
static WAKE: Condvar = Condvar::new();
/// Requests made so far, and the newest all of whose memory is mapped.
static REQUESTED: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);
/// Callers that waited for the card themselves, and that shared a wave.
static WAVES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Ends a wave: whatever happened, others may go, and with `succeeded` the
/// requests up to `target` are mapped.
struct Flush {
    target: u64,
    succeeded: bool,
}

impl Drop for Flush {
    fn drop(&mut self) {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if self.succeeded && self.target > state.done {
            state.done = self.target;
            DONE.store(state.done, Ordering::Release);
        }
        state.flushing = false;
        WAKE.notify_all();
    }
}

/// The side queue with its copy.
fn make_aside(device: &ID3D12Device) -> windows::core::Result<Aside> {
    // SAFETY: plain object creation; the objects the list names are kept.
    unsafe {
        let buffer = |kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES| -> windows::core::Result<ID3D12Resource> {
            let mut made: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: 256,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                state,
                None,
                &mut made,
            )?;
            made.ok_or_else(windows::core::Error::empty)
        };
        let from = buffer(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ)?;
        let to = buffer(D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST)?;
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COPY,
            ..Default::default()
        })?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COPY)?;
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COPY, &allocator, None)?;
        list.CopyBufferRegion(&to, 0, &from, 0, 16);
        list.Close()?;
        Ok(Aside {
            queue,
            list: list.cast()?,
            fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
            event: CreateEventW(None, false, false, None)?,
            value: 0,
            _keep: (allocator, [from, to]),
        })
    }
}

/// [`super::mapped`] with shared waits: the caller's memory is mapped when
/// this returns.
pub(super) fn mapped(device: &ID3D12Device) -> windows::core::Result<()> {
    let started = std::time::Instant::now();
    let want = REQUESTED.fetch_add(1, Ordering::SeqCst) + 1;
    let mut waited_gpu = false;
    if DONE.load(Ordering::Acquire) < want {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        while state.done < want {
            if state.flushing {
                state = WAKE.wait(state).unwrap_or_else(|e| e.into_inner());
                continue;
            }
            if state.aside.is_none() {
                state.aside = Some(make_aside(device)?);
            }
            // Every request up to this number was made before the copy below
            // is sent.
            let target = REQUESTED.load(Ordering::SeqCst);
            let Some(a) = state.aside.as_mut() else { return Ok(()) };
            // SAFETY: the list and fence are ours and kept.
            let (event, wait) = unsafe {
                a.queue.ExecuteCommandLists(&[Some(a.list.clone())]);
                a.value += 1;
                a.queue.Signal(&a.fence, a.value)?;
                let wait = a.fence.GetCompletedValue() < a.value;
                if wait {
                    a.fence.SetEventOnCompletion(a.value, a.event)?;
                }
                (a.event, wait)
            };
            state.flushing = true;
            drop(state);
            let mut end = Flush { target, succeeded: false };
            if wait {
                // SAFETY: `flushing` keeps every other thread off the event.
                unsafe { WaitForSingleObject(event, INFINITE) };
            }
            end.succeeded = true;
            drop(end);
            waited_gpu = true;
            break;
        }
    }
    let us = started.elapsed().as_micros() as u64;
    WAVES[usize::from(!waited_gpu)].fetch_add(1, Ordering::Relaxed);
    if waited_gpu {
        pacing::long_wait("mapped into the card's address space", us);
        MAPPED[0].fetch_add(1, Ordering::Relaxed);
    }
    MAPPED[1].fetch_add(us, Ordering::Relaxed);
    MAPPED[2].fetch_max(us, Ordering::Relaxed);
    let n = MAPPED[0].load(Ordering::Relaxed);
    if waited_gpu && (n == 1 || n.is_multiple_of(200)) {
        tracing::info!(
            "new card memory waited for until it is mapped (VICTORY_MAPPED_WAVE=1: callers share a fence wait), since the start: {n} fence waves, {} callers shared one, {:.1} ms, the longest {:.1} ms",
            WAVES[1].load(Ordering::Relaxed),
            MAPPED[1].load(Ordering::Relaxed) as f64 / 1000.0,
            MAPPED[2].load(Ordering::Relaxed) as f64 / 1000.0
        );
    }
    Ok(())
}
