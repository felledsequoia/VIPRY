//! Compiled host pipelines kept on disk, and the title pipelines worth
//! starting early (decision 0007, "Pipeline cache").
//!
//! 1. Every host pipeline goes into the host's pipeline library, named by
//!    a hash of all that its host description holds (the translated
//!    shaders' code, which changes when a translation does, our root
//!    signature, the graphics state). The library is saved under the cache
//!    folder; the host refuses a library of another adapter or driver, and
//!    an entry whose description differs, so neither is ever used.
//! 2. The title pipelines a run drew or dispatched with are listed by a key
//!    known when the title creates them (their shader containers and
//!    graphics state); the next run hands those to the workers at
//!    creation, during loading.
//! 3. With `VICTORY_PIPELINE_WARMUP=1`, a run saves the source containers
//!    and graphics state of requested pipelines. On the next launch a
//!    reader feeds these recipes to the workers, most used first. A change
//!    to the translator rebuilds from the original containers.
//!
//! Library calls overlap: the host documents the library as safe to use
//! from several threads ("The pipeline library is thread-safe to use, and
//! will internally synchronize as necessary", `CreatePipelineLibrary`,
//! Thread Safety), with one exception kept here: two loads of the same
//! pipeline are made one after the other ([`same_name`]). Under one lock of
//! ours for every call, the eight workers made pipelines one at a time:
//! 87 to 96 of 110 looks at each worker found it waiting for that lock
//! (run 49), and an earlier run's 2,300 pipelines, all in the library, were
//! still being loaded 46 s into the opening cutscene.
//! `VICTORY_LIBRARY_LOCK=1`: one call at a time, as before.
//!
//! The library's file is mapped, not read into memory ([`Blob`]): the host
//! keeps pointing into the bytes it was made from for as long as it lives,
//! and read into a buffer they were 1,352 MB of the process's own memory
//! for the whole run (run 60), all of it in physical memory. Mapped, the
//! pages are the file's: only those the host reads are in memory, and the
//! system can drop them without writing them anywhere. A save writes the
//! new library through a mapping of the new file in the same way (a buffer
//! of the library's size was made, filled and written out at each save).
//! `VICTORY_LIBRARY_MAP=0`: read and written through buffers, as before.
//!
//! The mapped file's handle stays open for as long as the mapping lives
//! ([`holds`]). A save renames the new library over the file this run has
//! mapped, and with the handle closed Windows then gives up the old file's
//! contents: every page of the mapping that is not in memory at that
//! moment, or leaves memory later (the trim below, or Windows taking pages
//! back), reads as zeros from then on. The host's library reads such pages
//! as stored pipelines; the driver, handed a pipeline of zeros, removes the
//! device with DXGI_ERROR_DRIVER_INTERNAL_ERROR (runs 72, 73 and 82, each
//! within 5 ms of the first library call after a save and a trim; and the
//! library run 77 saved from such pages was refused by run 78). Measured
//! with a 64 MB file written past the system's cache, mapped and replaced:
//! 16,352 of 16,384 pages read zeros with the handle closed, none with it
//! open (the test below). `VICTORY_LIBRARY_HANDLE=0`: closed, as before.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};

use super::make::Pending;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{HSTRING, Interface, PCWSTR};

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Keeps the pipeline library and the early list in `dir` from now on.
pub fn use_pipeline_cache(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// The folder the library is kept in.
pub(super) fn folder() -> Option<PathBuf> {
    DIR.get().cloned()
}

/// Host pipelines created, loaded from the library, and title pipelines
/// started at creation, since the start.
pub(crate) static MADE: AtomicU64 = AtomicU64::new(0);
pub(crate) static LOADED: AtomicU64 = AtomicU64::new(0);

/// What the calls of [`pipeline`] cost, for the "saved" line: for loads from
/// the library, makes after a load that missed, and makes that bypassed the
/// library (static samplers, or no library), each the count, the sum and the
/// longest in microseconds. Written by the workers, read by the save.
static CALL_TIMES: [[AtomicU64; 3]; 3] = [const { [const { AtomicU64::new(0) }; 3] }; 3];
const LOAD_CALL: usize = 0;
const MISS_CALL: usize = 1;
const BYPASS_CALL: usize = 2;

/// Counts one call of `kind` that took `since` until now.
fn timed(kind: usize, since: std::time::Instant) {
    let us = since.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;
    let [count, sum, longest] = &CALL_TIMES[kind];
    count.fetch_add(1, Ordering::Relaxed);
    sum.fetch_add(us, Ordering::Relaxed);
    longest.fetch_max(us, Ordering::Relaxed);
}

/// The calls of `kind` as "count/sum ms/longest ms".
fn call_times(kind: usize) -> String {
    let [count, sum, longest] = &CALL_TIMES[kind];
    format!(
        "{}/{:.0}/{:.0}",
        count.load(Ordering::Relaxed),
        sum.load(Ordering::Relaxed) as f64 / 1e3,
        longest.load(Ordering::Relaxed) as f64 / 1e3
    )
}
pub(crate) static EARLY: AtomicU64 = AtomicU64::new(0);
/// For the memory lines: the bytes of the library's file, kept in memory
/// while the library lives, and the bytes the last save wrote (a buffer of
/// that size is made, filled and written every time pipelines were added,
/// at most every 20 s).
pub(crate) static BLOB: AtomicU64 = AtomicU64::new(0);
pub(crate) static SAVED: AtomicU64 = AtomicU64::new(0);

/// Whether the library's file is mapped ([`Blob`]) and saved through a
/// mapping. On by default; `VICTORY_LIBRARY_MAP=0` uses buffers, as before.
fn mapped() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_MAP").is_none_or(|v| v != "0"))
}

/// Whether the mapped library file's handle is kept open while it is
/// mapped (see the module's notes: without it a save in the same run turns
/// the mapping's pages into zeros as they leave memory). On by default;
/// `VICTORY_LIBRARY_HANDLE=0` closes it after mapping, as before.
fn holds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_HANDLE").is_none_or(|v| v != "0"))
}

/// Whether the mapped library's file is read into memory at once when the
/// library opens (on; `VICTORY_LIBRARY_PREFETCH=0`: not). A warm run
/// loads ~4,500 pipelines from it at boot, each a page fault or more into a
/// 690 MB file, while the title streams its own data from disk; in the runs
/// whose boot queue drained slowly (2,300 of 4,500 loaded in 20 s, the rest
/// still queued when the world began) the file was likely not in Windows'
/// cache. One large request instead of scattered 4 KB reads, at t≈1 s.
fn prefetch() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_PREFETCH").is_none_or(|v| v != "0"))
}

/// A whole file mapped into memory: read-only (the library's file) or
/// writable (the file a save fills). Unmapped when dropped.
struct Mapped {
    at: windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
    /// The file, for a mapping made by [`Mapped::open`] ([`holds`]): open
    /// until after the view is unmapped, so that the file a rename took
    /// the name from keeps its contents for the view.
    _file: Option<std::fs::File>,
}

