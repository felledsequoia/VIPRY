//! Continuous background texture staging/upload worker (`VICTORY_TEXTURE_THREAD=1`, off by default).
//!
//! Prioritizes due bindless texture slots by how many draws read each texture in recent frames,
//! and submits their first uploads on the dedicated copy queue (`crate::texture::ahead`), preserving
//! all fence, residency, and dirty-tracking invariants.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock};

use crate::descriptor::View;
use crate::descriptor::host::Told;
use crate::object::This;

/// Whether the background texture upload thread is enabled (`VICTORY_TEXTURE_THREAD=1`).
pub(crate) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_TEXTURE_THREAD") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TEXTURE_THREAD").is_some_and(|v| v != "0"))
}

struct DrawReads {
    frame: u64,
    counts: HashMap<usize, u32>,
}

static READS: Mutex<Option<DrawReads>> = Mutex::new(None);
static WAKE: (Mutex<Option<usize>>, Condvar) = (Mutex::new(None), Condvar::new());
static STARTED: OnceLock<()> = OnceLock::new();

/// Interval stats: [0] textures submitted, [1] bytes submitted, [2] prioritized (draw_reads > 0).
static STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Records that a draw read `resource` in the current frame.
pub(crate) fn record_draw_read(resource: This) {
    if !on() {
        return;
    }
    let frame = crate::frame::current();
    let mut guard = READS.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(|| DrawReads { frame, counts: HashMap::new() });
    if state.frame != frame {
        state.frame = frame;
        state.counts.retain(|_, c| {
            *c >>= 1;
            *c > 0
        });
    }
    let entry = state.counts.entry(resource as usize).or_insert(0);
    *entry = entry.saturating_add(1);
}

fn read_score(resource: This) -> u32 {
    let guard = READS.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().and_then(|s| s.counts.get(&(resource as usize)).copied()).unwrap_or(0)
}

/// Wakes the background texture worker with the active view heap.
pub(crate) fn notify(heap_this: This) {
    if !on() {
        return;
    }
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new().name("victory-tex-thread".into()).spawn(worker_loop);
    });
    let mut guard = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(heap_this as usize);
    WAKE.1.notify_one();
}

/// Logs and resets interval stats from the 5-second stats block in `host.rs`.
pub(crate) fn log(frames: f64) {
    if !on() {
        return;
    }
    let count = STATS[0].swap(0, Relaxed);
    let bytes = STATS[1].swap(0, Relaxed);
    let prioritized = STATS[2].swap(0, Relaxed);
    if count > 0 {
        let mb = bytes as f64 / (1 << 20) as f64;
        tracing::info!(
            "texture upload thread (VICTORY_TEXTURE_THREAD=1): {count} uploaded ({mb:.1} MB, {:.1} MB/frame), \
             {prioritized} prioritized by recent draws, {} in flight",
            mb / frames.max(1.0),
            crate::texture::ahead::in_flight()
        );
    }
}

fn worker_loop() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // SAFETY: sets priority of this worker thread only.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };

    loop {
        let heap_this = {
            let mut guard = WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_none() {
                guard = WAKE.1.wait(guard).unwrap_or_else(|e| e.into_inner());
            } else {
                guard = WAKE
                    .1
                    .wait_timeout(guard, std::time::Duration::from_millis(4))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
            *guard
        };
        let Some(heap_this) = heap_this else { continue };
        if !on() {
            continue;
        }
        run_batch(heap_this as This);
    }
}

