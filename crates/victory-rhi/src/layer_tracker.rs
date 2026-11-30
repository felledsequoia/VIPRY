//! Layer 2: the title's texture state tracker (`VICTORY_LAYER_TRACKER`: unset or `1` on, `0` off, `check`;
//! `docs/rhi-replacement-plan.md`, "Layer 2: texture state tracker").
//!
//! Ported from cyberclanker/victory-rhi `layer_tracker.rs` (GPL-3.0), reshaped: the model of the title's tracker
//! (`tracker_model`) runs behind two entry wrappers, the front end of the 640 recorders (`0x4DBCE00`) and the tracker
//! entry (`0x4DBD6C0`). Everything below them (first use, chain B, the emit of a transition, the layout, the texture
//! barrier append) is the model's own code when the model runs, and the title's when it does not.
//!
//! **Per-call fallback.** The cyberclanker layer replaced all twelve functions outright and, with it on, the title's
//! white flash at a bright cut lasted about 430 frames: in 0.4 % of the calls the model wrote outside the regions the
//! check had planned for it (16,134 of 4.2 million), and those were never compared. Here each call runs the model on
//! the title's memory with a bound (`tracker_plan`) and an undo log; the model's writes are checked against the
//! bound before they are made. A write outside it, a pointer the plan cannot follow, a full barrier array, the
//! pool's slow path, a virtual emit or a compute alias transition (what the model leaves to the title) undoes the call
//! and runs the title's own function instead. So a call the model does not provably cover is always the title's.
//!
//! The resolver at list close is the title's and works on the same records, columns, nodes and barrier arrays.
//! Direct callers of the functions below the entries (first use, the tracker core `0x4DBDA30`, emit, ...) keep
//! calling the title's code, which writes the same layout.

use super::tracker_check;
use super::tracker_model::{self as m, Flavor, Host, Range};
use super::tracker_plan::{self as plan, Plan, R_FIELDS, REASON_NAMES, REASONS, R_ALIAS, R_OVERFLOW, R_POOL, R_STRAY, R_VIRTUAL};
use super::tramp::{Jump, ShadowSite};
use super::{Mode, Site, wrap};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering::*};

pub(super) static BASE: AtomicUsize = AtomicUsize::new(0);
/// 0 off, 1 on, 2 check.
static INSTALLED: AtomicU8 = AtomicU8::new(0);
/// The title's functions (stubs), set at install.
pub(super) static ORIG_FRONT: AtomicUsize = AtomicUsize::new(0);
pub(super) static ORIG_TRACK: AtomicUsize = AtomicUsize::new(0);

/// Calls that ran the model to the end, calls left to the title.
static MODEL_CALLS: AtomicU64 = AtomicU64::new(0);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
static BY_REASON: [AtomicU64; REASONS] = [const { AtomicU64::new(0) }; REASONS];

pub(super) fn base() -> usize {
    BASE.load(Relaxed)
}

/// The layer's switch.
pub fn mode() -> Mode {
    Mode::parse_default_on(std::env::var("VICTORY_LAYER_TRACKER").ok().as_deref())
}

/// Whether the layer is installed (on or check).
pub fn installed() -> bool {
    INSTALLED.load(Relaxed) != 0
}

pub(super) fn range_at(p: *const u8) -> Range {
    let a = p as usize;
    Range { w0: plan::rd(a), w1: plan::rd(a + 2), w2: plan::rd(a + 4) }
}

// ---- the guarded live host ----

/// What is kept so that a call can be undone: each write's address, size and the bytes it replaced.
#[derive(Default)]
struct Scratch {
    plan: Plan,
    undo: Vec<(usize, u8, u64)>,
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = RefCell::new(Scratch::default());
}

/// The title's memory with every write checked against the plan and logged. Once a write falls outside the plan (or
/// the model asks for something it leaves to the title) `bad` is set, no more writes are made, and the caller undoes
/// the call.
struct Guarded<'a> {
    plan: &'a Plan,
    undo: &'a mut Vec<(usize, u8, u64)>,
    bad: usize,
    stray_at: usize,
    stray_len: usize,
    /// Set by a read at an address no title object can have (a pointer of -1, null, a small offset from null).
    /// The read gives 0 and the call is left to the title, which knows what such a field means.
    wild: Cell<bool>,
}