impl Mapped {
    /// Maps `file` (`len` bytes, not zero) for reading, or for reading and
    /// writing.
    fn map(file: &std::fs::File, len: usize, write: bool) -> Option<Mapped> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, PAGE_READONLY, PAGE_READWRITE,
        };
        if len == 0 {
            return None;
        }
        // SAFETY: a file we hold open; the view keeps the file's pages
        // after the mapping object and the file are closed.
        let at = unsafe {
            let mapping = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                if write { PAGE_READWRITE } else { PAGE_READONLY },
                0,
                0,
                std::ptr::null(),
            );
            if mapping.is_null() {
                return None;
            }
            let at = MapViewOfFile(mapping, if write { FILE_MAP_WRITE } else { FILE_MAP_READ }, 0, 0, 0);
            CloseHandle(mapping);
            at
        };
        (!at.Value.is_null()).then_some(Mapped { at, len, _file: None })
    }

    /// The file at `path`, mapped for reading; `None` if it is not there,
    /// is empty or cannot be mapped.
    fn open(path: &std::path::Path) -> Option<Mapped> {
        Mapped::open_holding(path, holds())
    }

    /// As [`Mapped::open`]; `hold` says whether the file stays open with
    /// the mapping.
    fn open_holding(path: &std::path::Path, hold: bool) -> Option<Mapped> {
        // Opened as the standard library opens a file to read: others may
        // read, write, rename and delete it meanwhile, so a save still
        // renames the new library over this one.
        let file = std::fs::File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let mut mapped = Mapped::map(&file, len, false)?;
        if hold {
            mapped._file = Some(file);
        }
        Some(mapped)
    }

    /// A new file of `len` bytes at `path` (replacing what is there),
    /// mapped for writing.
    fn create(path: &std::path::Path, len: usize) -> Option<Mapped> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .ok()?;
        file.set_len(len as u64).ok()?;
        Mapped::map(&file, len, true)
    }

    /// Asks Windows to read the whole view into memory in large reads
    /// ([`prefetch`]); whether it took the request.
    fn prefetch(&self) -> bool {
        use windows_sys::Win32::System::Memory::{PrefetchVirtualMemory, WIN32_MEMORY_RANGE_ENTRY};
        let range = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: self.at.Value, NumberOfBytes: self.len };
        // SAFETY: our own live view of `len` bytes; only a hint to the system.
        unsafe {
            PrefetchVirtualMemory(windows_sys::Win32::System::Threading::GetCurrentProcess(), 1, &range, 0) != 0
        }
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the view holds `len` readable bytes until dropped.
        unsafe { std::slice::from_raw_parts(self.at.Value.cast(), self.len) }
    }

    /// Only for a view made by [`Mapped::create`].
    fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: a writable view of `len` bytes, ours alone.
        unsafe { std::slice::from_raw_parts_mut(self.at.Value.cast(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: our view.
        unsafe { windows_sys::Win32::System::Memory::UnmapViewOfFile(self.at) };
    }
}

/// The bytes a library is made from: the host reads them for as long as
/// the library lives, so they are kept beside it.
enum Blob {
    /// No file (an empty library).
    None,
    /// The file read into memory (`VICTORY_LIBRARY_MAP=0`, tests, or a file
    /// that could not be mapped).
    Held(Vec<u8>),
    /// The file itself, mapped.
    Mapped(Mapped),
}

impl Blob {
    /// The library file in `dir`: a library a save left beside it
    /// ([`NEXT_FILE`]) takes its place first.
    fn of(dir: &std::path::Path) -> Blob {
        let path = dir.join(LIBRARY_FILE);
        let next = dir.join(NEXT_FILE);
        if next.exists() && std::fs::rename(&next, &path).is_err() {
            tracing::warn!("the host pipeline library saved last could not take the old one's place");
        }
        if mapped()
            && let Some(file) = Mapped::open(&path)
        {
            return Blob::Mapped(file);
        }
        match std::fs::read(&path) {
            Ok(bytes) if !bytes.is_empty() => Blob::Held(bytes),
            _ => Blob::None,
        }
    }

    fn bytes(&self) -> &[u8] {
        match self {
            Blob::None => &[],
            Blob::Held(bytes) => bytes,
            Blob::Mapped(file) => file.bytes(),
        }
    }
}

/// The mapped library file's view (address, bytes; 0: not mapped), when a
/// pipeline was last loaded from the library (`crate::host::now_ms`), and
/// whether the view's pages were let go since ([`trim`]).
static VIEW: [std::sync::atomic::AtomicUsize; 2] = [const { std::sync::atomic::AtomicUsize::new(0) }; 2];
static LOADED_AT: AtomicU64 = AtomicU64::new(0);
static TRIMMED: AtomicBool = AtomicBool::new(false);
/// The bytes of the view let go so far, for the memory line.
pub(crate) static TRIMMED_BYTES: AtomicU64 = AtomicU64::new(0);
/// When the view's pages were last let go (`crate::host::now_ms`), and how
/// often and when a save of this run last renamed a new library over the
/// mapped file: for [`removal_note`].
static TRIMMED_AT: AtomicU64 = AtomicU64::new(0);
static REPLACED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The library calls running now: thread, what (load, make, store,
/// serialise), the pipeline, and since when (`crate::host::now_us`).
static CALLS: Mutex<Vec<(u32, &'static str, String, u64)>> = Mutex::new(Vec::new());

thread_local! {
    /// The pipeline this thread is making (its shaders), for [`CALLS`].
    static LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// Whether the pipeline this thread makes has static samplers
    /// ([`with_static_samplers`]).
    static STATIC_SAMPLERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The pipelines this thread makes while the guard lives have static
/// samplers (`samplers`): they are made, never loaded from or stored in the
/// library, unless `VICTORY_LIBRARY_STATIC_SAMPLERS=1`. With
/// `VICTORY_PIPELINE_SAMPLER_TABLE=1` (`host::sampler_table`) a stage's
/// samplers are a table in the sampler heap and only the stages that cannot
/// have one (no room, an integer border colour) come here.
///
/// Why: the card's driver (NVIDIA, 4070 SUPER) keeps static samplers in a
/// table of its own and puts their places in that table into the compiled
/// pipeline. A pipeline loaded from the library in another process keeps the
/// places of the process that stored it; where that process made other
/// static samplers first, they are other samplers. Measured
/// (`examples/lut3d_probe.rs`): a pipeline whose root signature has a point,
/// a linear and a trilinear sampler, stored, then loaded in a process that
/// made ten other static samplers before its own, sampled a 3D table
/// through the linear one unfiltered (every result a table entry); made in
/// that process instead, filtered. In the title, PS_CompositeNMB loaded so
/// read its colour-grading tables unfiltered: posterized light in steps of
/// 0.44 stops with green and magenta fringes (2026-11-26 runs; made in the
/// run, the image was smooth). Every loaded pipeline with static samplers
/// may read through another one's: other filters, address modes, levels
/// and comparisons.
/// shortcut: they are compiled every run (the driver's own cache on disk
/// makes that quick); a fixed order of static samplers made before any
/// pipeline would let the library keep them again.
pub(crate) fn with_static_samplers(samplers: bool) -> StaticSamplers {
    StaticSamplers(STATIC_SAMPLERS.replace(samplers && !static_samplers_kept()))
}

/// While it lives, the pipelines this thread makes skip the library if they
/// have static samplers ([`with_static_samplers`]); the setting before it
/// comes back when it is dropped.
pub(crate) struct StaticSamplers(bool);

impl Drop for StaticSamplers {
    fn drop(&mut self) {
        STATIC_SAMPLERS.set(self.0);
    }
}

/// `VICTORY_LIBRARY_STATIC_SAMPLERS=1`: pipelines with static samplers are
/// loaded from and stored in the library too, as before.
fn static_samplers_kept() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("VICTORY_LIBRARY_STATIC_SAMPLERS").is_some_and(|v| v == "1")
    })
}

/// Names the pipeline this thread makes next.
pub(crate) fn label(text: String) {
    LABEL.with(|l| *l.borrow_mut() = text);
}

/// A library call of this thread, listed in [`CALLS`] until dropped.
struct Call(u32, u64);

fn call(what: &'static str, name: &str) -> Call {
    let (thread, since) = (crate::host::thread_id(), crate::host::now_us());
    let label = LABEL.with(|l| l.borrow().clone());
    CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((thread, what, format!("{name} {label}"), since));
    Call(thread, since)
}

impl Drop for Call {
    fn drop(&mut self) {
        CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|c| (c.0, c.3) != (self.0, self.1));
    }
}