fn run_batch(heap_this: This) {
    let memory = crate::host::host().and_then(|h| h.video_memory());
    if !crate::resource::room(memory) || !crate::residency::admit_texture_pass(false) {
        return;
    }
    if crate::texture::ahead::in_flight() >= 128 {
        return;
    }
    let heap = crate::descriptor::heap(heap_this);
    let Some(host) = heap.host() else { return };
    let frame = crate::frame::current();
    let (due, _known, _census) = host.texture_slots_due_known(frame, 1024);
    if due.is_empty() {
        return;
    }

    // Score due slots by recent draw reads so hot textures land first.
    let mut scored: Vec<(u32, u32, u64)> = due
        .into_iter()
        .map(|(index, write)| {
            let score = slot_resource(&heap, index).map_or(0, read_score);
            (score, index, write)
        })
        .collect();
    scored.sort_unstable_by(|a, b| b.0.cmp(&a.0));

    let mut told: Vec<(u32, u64, u64, Told)> = Vec::new();
    let mut submitted = 0usize;
    for (score, index, write) in scored {
        if submitted >= 64
            || !on()
            || crate::texture::ahead::in_flight() >= 128
            || crate::residency::upload_refused()
            || !crate::residency::admit_texture_pass(false)
        {
            break;
        }
        if try_upload_slot(&heap, host, index, write, score, frame, &mut told) {
            submitted += 1;
        }
    }
    if !told.is_empty() {
        host.texture_slots_told(&mut told);
    }
}

fn slot_resource(heap: &crate::descriptor::Heap, index: u32) -> Option<This> {
    let held = heap.handle(index).and_then(crate::descriptor::view)?;
    let placed = crate::descriptor::host::placed_texture(&held);
    match placed.as_ref().unwrap_or(&held) {
        View::Shader(resource, _) => Some(*resource as This),
        _ => None,
    }
}

fn try_upload_slot(
    heap: &crate::descriptor::Heap,
    host: &crate::descriptor::host::HostHeap,
    index: u32,
    write: u64,
    score: u32,
    frame: u64,
    told: &mut Vec<(u32, u64, u64, Told)>,
) -> bool {
    let Some(handle) = heap.handle(index) else { return false };
    let Some(held) = crate::descriptor::view(handle) else { return false };
    let (there, partly) = match &held {
        View::Placed(false, resource, desc) => {
            let address = u64::from(desc[10]) | u64::from(desc[11]) << 32;
            let first = crate::resource::first_mip(desc);
            let len = crate::resource::placed_bytes_from(resource, first).unwrap_or(1);
            let mapped = crate::texture::mapped_bytes(address as *const u8, len as usize);
            if mapped == 0 {
                return false;
            }
            (Some(mapped), (mapped < len).then_some(mapped))
        }
        _ => (None, None),
    };
    let placed = crate::descriptor::host::placed_texture(&held);
    if crate::residency::upload_refused() {
        return false;
    }
    let resource = match placed.as_ref().unwrap_or(&held) {
        View::Shader(r, _) => *r as This,
        _ => return false,
    };
    let Some(texture) = crate::resource::host_resource(resource) else { return false };
    if crate::residency::upload_refused()
        || !crate::texture::title_written(texture)
        || crate::texture::is_staged(resource)
        || !crate::pool::fresh(texture)
    {
        return false;
    }
    let first = match (&placed, &held) {
        (Some(_), View::Placed(_, _, desc)) => crate::resource::first_mip(desc),
        _ => 0,
    };
    if crate::texture::unchanged(resource, first) {
        return false;
    }
    let Some(ahead) = crate::texture::ahead::take_any(
        resource,
        first,
        there.filter(|_| partly.is_none()).unwrap_or(u64::MAX),
    ) else {
        return false;
    };
    use crate::texture::ahead::Taken;
    let (Taken::New(job) | Taken::Known(job)) = &ahead;
    host.texture_slot_show_ahead(job, index, handle);
    if let Taken::New(job) = &ahead {
        crate::texture::ahead::send(job);
    }
    let bytes = crate::texture::staged(resource, there.is_none()).map_or(0, |(b, _)| b);
    let _ = crate::texture::unstage(resource);
    STATS[0].fetch_add(1, Relaxed);
    STATS[1].fetch_add(bytes, Relaxed);
    if score > 0 {
        STATS[2].fetch_add(1, Relaxed);
    }
    let again = partly.map(|mapped| (frame + 1, mapped));
    told.push((index, write, 0, Told::Done(again)));
    true
}