impl Guarded<'_> {
    fn get<T: Copy + Default>(&self, a: usize) -> T {
        if !(0x1_0000..0x7FFF_FFFF_FFFF).contains(&a) || self.wild.get() {
            self.wild.set(true);
            return T::default();
        }
        plan::rd(a)
    }

    fn put<const N: usize>(&mut self, a: usize, v: [u8; N]) {
        if self.bad != 0 || self.wild.get() {
            return;
        }
        if !self.plan.contains(a, N) {
            self.bad = R_STRAY;
            self.stray_at = a;
            self.stray_len = N;
            return;
        }
        let mut old = [0u8; 8];
        old[..N].copy_from_slice(&plan::rd::<[u8; N]>(a));
        self.undo.push((a, N as u8, u64::from_le_bytes(old)));
        // SAFETY: inside a region the plan bounded for this call (fields of the title's own objects).
        unsafe { (a as *mut [u8; N]).write_unaligned(v) }
    }
}

impl Host for Guarded<'_> {
    fn r8(&self, a: usize) -> u8 {
        self.get(a)
    }
    fn r16(&self, a: usize) -> u16 {
        self.get(a)
    }
    fn r32(&self, a: usize) -> u32 {
        self.get(a)
    }
    fn r64(&self, a: usize) -> u64 {
        self.get(a)
    }
    fn w8(&mut self, a: usize, v: u8) {
        self.put(a, [v])
    }
    fn w16(&mut self, a: usize, v: u16) {
        self.put(a, v.to_le_bytes())
    }
    fn w32(&mut self, a: usize, v: u32) {
        self.put(a, v.to_le_bytes())
    }
    fn w64(&mut self, a: usize, v: u64) {
        self.put(a, v.to_le_bytes())
    }
    fn g(&self, off: usize) -> usize {
        base() + off
    }
    fn skip(&mut self) {
        self.bad = R_STRAY;
    }
    fn barrier_overflow(&mut self, _: Flavor, _: usize, _: usize) {
        self.bad = R_OVERFLOW;
    }
    fn pool_grow(&mut self, pool: usize, _: u64) -> usize {
        self.bad = R_POOL;
        pool
    }
    fn call_virtual_emit(&mut self, _: usize, _: usize, _: usize, _: u32, _: u32, _: Range) {
        self.bad = R_VIRTUAL;
    }
    fn call_alias_member_compute(&mut self, _: usize, _: usize) {
        self.bad = R_ALIAS;
    }
}

fn rollback(undo: &[(usize, u8, u64)]) {
    for &(a, n, old) in undo.iter().rev() {
        let bytes = old.to_le_bytes();
        // SAFETY: the same bytes the call wrote (inside its plan), put back.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), a as *mut u8, usize::from(n)) }
    }
}

/// Counts a call left to the title; the first few of each reason are printed, with where the model went astray.
fn fell_back(why: usize, ctx: usize, tex: usize, stray: Option<(usize, usize)>) {
    FALLBACKS.fetch_add(1, Relaxed);
    let n = BY_REASON[why].fetch_add(1, Relaxed);
    if n < 8 {
        let at = match stray {
            Some((stray_at, stray_len)) if why == R_STRAY && stray_len != 0 => format!(
                "; the model wrote {} bytes at {:#x} (ctx {:+#x}, texture {:+#x}, image {:+#x})",
                stray_len,
                stray_at,
                stray_at.wrapping_sub(ctx) as isize,
                stray_at.wrapping_sub(tex) as isize,
                stray_at.wrapping_sub(base()) as isize,
            ),
            _ => String::new(),
        };
        eprintln!(
            "VIctory: layer 2: call #{} left to the title ({}): ctx {ctx:#x} texture {tex:#x}{at}",
            n + 1,
            REASON_NAMES[why]
        );
    }
}

/// Runs the model for `(ctx, tex)` on the title's memory under its bound. `None`: the call is undone and the title's
/// function must run.
fn attempt<R>(ctx: usize, tex: usize, model: impl FnOnce(&mut Guarded) -> R) -> Option<R> {
    let out = SCRATCH.with(|s| {
        // not re-entered (the model calls nothing of the title's), but a borrow that fails is simply a fallback
        let mut s = s.try_borrow_mut().ok()?;
        let Scratch { plan, undo } = &mut *s;
        plan.clear();
        undo.clear();
        if let Err(why) = plan::build(plan, base(), ctx, tex) {
            return Some(Err((why, None)));
        }
        plan.finish();
        let mut g = Guarded { plan, undo, bad: 0, stray_at: 0, stray_len: 0, wild: Cell::new(false) };
        let r = model(&mut g);
        if g.bad == 0 && g.wild.get() {
            g.bad = plan::R_POINTER;
        }
        if g.bad != 0 {
            rollback(g.undo);
            let (why, at, len) = (g.bad, g.stray_at, g.stray_len);
            return Some(Err((why, Some((at, len)))));
        }
        Some(Ok(r))
    });
    match out {
        Some(Ok(r)) => {
            let n = MODEL_CALLS.fetch_add(1, Relaxed) + 1;
            if n >= 1 << 22 && n & (n - 1) == 0 {
                eprintln!("VIctory: layer 2: {}", summary_line());
            }
            Some(r)
        }
        Some(Err((why, at))) => {
            fell_back(why, ctx, tex, at);
            None
        }
        None => {
            fell_back(R_FIELDS, ctx, tex, None);
            None
        }
    }
}