/// For the report when the host device is removed: the library calls
/// running at that moment, whether this run replaced the mapped file and
/// let its pages go, and how many pages of the mapping read as zeros now.
/// A library holds no page of zeros (the 259 MB one of run 83 has no run of
/// 2,048 zero bytes): each such page is one whose contents were lost (see
/// the module's notes), and a pipeline stored there is what the driver was
/// handed.
pub(crate) fn removal_note() -> String {
    use std::fmt::Write;
    let now = crate::host::now_us();
    let mut text = String::from("pipeline library: ");
    {
        let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
        if calls.is_empty() {
            text.push_str("no call running");
        }
        for (i, (thread, what, name, since)) in calls.iter().enumerate() {
            let _ = write!(
                text,
                "{}{what} of {name} running for {:.1} ms on thread {thread}",
                if i == 0 { "" } else { ", " },
                now.saturating_sub(*since) as f64 / 1000.0
            );
        }
    }
    let (at, len) = (VIEW[0].load(Ordering::Relaxed), VIEW[1].load(Ordering::Relaxed));
    if at == 0 {
        text.push_str("; its file is not mapped");
        return text;
    }
    let ago = |ms: u64| crate::host::now_ms().saturating_sub(ms) as f64 / 1000.0;
    let _ = write!(
        text,
        "; its file is mapped ({len} bytes), the handle {}",
        if holds() { "kept open" } else { "closed (VICTORY_LIBRARY_HANDLE=0)" }
    );
    match REPLACED[0].load(Ordering::Relaxed) {
        0 => text.push_str("; this run has not replaced the file"),
        n => {
            let _ = write!(
                text,
                "; this run replaced the file under the mapping {n} times, last {:.1} s ago",
                ago(REPLACED[1].load(Ordering::Relaxed))
            );
        }
    }
    if TRIMMED_BYTES.load(Ordering::Relaxed) > 0 {
        let _ = write!(text, "; its pages were last let go {:.1} s ago", ago(TRIMMED_AT.load(Ordering::Relaxed)));
    }
    // Within two seconds: pages not in memory come from the disk.
    let started = std::time::Instant::now();
    // SAFETY: the view lives as long as the library, which is never dropped.
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, len) };
    let (mut zero, mut looked, mut first) = (0u64, 0u64, None);
    for (n, page) in bytes.chunks(4096).enumerate() {
        if n % 4096 == 0 && started.elapsed() > std::time::Duration::from_secs(2) {
            break;
        }
        looked += 1;
        if page.iter().all(|&b| b == 0) {
            zero += 1;
            if first.is_none() {
                first = Some(n);
            }
        }
    }
    let _ = write!(text, "; {zero} of the {looked} pages looked at read as zeros now");
    if let Some(first) = first {
        let _ = write!(text, " (the first is page {first}): the library's contents were lost there");
    }
    text
}

/// Lets the mapped library file's pages go from the process's memory once
/// no pipeline has been loaded for ten seconds. The host reads nearly the
/// whole file while the early pipelines load (run 65: all 1,490 MB of it
/// were in the process's memory a minute in, and 1,300 MB still at the
/// end, on a PC with 2 GB free); after that it reads the file again only
/// when a new pipeline loads. Pages let go stay in Windows' file cache
/// while nothing else wants the memory, and come back on the next read.
/// Called once a second by the sweep; does its work on a thread of its own
/// (hundreds of thousands of pages), once after each burst of loads.
/// `VICTORY_LIBRARY_TRIM=0`: the pages stay until Windows takes them.
pub(crate) fn trim() {
    report_warmup();
    static ON: OnceLock<bool> = OnceLock::new();
    let (at, len) = (VIEW[0].load(Ordering::Relaxed), VIEW[1].load(Ordering::Relaxed));
    if at == 0
        || TRIMMED.load(Ordering::Relaxed)
        || !*ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_TRIM").is_none_or(|v| v != "0"))
    {
        return;
    }
    let quiet_ms = crate::host::ram_idle_ms(crate::host::available_physical_ram());
    if crate::host::now_ms() < LOADED_AT.load(Ordering::Relaxed) + quiet_ms
        || TRIMMED.swap(true, Ordering::Relaxed)
    {
        return;
    }
    let work = move || {
        // SAFETY: the view lives as long as the library, which is never
        // dropped. Unlocking pages that are not locked fails, as expected,
        // and takes them out of the working set: the documented way to let
        // pages of a mapped file go.
        unsafe { windows_sys::Win32::System::Memory::VirtualUnlock(at as *const _, len) };
        TRIMMED_BYTES.fetch_add(len as u64, Ordering::Relaxed);
        TRIMMED_AT.store(crate::host::now_ms(), Ordering::Relaxed);
        crate::host::trail(|| format!("pipeline library: the mapped file's pages let go from memory ({len} bytes)"));
    };
    if std::thread::Builder::new().name("victory-library-trim".into()).spawn(work).is_err() {
        TRIMMED.store(false, Ordering::Relaxed);
    }
}

struct Library {
    library: ID3D12PipelineLibrary1,
    /// The blob the library was made from: it must outlive the library.
    _blob: Blob,
    /// Pipelines stored since the last save.
    added: AtomicU64,
    /// Stores share it and a save takes it alone: the size the library
    /// asks for must still be its size when it is written out.
    saving: RwLock<()>,
}

// SAFETY: D3D12 objects are free-threaded, and the library synchronises
// its own calls (see the module's notes); what it does not, two loads of
// one name, is serialised by `same_name`.
unsafe impl Send for Library {}
// SAFETY: as above; the other fields are an atomic and a lock.
unsafe impl Sync for Library {}

/// Held by a load of the pipeline named `name`: loads of the same name
/// wait for each other (the host's one exception to the library's thread
/// safety: such a load may change that pipeline's entry). Names share 64
/// locks, so two different names seldom wait.
fn same_name(name: &str) -> MutexGuard<'static, ()> {
    static LOADING: [Mutex<()>; 64] = [const { Mutex::new(()) }; 64];
    let at = name.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b)));
    LOADING[at % LOADING.len()].lock().unwrap_or_else(|e| e.into_inner())
}

/// With `VICTORY_LIBRARY_LOCK=1`: held by every library call, as before.
fn one_call() -> Option<MutexGuard<'static, ()>> {
    static ON: OnceLock<bool> = OnceLock::new();
    static CALLING: Mutex<()> = Mutex::new(());
    ON.get_or_init(|| std::env::var_os("VICTORY_LIBRARY_LOCK").is_some_and(|v| v == "1"))
        .then(|| CALLING.lock().unwrap_or_else(|e| e.into_inner()))
}

const LIBRARY_FILE: &str = "host-pipelines.bin";
/// A saved library that could not replace [`LIBRARY_FILE`] while this run
/// had it mapped (a system that refuses to replace a mapped file): the next
/// start renames it over the library first ([`Blob::of`]).
const NEXT_FILE: &str = "host-pipelines.next";
const EARLY_FILE: &str = "early-pipelines.txt";
/// Title pipelines listed for an early start, at most.
const EARLY_MAX: usize = 100_000;

fn library() -> Option<&'static Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(|| {
            let _opening = crate::timeline::span("pipeline: open the host pipeline library");
            let device = crate::host::host()?.device.cast::<ID3D12Device1>().ok()?;
            let blob = DIR.get().map_or(Blob::None, |d| Blob::of(d));
            let library = open(&device, blob);
            if library.is_none() {
                tracing::warn!("no host pipeline library: pipelines are not kept");
            }
            library
        })
        .as_ref()
}

/// The library in `blob`, or an empty one if the host rejects the blob (an
/// adapter or driver change, damage).
fn open(device: &ID3D12Device1, blob: Blob) -> Option<Library> {
    let make = |bytes: &[u8]| -> windows::core::Result<ID3D12PipelineLibrary1> {
        // An empty library is asked for with a null blob: the binding hands
        // over `[].as_ptr()`, a dangling non-null pointer, and vkd3d-proton
        // refuses a non-null blob of length 0 with E_INVALIDARG
        // (`d3d12_pipeline_library_init`), so under Proton no library was
        // ever made and every run made every host pipeline again.
        if bytes.is_empty() {
            let mut out = std::ptr::null_mut();
            // SAFETY: the device's own method, a null blob of length 0.
            return unsafe {
                (Interface::vtable(device).CreatePipelineLibrary)(
                    Interface::as_raw(device),
                    std::ptr::null(),
                    0,
                    &ID3D12PipelineLibrary1::IID,
                    &mut out,
                )
                .and_then(|| windows::core::Type::from_abi(out))
            };
        }
        // SAFETY: the bytes outlive the library (kept beside it).
        unsafe {
            device.CreatePipelineLibrary::<ID3D12PipelineLibrary>(bytes)?.cast()
        }
    };
    if !blob.bytes().is_empty() {
        match make(blob.bytes()) {
            Ok(library) => {
                let bytes = blob.bytes().len();
                BLOB.store(bytes as u64, Ordering::Relaxed);
                tracing::info!(bytes, mapped = matches!(blob, Blob::Mapped(_)), "host pipeline library loaded");
                if let Blob::Mapped(file) = &blob {
                    VIEW[1].store(file.len, Ordering::Relaxed);
                    VIEW[0].store(file.at.Value as usize, Ordering::Relaxed);
                    LOADED_AT.store(crate::host::now_ms(), Ordering::Relaxed);
                    if prefetch() {
                        let began = std::time::Instant::now();
                        let asked = file.prefetch();
                        tracing::info!(asked, bytes, ms = began.elapsed().as_millis() as u64, "pipeline library: whole file asked for at once (VICTORY_LIBRARY_PREFETCH=0 turns it off)");
                    }
                }
                super::warm_serving::opened(true);
                return Some(Library {
                    library,
                    _blob: blob,
                    added: AtomicU64::new(0),
                    saving: RwLock::new(()),
                });
            }
            Err(e) => tracing::info!(error = %e, "host pipeline library rejected; starting an empty one"),
        }
    } else {
        tracing::info!("no host pipeline library yet; starting an empty one");
    }
    // The rejected bytes are let go (a mapped file is unmapped) before the
    // empty library is made: nothing reads them any more.
    drop(blob);
    let library = make(&[]).ok()?;
    super::warm_serving::opened(false);
    Some(Library {
        library,
        _blob: Blob::None,
        added: AtomicU64::new(0),
        saving: RwLock::new(()),
    })
}

