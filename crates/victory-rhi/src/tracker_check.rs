//! Layer 2's check mode (`VICTORY_LAYER_TRACKER=check`): the title's function runs, then the model runs on a scratch
//! copy of the regions the call may write (`tracker_plan`), and the two are compared: the result and every byte of
//! the regions. Nothing the model does reaches the title's memory, so the picture does not change.
//!
//! Reimplemented from cyberclanker/victory-rhi `layer_tracker.rs` (GPL-3.0), without its device-call-log shadow
//! machinery: counters and the first few differences are printed to stderr. Calls on one context are taken one at a
//! time (hashed spin locks), as a context shared by two threads would show the other thread's barriers as a
//! difference; a call that cannot get its lock soon runs unchecked.

use super::layer_tracker::{base, range_at};
use super::tracker_model::{self as m, Flavor, Host, Range};
use super::tracker_plan::{self as plan, Plan, R_BUSY, R_OVERFLOW, R_POOL, R_STRAY, R_VIRTUAL, R_ALIAS, REASONS, REASON_NAMES};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

thread_local! {
    /// A check is running on this thread: the title's functions it calls (which are wrapped too) just run.
    static IN_CHECK: Cell<bool> = const { Cell::new(false) };
}

/// One checked function's counters; `skips` by reason.
struct Stats {
    name: &'static str,
    calls: AtomicU64,
    matches: AtomicU64,
    mismatches: AtomicU64,
    skipped: AtomicU64,
    skips: [AtomicU64; REASONS],
}

impl Stats {
    const fn new(name: &'static str) -> Stats {
        Stats {
            name,
            calls: AtomicU64::new(0),
            matches: AtomicU64::new(0),
            mismatches: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            skips: [const { AtomicU64::new(0) }; REASONS],
        }
    }

    fn skip(&self, why: usize) {
        self.skipped.fetch_add(1, Relaxed);
        self.skips[why].fetch_add(1, Relaxed);
    }

    fn line(&self) -> String {
        let why: Vec<String> = (1..REASONS)
            .filter_map(|r| {
                let n = self.skips[r].load(Relaxed);
                (n > 0).then(|| format!("{} {n}", REASON_NAMES[r]))
            })
            .collect();
        format!(
            "{} {} calls, {} match, {} MISMATCH, {} skipped [{}]",
            self.name,
            self.calls.load(Relaxed),
            self.matches.load(Relaxed),
            self.mismatches.load(Relaxed),
            self.skipped.load(Relaxed),
            why.join(", ")
        )
    }

    /// Counts one comparison; on a difference prints it (the first eight times) with `inputs`.
    fn verdict(&self, result: Result<(), String>, inputs: impl FnOnce() -> String) {
        match result {
            Ok(()) => {
                let n = self.matches.fetch_add(1, Relaxed) + 1;
                if n >= 1 << 20 && n & (n - 1) == 0 {
                    eprintln!("VIctory: layer 2 check: {}", self.line());
                }
            }
            Err(why) => {
                let n = self.mismatches.fetch_add(1, Relaxed);
                if n < 8 {
                    eprintln!("VIctory: layer 2 check: {} MISMATCH #{}: {why}; inputs {}", self.name, n + 1, inputs());
                }
            }
        }
    }
}

static FRONT: Stats = Stats::new("TRACKER_FRONT");
static TRACK: Stats = Stats::new("TRACKER_TRACK");

/// The summary of both counters (for a log line at exit or on a request).
pub fn summary() -> String {
    format!("layer 2 tracker (check): {}; {}", FRONT.line(), TRACK.line())
}

/// The scratch host: reads see what the model wrote into the regions and the live memory elsewhere; writes outside
/// the regions are not made and the call is not judged.
struct Overlay {
    regions: Vec<(usize, Vec<u8>)>,
    skipped: usize,
}

impl Overlay {
    fn find(&self, a: usize, n: usize) -> Option<(usize, usize)> {
        self.regions
            .iter()
            .position(|(s, v)| a >= *s && a + n <= *s + v.len())
            .map(|i| (i, a - self.regions[i].0))
    }
    fn read<const N: usize>(&self, a: usize) -> [u8; N] {
        match self.find(a, N) {
            Some((i, o)) => self.regions[i].1[o..o + N].try_into().unwrap(),
            None => plan::rd::<[u8; N]>(a),
        }
    }
    fn write<const N: usize>(&mut self, a: usize, v: [u8; N]) {
        match self.find(a, N) {
            Some((i, o)) => self.regions[i].1[o..o + N].copy_from_slice(&v),
            None => self.skipped = R_STRAY,
        }
    }
}

impl Host for Overlay {
    fn r8(&self, a: usize) -> u8 {
        self.read::<1>(a)[0]
    }
    fn r16(&self, a: usize) -> u16 {
        u16::from_le_bytes(self.read(a))
    }
    fn r32(&self, a: usize) -> u32 {
        u32::from_le_bytes(self.read(a))
    }
    fn r64(&self, a: usize) -> u64 {
        u64::from_le_bytes(self.read(a))
    }
    fn w8(&mut self, a: usize, v: u8) {
        self.write(a, [v])
    }
    fn w16(&mut self, a: usize, v: u16) {
        self.write(a, v.to_le_bytes())
    }
    fn w32(&mut self, a: usize, v: u32) {
        self.write(a, v.to_le_bytes())
    }
    fn w64(&mut self, a: usize, v: u64) {
        self.write(a, v.to_le_bytes())
    }
    fn g(&self, off: usize) -> usize {
        base() + off
    }
    fn skip(&mut self) {
        self.skipped = R_STRAY;
    }
    fn barrier_overflow(&mut self, _: Flavor, _: usize, _: usize) {
        self.skipped = R_OVERFLOW;
    }
    fn pool_grow(&mut self, pool: usize, _: u64) -> usize {
        self.skipped = R_POOL;
        pool
    }
    fn call_virtual_emit(&mut self, _: usize, _: usize, _: usize, _: u32, _: u32, _: Range) {
        self.skipped = R_VIRTUAL;
    }
    fn call_alias_member_compute(&mut self, _: usize, _: usize) {
        self.skipped = R_ALIAS;
    }
}