fn summary_line() -> String {
    let parts: Vec<String> = (1..REASONS)
        .filter_map(|r| {
            let n = BY_REASON[r].load(Relaxed);
            (n > 0).then(|| format!("{} {n}", REASON_NAMES[r]))
        })
        .collect();
    format!(
        "tracker: {} calls by the model, {} left to the title [{}]",
        MODEL_CALLS.load(Relaxed),
        FALLBACKS.load(Relaxed),
        parts.join(", ")
    )
}

// ---- the entries ----

type FrontFn = extern "win64" fn(usize, u32, usize, *const u8, usize);
type TrackFn = extern "win64" fn(usize, u32, usize, *const u8, usize, usize) -> u32;

extern "win64" fn w_front(ctx: usize, flag: u32, tex: usize, range: *const u8, usage: usize) {
    // SAFETY: the stub is the title's function with this signature.
    let orig: FrontFn = unsafe { std::mem::transmute(ORIG_FRONT.load(Relaxed)) };
    if INSTALLED.load(Relaxed) == 2 {
        return tracker_check::front(orig, ctx, flag, tex, range, usage);
    }
    let r = range_at(range);
    if attempt(ctx, tex, |h| m::front(h, ctx, flag as u8, tex, r, usage as u16)).is_none() {
        orig(ctx, flag, tex, range, usage);
    }
}

extern "win64" fn w_track(ctx: usize, flag: u32, tex: usize, range: *const u8, usage: usize, probe: usize) -> u32 {
    // SAFETY: the stub is the title's function with this signature.
    let orig: TrackFn = unsafe { std::mem::transmute(ORIG_TRACK.load(Relaxed)) };
    if INSTALLED.load(Relaxed) == 2 {
        return tracker_check::track(orig, ctx, flag, tex, range, usage, probe);
    }
    let r = range_at(range);
    match attempt(ctx, tex, |h| m::track(h, ctx, flag as u8, tex, r, usage as u16, probe as u8)) {
        Some(b) => u32::from(b),
        None => orig(ctx, flag, tex, range, usage, probe),
    }
}

// ---- the sites ----

include!("layer_tracker_bytes.rs");