/// A pipeline's name in the library: the hash of what its host
/// description holds.
pub(crate) fn name(kind: &str, root: &[u8], code: &[&[u8]], state: &str) -> String {
    let parts = [kind.as_bytes(), root].into_iter().chain(code.iter().copied()).chain([state.as_bytes()]);
    // One contiguous input lets BLAKE3 hash several short shader chunks in
    // parallel; the bytes hashed are the same as streamed, so the names are
    // too. Large pipeline descriptions keep the streaming path.
    let size = parts.clone().try_fold(0usize, |n, p| n.checked_add(8)?.checked_add(p.len()));
    let mut h = blake3::Hasher::new();
    if let Some(size) = size.filter(|&n| n <= 8 * blake3::CHUNK_LEN) {
        let mut frame = Vec::with_capacity(size);
        for part in parts {
            frame.extend_from_slice(&(part.len() as u64).to_le_bytes());
            frame.extend_from_slice(part);
        }
        h.update(&frame);
    } else {
        for part in parts {
            h.update(&(part.len() as u64).to_le_bytes());
            h.update(part);
        }
    }
    h.finalize().to_hex()[..32].to_owned()
}

/// The pipeline named `name`: loaded from the library by `load` if it is
/// there with the same description, else made by `create` and stored.
pub(crate) fn pipeline(
    name: &str,
    load: impl FnOnce(&ID3D12PipelineLibrary1, PCWSTR) -> windows::core::Result<ID3D12PipelineState>,
    create: impl FnOnce() -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    let create = || {
        let _creating = crate::timeline::span("pipeline: create a PSO in the driver");
        create()
    };
    let wide = HSTRING::from(name);
    let Some(library) = library().filter(|_| !STATIC_SAMPLERS.get()) else {
        // The driver's compiler takes gigabytes for a big program and ends the
        // process where it finds no memory: not started while the PC is short
        // (`crate::compilemem`); the maker makes the pipeline again later.
        let Some(_permit) = crate::compilemem::begin(name) else {
            return Err(crate::memguard::refusal());
        };
        MADE.fetch_add(1, Ordering::Relaxed);
        let began = std::time::Instant::now();
        let made = create();
        timed(BYPASS_CALL, began);
        return made;
    };
    let began = std::time::Instant::now();
    let loaded = {
        let mut loading = crate::timeline::span("pipeline: acquire library load guards");
        let _all = one_call();
        let _one = same_name(name);
        let _call = call("load", name);
        loading.next("pipeline: load a PSO from the driver library");
        load(&library.library, PCWSTR(wide.as_ptr()))
    };
    // The load read the library's file (see `trim`).
    LOADED_AT.store(crate::host::now_ms(), Ordering::Relaxed);
    TRIMMED.store(false, Ordering::Relaxed);
    let refused = match loaded {
        Ok(pso) => {
            LOADED.fetch_add(1, Ordering::Relaxed);
            timed(LOAD_CALL, began);
            crate::host::trail(|| {
                let label = LABEL.with(|l| l.borrow().clone());
                format!("pipeline library: loaded {label} in {:.1} ms", began.elapsed().as_secs_f64() * 1e3)
            });
            return Ok(pso);
        }
        Err(e) => e,
    };
    // Compiled outside any lock: compiles take up to seconds.
    let pso = {
        let Some(_permit) = crate::compilemem::begin(name) else {
            return Err(crate::memguard::refusal());
        };
        let _call = call("make", name);
        let made_at = std::time::Instant::now();
        let pso = create()?;
        timed(MISS_CALL, made_at);
        pso
    };
    MADE.fetch_add(1, Ordering::Relaxed);
    crate::host::trail(|| {
        let label = LABEL.with(|l| l.borrow().clone());
        format!(
            "pipeline library: made {label} in {:.1} ms (the library did not load it: {refused})",
            began.elapsed().as_secs_f64() * 1e3
        )
    });
    let mut storing = crate::timeline::span("pipeline: acquire library store guards");
    let _all = one_call();
    let _stores = library.saving.read().unwrap_or_else(|e| e.into_inner());
    let _call = call("store", name);
    storing.next("pipeline: store a PSO in the driver library");
    // SAFETY: a live pipeline; a name already stored (a description that
    // differs) is refused, which leaves the library as it was.
    if unsafe { library.library.StorePipeline(PCWSTR(wide.as_ptr()), &pso) }.is_ok() {
        library.added.fetch_add(1, Ordering::Relaxed);
    }
    Ok(pso)
}

/// Writes the library and the early list if pipelines were added since the
/// last save and `SAVE_EVERY` has passed (or `now`).
pub(crate) fn save(now: bool) {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    const SAVE_EVERY: std::time::Duration = std::time::Duration::from_secs(20);
    let (Some(dir), Some(library)) = (DIR.get(), library()) else { return };
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if !now && last.is_some_and(|t| t.elapsed() < SAVE_EVERY) {
            return;
        }
        *last = Some(std::time::Instant::now());
        if warm_enabled()
            && let Err(error) = save_warm(dir)
        {
            tracing::warn!(%error, "pipeline warm-up recipes could not be saved");
        }
    }
    let _saving = crate::timeline::span("pipeline: save the library and early list");
    if let Err(e) = std::fs::create_dir_all(dir) {
        tracing::warn!(error = %e, "host pipeline library not saved");
        return;
    }
    let tmp = dir.join(LIBRARY_FILE).with_extension("tmp");
    // The bytes of the library written to `tmp`; 0 when no pipeline was
    // added: the library on disk is then what it was, and only the early
    // list is written (a title pipeline first drawn with wrote all 1,352 MB
    // of the library again: run 60's second save).
    let bytes = {
        let _all = one_call();
        // No store between asking the size and writing; loads go on.
        let _alone = library.saving.write().unwrap_or_else(|e| e.into_inner());
        let added = library.added.load(Ordering::Relaxed);
        if !USED_CHANGED.swap(false, Ordering::Relaxed) && added == 0 {
            return;
        }
        // SAFETY: a plain query.
        let size = if added == 0 { 0 } else { unsafe { library.library.GetSerializedSize() } };
        if added == 0 || super::play_save::held_back(now, size) {
            // (Held back while playing: what was made stays counted, the end of the run writes it.)
            0
        } else {
            let _call = call("serialise", "the whole library");
            let _writing = crate::timeline::span("pipeline: serialize the library to disk");
            if let Err(e) = serialise(&library.library, &tmp, size) {
                tracing::warn!(error = %e, "host pipeline library not serialised");
                let _ = std::fs::remove_file(&tmp);
                return;
            }
            library.added.store(0, Ordering::Relaxed);
            SAVED.store(size as u64, Ordering::Relaxed);
            size
        }
    };
    // Through `used`: a process that asked for none yet (`victory shaders`)
    // must not write the earlier runs' list over with nothing.
    let used: Vec<String> = used().iter().flatten().cloned().collect();
    let library_written = if bytes > 0 { replace_library(dir, &tmp) } else { Ok(()) };
    if bytes > 0 && library_written.is_ok() {
        // In place unless the system refused and the new one waits beside it.
        let in_place = !dir.join(NEXT_FILE).exists();
        if in_place && VIEW[0].load(Ordering::Relaxed) != 0 {
            REPLACED[1].store(crate::host::now_ms(), Ordering::Relaxed);
            REPLACED[0].fetch_add(1, Ordering::Relaxed);
        }
        crate::host::trail(|| {
            format!(
                "pipeline library: saved {bytes} bytes, {}",
                if in_place { "renamed over the library's file" } else { "left beside the library's file for the next start" }
            )
        });
    }
    let slow: Vec<String> = slow_ones().iter().flatten().map(|(key, ms)| format!("{key} {ms}")).collect();
    let written = library_written
        .and_then(|()| write_atomically(&dir.join(SLOW_FILE), slow.join("\n").as_bytes()))
        .and_then(|()| write_atomically(&dir.join(EARLY_FILE), used.join("\n").as_bytes()));
    match written {
        Ok(()) => tracing::info!(
            bytes,
            early = used.len(),
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            started_early = EARLY.load(Ordering::Relaxed),
            // count/sum ms/longest ms of the calls that load from the
            // library, make after a miss, and make without the library
            // (static samplers); with `VICTORY_PIPELINE_SAMPLER_TABLE=1`
            // the last should be nearly empty and the first grow by them.
            loads = %call_times(LOAD_CALL),
            misses = %call_times(MISS_CALL),
            bypass = %call_times(BYPASS_CALL),
            // the sampler tables: blocks, slots, stages with a table, stages
            // left static, draws dropped for want of room in the heap.
            sampler_tables = ?crate::pipeline::host::sampler_stats(),
            "host pipeline library saved"
        ),
        Err(e) => tracing::warn!(error = %e, "host pipeline library not saved"),
    }
}