fn read_bytes(a: usize, n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    // SAFETY: a region of the plan: fields of the title's objects the call reads or writes.
    unsafe { std::ptr::copy_nonoverlapping(a as *const u8, v.as_mut_ptr(), n) };
    v
}

fn hexs(b: &[u8]) -> String {
    b.iter().take(48).map(|x| format!("{x:02x}")).collect()
}

static CTX_LOCKS: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];

struct CtxLock(Option<usize>);

impl CtxLock {
    fn take(ctx: usize) -> CtxLock {
        let i = (ctx >> 4) % 64;
        for _ in 0..20_000 {
            if CTX_LOCKS[i].compare_exchange(false, true, Acquire, Relaxed).is_ok() {
                return CtxLock(Some(i));
            }
            std::hint::spin_loop();
        }
        CtxLock(None)
    }
}

impl Drop for CtxLock {
    fn drop(&mut self) {
        if let Some(i) = self.0 {
            CTX_LOCKS[i].store(false, Release);
        }
    }
}

/// One checked call: snapshot, the title's function, the model on the scratch copy, compare.
fn checked<R: Copy + PartialEq + std::fmt::Debug>(
    stats: &Stats,
    ctx: usize,
    tex: usize,
    lock: &CtxLock,
    run: impl FnOnce() -> R,
    model: impl FnOnce(&mut Overlay) -> R,
    inputs: impl FnOnce() -> String,
) -> R {
    stats.calls.fetch_add(1, Relaxed);
    let mut p = Plan::default();
    let planned = if lock.0.is_some() { plan::build(&mut p, base(), ctx, tex) } else { Err(R_BUSY) };
    if let Err(why) = planned {
        stats.skip(why);
        return run();
    }
    p.finish();
    let before: Vec<(usize, Vec<u8>)> = p.regions.iter().map(|&(a, n)| (a, read_bytes(a, n))).collect();
    let result = run();
    let mut ov = Overlay { regions: before, skipped: 0 };
    let ours = model(&mut ov);
    if ov.skipped != 0 {
        stats.skip(ov.skipped);
        return result;
    }
    let verdict = (|| {
        if ours != result {
            return Err(format!("the result differs: the original returned {result:?}, ours {ours:?}"));
        }
        for (a, v) in &ov.regions {
            let mut after = read_bytes(*a, v.len());
            let mut v = v.clone();
            // the pool's chunk-list head is changed by other threads while a call runs
            for &(ia, il) in &p.ignore {
                for k in ia.max(*a)..(ia + il).min(*a + v.len()) {
                    v[k - *a] = after[k - *a];
                }
            }
            if v != after {
                let at = v.iter().zip(after.iter()).position(|(x, y)| x != y).unwrap_or(0);
                after.drain(..at);
                return Err(format!(
                    "region {a:#x}+{:#x}: byte +{at:#x} differs: the original left {}, ours expects {}",
                    v.len(),
                    hexs(&after),
                    hexs(&v[at..])
                ));
            }
        }
        Ok(())
    })();
    stats.verdict(verdict, inputs);
    result
}

pub(super) fn front(
    orig: extern "win64" fn(usize, u32, usize, *const u8, usize),
    ctx: usize,
    flag: u32,
    tex: usize,
    range: *const u8,
    usage: usize,
) {
    if IN_CHECK.get() {
        return orig(ctx, flag, tex, range, usage);
    }
    let lock = CtxLock::take(ctx);
    IN_CHECK.set(true);
    let r = range_at(range);
    checked(
        &FRONT,
        ctx,
        tex,
        &lock,
        || orig(ctx, flag, tex, range, usage),
        |ov| m::front(ov, ctx, flag as u8, tex, r, usage as u16),
        || format!("ctx {ctx:#x} flag {flag} tex {tex:#x} range {r:x?} usage {:#x}", usage as u16),
    );
    IN_CHECK.set(false);
}

pub(super) fn track(
    orig: extern "win64" fn(usize, u32, usize, *const u8, usize, usize) -> u32,
    ctx: usize,
    flag: u32,
    tex: usize,
    range: *const u8,
    usage: usize,
    probe: usize,
) -> u32 {
    if IN_CHECK.get() {
        return orig(ctx, flag, tex, range, usage, probe);
    }
    let lock = CtxLock::take(ctx);
    IN_CHECK.set(true);
    let r = range_at(range);
    let result = checked(
        &TRACK,
        ctx,
        tex,
        &lock,
        || orig(ctx, flag, tex, range, usage, probe) & 1,
        |ov| u32::from(m::track(ov, ctx, flag as u8, tex, r, usage as u16, probe as u8)),
        || format!("ctx {ctx:#x} flag {flag} tex {tex:#x} range {r:x?} usage {:#x} probe {}", usage as u16, probe as u8),
    );
    IN_CHECK.set(false);
    result
}