fn sites() -> [(ShadowSite, usize, &'static AtomicUsize); 2] {
    [
        (
            ShadowSite {
                site: Site { name: "TRACKER_FRONT", rva: 0x4DB_CE00, expected: FRONT_BYTES },
                insns: FRONT_INSNS,
                jump: Jump::Near5,
            },
            w_front as *const () as usize,
            &ORIG_FRONT,
        ),
        (
            ShadowSite {
                site: Site { name: "TRACKER_TRACK", rva: 0x4DB_D6C0, expected: TRACK_BYTES },
                insns: TRACK_INSNS,
                jump: Jump::Near5,
            },
            w_track as *const () as usize,
            &ORIG_TRACK,
        ),
    ]
}

/// Installs the layer unless `VICTORY_LAYER_TRACKER=0`. All or nothing: both sites' bytes and trampolines are
/// planned first (nothing is written when one fails); the second one failing puts the first one back.
pub(super) fn install(base: usize, size: usize) {
    let mode = mode();
    if mode == Mode::Off {
        return;
    }
    BASE.store(base, Relaxed);
    let sites = sites();
    for (s, w, _) in &sites {
        let end = s.site.rva.checked_add(s.site.expected.len()).filter(|&e| e <= size);
        let Some(end) = end else {
            eprintln!("VIctory: layer 2 (tracker) not installed, no site was touched: {} lies outside the image", s.site.name);
            return;
        };
        let _ = end;
        // SAFETY: inside the mapped image (checked above); title code has not run yet.
        let actual = unsafe { std::slice::from_raw_parts((base + s.site.rva) as *const u8, s.site.expected.len()) };
        let at = base + s.site.rva;
        if let Err(why) = super::check_bytes(actual, &s.site).and_then(|_| super::tramp::plan(s, actual, at, at + 0x1000, at + 0x2000, *w).map(|_| ())) {
            eprintln!("VIctory: layer 2 (tracker) not installed, no site was touched: {why}");
            return;
        }
    }
    let saved: Vec<(usize, [u8; 12])> = sites
        .iter()
        .map(|(s, _, _)| {
            let mut b = [0u8; 12];
            // SAFETY: checked above.
            b.copy_from_slice(unsafe { std::slice::from_raw_parts((base + s.site.rva) as *const u8, 12) });
            (base + s.site.rva, b)
        })
        .collect();
    // Which entry is wrapped decides `INSTALLED` first: a call that lands in a wrapper right after its jump is
    // written needs the stub address, so the stub is stored by `wrap::install` before this returns, and the mode
    // is set before the first jump.
    INSTALLED.store(if mode == Mode::Check { 2 } else { 1 }, Relaxed);
    for (s, w, slot) in &sites {
        match wrap::install(base, size, s, *w) {
            Ok(stub) => slot.store(stub, Relaxed),
            Err(why) => {
                restore(&saved);
                INSTALLED.store(0, Relaxed);
                eprintln!("VIctory: layer 2 (tracker) not installed, the sites patched were put back: {why}");
                return;
            }
        }
    }
    if mode == Mode::Check {
        eprintln!(
            "VIctory: layer 2 (tracker, VICTORY_LAYER_TRACKER=check): the front end and the tracker entry wrapped; the title's runs, ours runs on a scratch copy of what the call may write, and the two are compared"
        );
    } else {
        eprintln!(
            "VIctory: layer 2 (tracker, VICTORY_LAYER_TRACKER=on): the front end and the tracker entry run the model on the title's memory under a per-call bound; a call that leaves the bound is undone and left to the title"
        );
    }
}

fn restore(saved: &[(usize, [u8; 12])]) {
    unsafe extern "system" {
        fn VirtualProtect(addr: *mut u8, size: usize, protect: u32, old: *mut u32) -> i32;
        fn FlushInstructionCache(process: isize, addr: *const u8, size: usize) -> i32;
        fn GetCurrentProcess() -> isize;
    }
    for (at, bytes) in saved {
        let mut old = 0u32;
        // SAFETY: the same range the installer wrote, made writable for the copy and put back.
        unsafe {
            if VirtualProtect(*at as *mut u8, 12, 0x40, &mut old) != 0 {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), *at as *mut u8, 12);
                VirtualProtect(*at as *mut u8, 12, old, &mut old);
                FlushInstructionCache(GetCurrentProcess(), *at as *const u8, 12);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sites_have_bytes_and_a_plan() {
        let mut rvas = Vec::new();
        for (s, w, _) in sites() {
            assert!(s.site.expected.len() >= 12, "{}", s.site.name);
            super::super::tramp::plan(&s, s.site.expected, 0x1000_0000, 0x1000_1000, 0x1000_2000, w)
                .unwrap_or_else(|e| panic!("{e}"));
            rvas.push(s.site.rva);
        }
        rvas.sort_unstable();
        rvas.dedup();
        assert_eq!(rvas.len(), 2);
    }

    #[test]
    fn a_write_outside_the_bound_is_refused_and_the_call_undone() {
        let mut live = [0x11u8; 64];
        let at = live.as_mut_ptr() as usize;
        let mut p = Plan::default();
        p.add(at + 8, 16);
        p.add(at + 24, 8); // touches: one region
        p.finish();
        assert_eq!(p.regions.len(), 1);
        let mut undo = Vec::new();
        let mut g = Guarded { plan: &p, undo: &mut undo, bad: 0, stray_at: 0, stray_len: 0 };
        g.w32(at + 8, 0xAABB_CCDD);
        g.w64(at + 24, 0x1122_3344_5566_7788);
        assert_eq!(g.bad, 0);
        g.w32(at + 30, 1); // runs past the end (at + 32)
        assert_eq!(g.bad, R_STRAY);
        g.w8(at, 9); // nothing more is written once the call is bad
        rollback(g.undo);
        assert!(live.iter().all(|&b| b == 0x11), "every byte as before");
    }

    #[test]
    fn a_model_wish_for_the_title_marks_the_call() {
        let p = Plan::default();
        let mut undo = Vec::new();
        let mut g = Guarded { plan: &p, undo: &mut undo, bad: 0, stray_at: 0, stray_len: 0 };
        g.barrier_overflow(m::GFX, 0, 0);
        assert_eq!(g.bad, R_OVERFLOW);
    }
}