/// Writes the library's `size` serialised bytes to the file `tmp`: through
/// a mapping of that file, so that the bytes are the file's pages and not
/// 1.3 GB more of the process's own memory for the seconds a save takes;
/// through a buffer where the file cannot be mapped (and with
/// `VICTORY_LIBRARY_MAP=0`).
fn serialise(library: &ID3D12PipelineLibrary1, tmp: &std::path::Path, size: usize) -> std::io::Result<()> {
    let failed = |e: windows::core::Error| std::io::Error::other(e.to_string());
    if mapped()
        && let Some(mut file) = Mapped::create(tmp, size)
    {
        // SAFETY: a buffer of the size the library asks for.
        return unsafe { library.Serialize(file.bytes_mut()) }.map_err(failed);
    }
    // Reserved fallibly: the library is about 1.7 GB on NVIDIA, and an
    // infallible allocation of that size aborted the process upstream.
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(size).is_err() {
        return Err(std::io::Error::new(std::io::ErrorKind::OutOfMemory, format!("no memory for {size} bytes")));
    }
    bytes.resize(size, 0);
    // SAFETY: a buffer of the size the library asks for.
    unsafe { library.Serialize(&mut bytes) }.map_err(failed)?;
    std::fs::write(tmp, &bytes)
}

/// Renames the written library `tmp` over the library's file in `dir`. This
/// run may have that file mapped: Windows 11 replaces a mapped file, and
/// the mapping goes on reading the old one for as long as a handle on it
/// is open ([`holds`]; with none, only the pages in memory at that moment
/// stay: the rest read as zeros). Where a system refuses, the new library
/// is left beside it as [`NEXT_FILE`] for the next start.
fn replace_library(dir: &std::path::Path, tmp: &std::path::Path) -> std::io::Result<()> {
    std::fs::rename(tmp, dir.join(LIBRARY_FILE)).or_else(|_| std::fs::rename(tmp, dir.join(NEXT_FILE)))
}

/// Writes `bytes` to a temporary file beside `path`, then renames it over
/// `path`: a reader never sees a part. Serialised so concurrent worker and
/// shutdown saves do not race on the same staging file or target rename.
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::AtomicU64;
    static WRITING: Mutex<()> = Mutex::new(());
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".tmp-{}-{n}", std::process::id()));
    let tmp = path.with_file_name(name);
    let res = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// How long each title pipeline that took long to make took, in ms (beside
/// the early list; a key may be there more than once).
const SLOW_FILE: &str = "slow-pipelines.txt";
/// A pipeline that takes this long is one ([`slow`]).
pub(crate) const SLOW_MS: u64 = 1000;
static SLOW: Mutex<Option<std::collections::HashMap<String, u64>>> = Mutex::new(None);

fn slow_ones() -> std::sync::MutexGuard<'static, Option<std::collections::HashMap<String, u64>>> {
    let mut slow = SLOW.lock().unwrap_or_else(|e| e.into_inner());
    if slow.is_none() {
        let listed = DIR.get().and_then(|d| std::fs::read_to_string(d.join(SLOW_FILE)).ok()).unwrap_or_default();
        *slow = Some(
            listed
                .lines()
                .filter_map(|l| l.split_once(' '))
                .filter_map(|(key, ms)| Some((key.to_owned(), ms.parse().ok()?)))
                .collect(),
        );
    }
    slow
}

/// Whether making the title pipeline with `key` took [`SLOW_MS`] in this or
/// an earlier run.
pub(crate) fn slow(key: &str) -> bool {
    slow_ones().as_ref().is_some_and(|s| s.contains_key(key))
}

/// The title pipeline with `key` took `ms` to make.
pub(crate) fn note_time(key: &str, ms: u64) {
    if ms < SLOW_MS {
        return;
    }
    let mut slow = slow_ones();
    let known = slow.get_or_insert_default().entry(key.to_owned()).or_insert(0);
    if ms > *known {
        *known = ms;
        // With the next save of the early list.
        USED_CHANGED.store(true, Ordering::Relaxed);
    }
}

/// Title pipeline keys requested by draws or dispatches (this run and the last).
static USED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static USED_CHANGED: AtomicBool = AtomicBool::new(false);

fn used() -> std::sync::MutexGuard<'static, Option<HashSet<String>>> {
    let mut used = USED.lock().unwrap_or_else(|e| e.into_inner());
    if used.is_none() {
        let listed = DIR
            .get()
            .and_then(|d| std::fs::read_to_string(d.join(EARLY_FILE)).ok())
            .unwrap_or_default();
        let set: HashSet<String> = listed.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect();
        tracing::info!(pipelines = set.len(), "title pipelines to start early");
        *used = Some(set);
    }
    used
}

/// Whether the title pipeline with `key` was requested in this or an earlier run.
///
/// `VICTORY_EARLY_ALL=1`: every title pipeline is started at creation,
/// requested before or not, so that the driver's own cache holds it for
/// later runs.
pub(crate) fn wanted_early(key: &str) -> bool {
    static ALL: OnceLock<bool> = OnceLock::new();
    if *ALL.get_or_init(|| std::env::var_os("VICTORY_EARLY_ALL").is_some_and(|v| v == "1")) {
        return true;
    }
    used().as_ref().is_some_and(|s| s.contains(key))
}

/// A draw or dispatch requested the title pipeline with `key`.
pub(crate) fn note_used(key: &str) {
    let mut used = used();
    let set = used.get_or_insert_with(HashSet::new);
    if set.len() < EARLY_MAX && set.insert(key.to_owned()) {
        USED_CHANGED.store(true, Ordering::Relaxed);
    }
}

pub(super) fn warm_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    DIR.get().is_some()
        && *ON.get_or_init(|| std::env::var_os("VICTORY_PIPELINE_WARMUP").is_some_and(|v| v == "1"))
}

/// A pipeline whose construction inputs are kept between launches. The old
/// early list held short keys only, which cannot start a build before the
/// title creates its object. The number of host lookups decides the order in
/// which saved inputs are replayed at the next start.
struct Saved {
    pipeline: Arc<Pending>,
    uses: Arc<AtomicU64>,
    saved: AtomicBool,
}

fn shelf() -> &'static Mutex<HashMap<String, Arc<Saved>>> {
    static TABLE: OnceLock<Mutex<HashMap<String, Arc<Saved>>>> = OnceLock::new();
    TABLE.get_or_init(Mutex::default)
}

/// Put `p` on the shelf, or return the object already filed under its key.
fn remember(p: Arc<Pending>) -> Arc<Saved> {
    let mut table = shelf().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = table.get(&p.key) {
        return old.clone();
    }
    let entry = Arc::new(Saved {
        pipeline: p,
        uses: Arc::new(AtomicU64::new(0)),
        saved: AtomicBool::new(false),
    });
    if table.len() < EARLY_MAX {
        table.insert(entry.pipeline.key.clone(), entry.clone());
    }
    entry
}

/// Use the already-known object when its whole input set matches.
pub(super) fn canonical(p: Arc<Pending>) -> Arc<Pending> {
    let entry = remember(p.clone());
    if Arc::ptr_eq(&p, &entry.pipeline) || !p.equal_inputs(&entry.pipeline) {
        p
    } else {
        entry.pipeline.clone()
    }
}

/// A pipeline restored from the saved recipes that matches `p`.
pub(super) fn from_recipe(p: &Pending) -> Option<Arc<Pending>> {
    let table = shelf().lock().unwrap_or_else(|e| e.into_inner());
    let prior = table.get(&p.key)?.pipeline.clone();
    drop(table);
    p.equal_inputs(&prior).then_some(prior)
}

pub(super) struct Usage {
    pub(super) uses: Arc<AtomicU64>,
    pub(super) shared: Option<Arc<Pending>>,
}

/// The lookup counter and, when the title creates a second object with the
/// same inputs, the object that owns the build. Only the second object keeps
/// a reference, so the owner does not hold its own Arc.
pub(super) fn binding(p: &Arc<Pending>) -> Usage {
    let entry = remember(p.clone());
    let shared = (!Arc::ptr_eq(p, &entry.pipeline) && p.equal_inputs(&entry.pipeline))
        .then(|| entry.pipeline.clone());
    Usage {
        uses: entry.uses.clone(),
        shared,
    }
}

const RECIPE_DIR: &str = "warm-v1";
const ORDER_FILE: &str = "order.txt";
const STAGES: [&str; 8] = [
    "vertex",
    "pixel",
    "compute",
    "mesh",
    "amplification",
    "geometry",
    "hull",
    "domain",
];

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid pipeline recipe")
}

/// Read a file whole, refusing one larger than the caller's bound.
fn whole_file(path: &Path, bound: usize) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > bound as u64 {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    let read = file.take(bound as u64 + 1).read_to_end(&mut bytes)?;
    if read > bound {
        return Err(invalid());
    }
    Ok(bytes)
}

fn usable_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The saved order: most looked-up keys first, ties by key.
fn ranking(dir: &Path) -> io::Result<Vec<(String, u64)>> {
    let bytes = match whole_file(&dir.join(ORDER_FILE), 1 << 20) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
    let mut counts = HashMap::new();
    for row in text.lines() {
        let mut parts = row.split(' ');
        let (Some(count), Some(key)) = (parts.next(), parts.next()) else {
            continue;
        };
        if parts.next().is_none() && usable_key(key) && let Ok(n) = count.parse::<u64>() {
            counts.insert(key.to_owned(), n);
        }
    }
    Ok(rank(counts))
}

fn rank(counts: HashMap<String, u64>) -> Vec<(String, u64)> {
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    rows.truncate(EARLY_MAX);
    rows
}

/// Store the shader containers once, then the recipe with a checksum. The
/// key goes in the order file only after the recipe is complete.
fn write_recipe(dir: &Path, p: &Pending, seen: &mut HashSet<blake3::Hash>) -> io::Result<()> {
    let count = p.shaders.len();
    if count == 0 || count > STAGES.len() {
        return Err(invalid());
    }
    let mut bytes = vec![count as u8];
    for shader in &p.shaders {
        let kind = STAGES.iter().position(|&name| name == shader.stage).ok_or_else(invalid)?;
        let digest = blake3::hash(&shader.container);
        if seen.insert(digest) {
            publish(&dir.join(digest.to_hex().as_str()), &shader.container)?;
        }
        bytes.push(kind as u8);
        bytes.extend_from_slice(digest.as_bytes());
    }
    if let Some(state) = &p.graphics {
        bytes.extend(state.cache_bytes(false));
    }
    let checksum = blake3::hash(&bytes);
    bytes.extend(checksum.as_bytes());
    publish(&dir.join(&p.key), &bytes)
}

/// Write to a private name first so a reader never sees a partial file.
fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(temp, path)
}

fn read_recipe(
    dir: &Path,
    key: &str,
    known: &mut HashMap<blake3::Hash, Arc<super::Shader>>,
) -> io::Result<Pending> {
    let file = whole_file(&dir.join(key), 1 << 20)?;
    let split = file.len().checked_sub(32).ok_or_else(invalid)?;
    let (body, tail) = file.split_at(split);
    let checksum: &[u8; 32] = tail.try_into().map_err(|_| invalid())?;
    if blake3::hash(body).as_bytes() != checksum {
        return Err(invalid());
    }
    let (&count, mut rest) = body.split_first().ok_or_else(invalid)?;
    let count = usize::from(count);
    if count == 0 || count > STAGES.len() {
        return Err(invalid());
    }
    let mut shaders = Vec::with_capacity(count);
    for _ in 0..count {
        let (&kind, tail) = rest.split_first().ok_or_else(invalid)?;
        rest = tail;
        let stage = STAGES.get(usize::from(kind)).ok_or_else(invalid)?;
        if rest.len() < 32 {
            return Err(invalid());
        }
        let (digest, tail) = rest.split_at(32);
        rest = tail;
        let digest = blake3::Hash::from_bytes(digest.try_into().map_err(|_| invalid())?);
        let shader = match known.get(&digest) {
            Some(shader) => shader.clone(),
            None => {
                let container = whole_file(&dir.join(digest.to_hex().as_str()), 64 << 20)?;
                if blake3::hash(&container) != digest {
                    return Err(invalid());
                }
                let shader = super::shader(stage, &container);
                known.insert(digest, shader.clone());
                shader
            }
        };
        if shader.stage != *stage {
            return Err(invalid());
        }
        shaders.push(shader);
    }
    let graphics = if rest.is_empty() {
        None
    } else {
        Some(Box::new(super::host::GraphicsState::from_cache(rest).ok_or_else(invalid)?))
    };
    let p = Pending::new(shaders, graphics);
    if p.key != key {
        return Err(invalid());
    }
    Ok(p)
}

static RESTORED: AtomicU64 = AtomicU64::new(0);
static UNREADABLE: AtomicU64 = AtomicU64::new(0);

/// Start at the first title pipeline creation, after the shader cache and
/// device configuration are in place. File reads and compilation run off
/// the recording threads. A live request can promote a replay already queued.
pub(super) fn start_warmup() {
    static START: std::sync::Once = std::sync::Once::new();
    let Some(dir) = DIR.get() else { return };
    START.call_once(|| {
        let folder = dir.join(RECIPE_DIR);
        let worker = std::thread::Builder::new()
            .name("victory-pipeline-warmup".into())
            .spawn(move || {
                let order = match ranking(&folder) {
                    Ok(order) => order,
                    Err(error) => {
                        tracing::warn!(%error, "pipeline warm-up order unreadable");
                        return;
                    }
                };
                let mut known = HashMap::new();
                for (key, uses) in order {
                    if uses == 0 {
                        break;
                    }
                    match read_recipe(&folder, &key, &mut known) {
                        Ok(p) => {
                            let entry = remember(Arc::new(p));
                            entry.saved.store(true, Ordering::Relaxed);
                            super::make::replay(&entry.pipeline);
                            RESTORED.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(_) => {
                            UNREADABLE.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                tracing::info!(
                    restored = RESTORED.load(Ordering::Relaxed),
                    unreadable = UNREADABLE.load(Ordering::Relaxed),
                    "pipeline warm-up recipes queued"
                );
            });
        if let Err(error) = worker {
            tracing::warn!(%error, "pipeline warm-up reader unavailable");
        }
    });
}

fn save_warm(cache: &Path) -> io::Result<()> {
    let entries: Vec<_> = shelf()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .filter(|entry| entry.uses.load(Ordering::Relaxed) != 0)
        .cloned()
        .collect();
    if entries.is_empty() {
        return Ok(());
    }
    save_entries(&cache.join(RECIPE_DIR), entries)
}

fn save_entries(dir: &Path, entries: Vec<Arc<Saved>>) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let previous = match ranking(dir) {
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Vec::new(),
        result => result?,
    };
    // Keys absent this run stay behind the ones we have just observed.
    let mut rows: HashMap<_, _> = previous.into_iter().map(|(key, _)| (key, 0)).collect();
    let mut seen = HashSet::new();
    for entry in entries {
        let p = &entry.pipeline;
        if !entry.saved.load(Ordering::Relaxed) {
            if p.shaders.is_empty() {
                continue;
            }
            match write_recipe(dir, p, &mut seen) {
                Err(e) if e.kind() == io::ErrorKind::InvalidData => continue,
                result => result?,
            }
            entry.saved.store(true, Ordering::Relaxed);
        }
        rows.insert(p.key.clone(), entry.uses.load(Ordering::Relaxed));
    }
    use std::fmt::Write;
    let mut order = String::new();
    for (key, uses) in rank(rows) {
        writeln!(order, "{uses} {key}").unwrap();
    }
    publish(&dir.join(ORDER_FILE), order.as_bytes())
}

fn report_warmup() {
    use super::make::{REPLAY_LATE, REPLAY_READY, STANDIN_HITS, STANDIN_MISSES};
    let now = [
        &RESTORED,
        &UNREADABLE,
        &REPLAY_READY,
        &REPLAY_LATE,
        &STANDIN_HITS,
        &STANDIN_MISSES,
    ]
    .map(|counter| counter.load(Ordering::Relaxed));
    if now == [0; 6] {
        return;
    }
    static PREVIOUS: Mutex<[u64; 6]> = Mutex::new([0; 6]);
    let mut previous = PREVIOUS.lock().unwrap_or_else(|e| e.into_inner());
    if *previous == now {
        return;
    }
    *previous = now;
    let [restored, unreadable, ready, late, borrowed, refused] = now;
    tracing::info!(
        restored,
        unreadable,
        ready_at_first_use = ready,
        late_at_first_use = late,
        standin_hits = borrowed,
        standin_misses = refused,
        "pipeline warm-up and stand-in lookups"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_file_sorting_uses_counts_and_rejects_bad_keys() {
        let folder = tempfile::tempdir().unwrap();
        let low = "a".repeat(32);
        let tie = "b".repeat(32);
        let high = "c".repeat(32);
        let rows = format!(
            "2 {tie}\n80 {high}\n2 {low}\n50 ../wrong\n1 {}\nbad {low}\n7 {low} trailing",
            "x".repeat(32)
        );
        std::fs::write(folder.path().join(ORDER_FILE), rows).unwrap();
        assert_eq!(ranking(folder.path()).unwrap(), [(high, 80), (low, 2), (tie, 2)]);
        assert!(ranking(folder.path()).unwrap().iter().all(|(key, _)| usable_key(key)));
    }

    #[test]
    fn either_arrival_order_shares_one_build_and_its_counter() {
        for restored_first in [true, false] {
            let source: &[u8] = if restored_first { b"saved before the title" } else { b"title before the save" };
            let shader = super::super::shader("compute", source);
            let new = || Arc::new(Pending::new(vec![shader.clone()], None));
            let live = new();
            let saved = new();
            let (entry, owner) = if restored_first {
                let owner = canonical(saved.clone());
                let entry = binding(&live);
                assert!(Arc::ptr_eq(entry.shared.as_ref().unwrap(), &saved));
                (entry, owner)
            } else {
                let entry = binding(&live);
                let owner = canonical(saved);
                assert!(entry.shared.is_none());
                assert!(Arc::ptr_eq(&owner, &live));
                (entry, owner)
            };
            entry.uses.fetch_add(2, Ordering::Relaxed);
            assert_eq!(binding(&owner).uses.load(Ordering::Relaxed), 2);
        }
    }

    #[test]
    fn saving_keeps_old_keys_but_ranks_this_runs_lookups_first() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let entry = |source: &[u8], count| {
            let shader = super::super::shader("compute", source);
            Arc::new(Saved {
                pipeline: Arc::new(Pending::new(vec![shader], None)),
                uses: Arc::new(AtomicU64::new(count)),
                saved: AtomicBool::new(false),
            })
        };
        let busy = entry(b"often requested compute", 240);
        let quiet = entry(b"seldom requested compute", 3);
        save_entries(dir, vec![quiet.clone(), busy.clone()]).unwrap();
        let first = ranking(dir).unwrap();
        assert_eq!(first, [(busy.pipeline.key.clone(), 240), (quiet.pipeline.key.clone(), 3)]);
        let mut cache = HashMap::new();
        for (key, _) in &first {
            assert_eq!(read_recipe(dir, key, &mut cache).unwrap().key, *key);
        }
        quiet.uses.store(5, Ordering::Relaxed);
        save_entries(dir, vec![quiet.clone()]).unwrap();
        assert_eq!(ranking(dir).unwrap(), [(quiet.pipeline.key.clone(), 5), (busy.pipeline.key.clone(), 0)]);
    }

    #[test]
    fn a_recipe_needs_its_shader_bytes_and_its_checksum() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        // Build outside the intern table, so the reader must open the saved
        // container as a fresh process would.
        let container: &[u8] = b"synthetic vertex container for a recipe";
        let digest = blake3::hash(container);
        let shader = Arc::new(super::super::Shader {
            stage: "vertex",
            container: container.to_vec(),
            hash: digest.to_hex()[..16].to_owned(),
            ambient: None,
            program: None,
            stock: OnceLock::new(),
            translated: OnceLock::new(),
            mask: None,
            masked_twins: Mutex::new(Vec::new()),
        });
        let p = Pending::new(vec![shader], Some(Box::default()));
        write_recipe(dir, &p, &mut HashSet::new()).unwrap();
        let container_path = dir.join(digest.to_hex().as_str());
        let mut known = HashMap::new();
        std::fs::write(&container_path, b"damaged").unwrap();
        assert!(read_recipe(dir, &p.key, &mut known).is_err());
        std::fs::write(&container_path, container).unwrap();
        let restored = read_recipe(dir, &p.key, &mut known).unwrap();
        assert_eq!(restored.shaders[0].container, container);
        assert_eq!(restored.key, p.key);
        let recipe_path = dir.join(&p.key);
        let bytes = std::fs::read(&recipe_path).unwrap();
        std::fs::write(&recipe_path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(read_recipe(dir, &p.key, &mut known).is_err());
    }

    /// A fresh process has a new driver, worker pool and cache directory.
    /// Its first, unrelated creation must be enough to build the saved object.
    #[test]
    fn a_saved_pipeline_builds_at_start_before_its_title_object_exists() {
        const CHILD_DIR: &str = "VICTORY_TEST_PIPELINE_RESTART_DIR";
        const BYTES: &[u8] = b"synthetic restart compute stage";
        let shader = super::super::shader("compute", BYTES);

        if let Some(folder) = std::env::var_os(CHILD_DIR) {
            use super::super::make;
            use std::time::{Duration, Instant};
            use windows::core::s;

            if crate::host::host().is_some() {
                let dxil = crate::host::compile(
                    "[numthreads(1,1,1)] void main() {}",
                    s!("main"),
                    s!("cs_5_1"),
                )
                .unwrap();
                let host = victory_shader::emit::HostShader {
                    stage: victory_shader::HwStage::Cs,
                    dxil,
                    user_data: vec![],
                    root_cbvs: vec![],
                    root_srvs: vec![],
                    root_uavs: vec![],
                    root_indexed_views: vec![],
                    samplers: vec![],
                    static_samplers: vec![],
                };
                let translated = super::super::Translated {
                    host,
                    threads: None,
                    used: vec![],
                    tables: crate::draw::TablePlan::new(&[], &[]),
                    stores: false,
                    stores_by_address: false,
                    picks: Default::default(),
                };
                assert!(shader.translated.set(Some(translated)).is_ok());
            }
            use_pipeline_cache(folder.into());
            make::early(Arc::new(Pending::new(Vec::new(), None)));
            let fresh = || Arc::new(Pending::new(vec![shader.clone()], None));
            let enabled = std::env::var_os("VICTORY_PIPELINE_WARMUP").is_some_and(|v| v == "1");
            assert_eq!(warm_enabled(), enabled);
            if !enabled {
                assert!(from_recipe(&fresh()).is_none());
                return;
            }
            let until = Instant::now() + Duration::from_secs(20);
            while RESTORED.load(Ordering::Relaxed) == 0 || make::waiting() != 0 {
                assert!(Instant::now() < until, "saved pipeline did not finish during startup");
                std::thread::sleep(Duration::from_millis(5));
            }
            let from_shelf = from_recipe(&fresh()).expect("built before the title asked");
            let live = make::early(fresh());
            assert!(Arc::ptr_eq(&from_shelf, &live));
            if crate::host::host().is_some() {
                assert!(make::ready(&live).is_some());
            }
            return;
        }

        let folder = tempfile::tempdir().unwrap();
        let record = Arc::new(Saved {
            pipeline: Arc::new(Pending::new(vec![shader], None)),
            uses: Arc::new(AtomicU64::new(10)),
            saved: AtomicBool::new(false),
        });
        save_entries(&folder.path().join(RECIPE_DIR), vec![record]).unwrap();
        let case = "pipeline::library::tests::a_saved_pipeline_builds_at_start_before_its_title_object_exists";
        for value in ["0", "1"] {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", case, "--nocapture"])
                .env(CHILD_DIR, folder.path())
                .env("VICTORY_PIPELINE_WARMUP", value)
                .output()
                .unwrap();
            assert!(
                child.status.success(),
                "restart with warm-up {value}: {} {}",
                String::from_utf8_lossy(&child.stdout),
                String::from_utf8_lossy(&child.stderr)
            );
            assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
        }
    }

    #[test]
    fn names_change_with_what_goes_into_the_pipeline() {
        let a = name("graphics", b"root", &[b"vs", b"ps"], "state");
        assert_eq!(a, name("graphics", b"root", &[b"vs", b"ps"], "state"));
        assert_ne!(a, name("graphics", b"root", &[b"vs", b"ps2"], "state"));
        assert_ne!(a, name("graphics", b"root", &[b"vs", b"ps"], "state2"));
        assert_ne!(a, name("graphics", b"root2", &[b"vs", b"ps"], "state"));
        assert_ne!(a, name("mesh", b"root", &[b"vs", b"ps"], "state"));
        // Parts do not run into each other.
        assert_ne!(a, name("graphics", b"root", &[b"vsp", b"s"], "state"));
    }

    /// A timed call adds to its own kind's count, sum and longest only.
    #[test]
    fn call_times_count_sum_and_longest() {
        let before = |k: usize| CALL_TIMES[k].each_ref().map(|a| a.load(Ordering::Relaxed));
        let (a, b) = (before(BYPASS_CALL), before(LOAD_CALL));
        timed(BYPASS_CALL, std::time::Instant::now() - std::time::Duration::from_millis(30));
        let after = before(BYPASS_CALL);
        assert_eq!(after[0], a[0] + 1);
        assert!(after[1] >= a[1] + 30_000);
        assert!(after[2] >= 30_000);
        assert_eq!(before(LOAD_CALL), b);
        let text = call_times(BYPASS_CALL);
        assert_eq!(text.split('/').count(), 3);
    }

    /// A pipeline with static samplers is made, not looked up in the library
    /// (with or without a host); the guard gives the setting back.
    #[test]
    fn pipelines_with_static_samplers_skip_the_library() {
        let looked = std::cell::Cell::new(false);
        {
            let _guard = with_static_samplers(true);
            let made = pipeline(
                "with static samplers",
                |_, _| {
                    looked.set(true);
                    Err(windows::core::Error::empty())
                },
                || Err(windows::core::Error::empty()),
            );
            assert!(made.is_err());
            assert!(!looked.get(), "the library was asked");
            {
                let _inner = with_static_samplers(false);
                assert!(!STATIC_SAMPLERS.get());
            }
            assert!(STATIC_SAMPLERS.get());
        }
        assert!(!STATIC_SAMPLERS.get());
    }

    #[test]
    fn a_rejected_blob_gives_an_empty_library() {
        let Some(device) = crate::host::host().and_then(|h| h.device.cast::<ID3D12Device1>().ok()) else {
            return; // no host GPU here
        };
        let library = open(&device, Blob::Held(b"not a pipeline library".repeat(16))).expect("an empty library");
        // SAFETY: a plain query on a live library.
        assert!(unsafe { library.library.GetSerializedSize() } > 0);
        assert!(matches!(library._blob, Blob::None));
    }

    /// A mapped file reads as the file's bytes, a file written through a
    /// mapping holds what was written, and the library's file can be
    /// replaced while it is mapped (or the new one waits as the next).
    #[test]
    fn the_library_file_is_mapped_and_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LIBRARY_FILE);
        assert!(matches!(Blob::of(dir.path()), Blob::None), "no file yet");
        std::fs::write(&path, b"").unwrap();
        assert!(matches!(Blob::of(dir.path()), Blob::None), "an empty file");
        let old: Vec<u8> = (0..200_000u32).map(|i| i as u8).collect();
        std::fs::write(&path, &old).unwrap();
        let blob = Blob::of(dir.path());
        assert!(matches!(blob, Blob::Mapped(_)) || !mapped());
        assert_eq!(blob.bytes(), &old[..]);
        // A save while the old file is mapped.
        let tmp = path.with_extension("tmp");
        let new: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        {
            let mut file = Mapped::create(&tmp, new.len()).expect("a new file, mapped");
            file.bytes_mut().copy_from_slice(&new);
        }
        assert_eq!(std::fs::read(&tmp).unwrap(), new);
        replace_library(dir.path(), &tmp).unwrap();
        assert!(!tmp.exists());
        // The mapping still reads the old library.
        assert_eq!(blob.bytes(), &old[..]);
        drop(blob);
        // The next start reads the new one, wherever the save left it.
        assert_eq!(Blob::of(dir.path()).bytes(), &new[..]);
        assert!(!dir.path().join(NEXT_FILE).exists());
    }

    /// A mapped library file can be asked for at once, and still reads as
    /// the file's bytes after.
    #[test]
    fn a_mapped_file_is_prefetched_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LIBRARY_FILE);
        let bytes: Vec<u8> = (0..1_000_000u32).map(|i| (i * 13) as u8).collect();
        std::fs::write(&path, &bytes).unwrap();
        let file = Mapped::open_holding(&path, true).expect("mapped");
        assert!(file.prefetch());
        assert_eq!(file.bytes(), &bytes[..]);
    }

    /// The bytes at `at` of the pattern the test below writes.
    fn pattern(at: usize, out: &mut [u8]) {
        for (i, word) in out.chunks_exact_mut(4).enumerate() {
            let v = ((at / 4 + i) as u32).wrapping_mul(2_654_435_761).wrapping_add(1);
            word.copy_from_slice(&v.to_le_bytes());
        }
    }

    /// A file of `len` bytes (whole MiB) of [`pattern`], written past the
    /// system's cache: none of its pages is in memory afterwards. False
    /// where the folder's file system does not take such writes.
    fn write_uncached(path: &std::path::Path, len: usize) -> bool {
        use std::io::Write;
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH
        const UNCACHED: u32 = 0x2000_0000 | 0x8000_0000;
        const CHUNK: usize = 1 << 20;
        let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .custom_flags(UNCACHED)
            .open(path)
        else {
            return false;
        };
        // Such writes want a buffer on a sector boundary.
        let mut store = vec![0u8; CHUNK + 4096];
        let start = store.as_ptr().align_offset(4096);
        for at in (0..len).step_by(CHUNK) {
            let chunk = &mut store[start..start + CHUNK];
            pattern(at, chunk);
            if file.write_all(chunk).is_err() {
                return false;
            }
        }
        true
    }

    /// The device loss of runs 72, 73 and 82: the library's file is
    /// replaced while it is mapped, and pages of the mapping that were not
    /// in memory then are read afterwards (in the runs: pages the trim let
    /// go and Windows gave to something else). With the file's handle kept
    /// open they still read as the old file. (With it closed, as before,
    /// all but the first few read as zeros on the PC this was found on.)
    #[test]
    fn a_replaced_library_file_still_reads_from_the_disk() {
        const LEN: usize = 8 << 20;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(LIBRARY_FILE);
        if !write_uncached(&path, LEN) {
            return; // no uncached writes here: nothing to show
        }
        let mapped = Mapped::open_holding(&path, true).expect("the file, mapped");
        // A save: the new library, renamed over the mapped one.
        let tmp = path.with_extension("tmp");
        {
            let mut file = Mapped::create(&tmp, LEN).expect("a new file, mapped");
            file.bytes_mut().fill(0xEE);
        }
        replace_library(dir.path(), &tmp).unwrap();
        // Every page of the old mapping, read for the first time now.
        let mut expected = vec![0u8; 4096];
        for (page, bytes) in mapped.bytes().chunks(4096).enumerate() {
            pattern(page * 4096, &mut expected);
            assert!(bytes == &expected[..], "page {page} of the replaced library no longer reads as the old file");
        }
    }

    #[test]
    fn concurrent_write_atomically_never_fails_or_truncates() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("host-pipelines.bin");
        let threads: Vec<_> = (0..4)
            .map(|t| {
                let target = target.clone();
                std::thread::spawn(move || {
                    let payload = vec![b'a' + t as u8; 4096];
                    for _ in 0..30 {
                        write_atomically(&target, &payload).unwrap();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let final_bytes = std::fs::read(&target).unwrap();
        assert_eq!(final_bytes.len(), 4096);
        assert!(final_bytes.iter().all(|&b| b == final_bytes[0]));
    }
}
