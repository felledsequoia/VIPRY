//! The bound of what one call of the tracker's front end or tracker entry may write (`tracker_plan`): the regions of
//! the title's memory that the model touches for a context and a texture, computed from the state before the call.
//!
//! Layer 2 runs the model on the title's live memory; a write outside these regions means the model went somewhere
//! the plan did not foresee, and that call is undone and left to the title's own function (the per-call fallback).
//! The check mode runs the same plan over a scratch copy. Reimplemented from cyberclanker/victory-rhi
//! `layer_tracker.rs` (GPL-3.0): the plan builder is theirs in substance; the region set is sorted and merged once.

use super::tracker_model as m;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Why a call is left to the title (or, in the check mode, not judged); counted apart.
pub const R_POINTER: usize = 1;
pub const R_ID: usize = 2;
pub const R_FIELDS: usize = 3;
pub const R_FULL: usize = 4;
pub const R_OVERFLOW: usize = 5;
pub const R_POOL: usize = 6;
pub const R_VIRTUAL: usize = 7;
pub const R_ALIAS: usize = 8;
pub const R_STRAY: usize = 9;
pub const R_TEX: usize = 10;
pub const R_VTABLE: usize = 11;
pub const R_BUSY: usize = 12;
pub const REASONS: usize = 13;
pub const REASON_NAMES: [&str; REASONS] = [
    "-", "wild pointer", "texture id", "context fields", "array nearly full", "full-array flush",
    "pool slow path", "virtual emit", "compute alias", "write outside the bound", "texture pointer",
    "context vtable", "another call on the context",
];

pub fn rd<T: Copy>(a: usize) -> T {
    // SAFETY: a field of an object (or global) of the title that the title's own function reads at this address.
    unsafe { (a as *const T).read_unaligned() }
}

/// The regions a call may write: collected, then sorted and merged where they touch.
#[derive(Default)]
pub struct Plan {
    pub regions: Vec<(usize, usize)>,
    /// Regions the check mode does not compare (another thread changes them).
    pub ignore: Vec<(usize, usize)>,
}

impl Plan {
    pub fn clear(&mut self) {
        self.regions.clear();
        self.ignore.clear();
    }

    pub fn add(&mut self, at: usize, len: usize) {
        if len != 0 {
            self.regions.push((at, len));
        }
    }

    /// Sorts the regions and merges those that overlap or touch.
    pub fn finish(&mut self) {
        self.regions.sort_unstable();
        let mut out: Vec<(usize, usize)> = Vec::with_capacity(self.regions.len());
        for &(a, l) in &self.regions {
            match out.last_mut() {
                Some(last) if a <= last.0 + last.1 => last.1 = last.1.max(a + l - last.0),
                _ => out.push((a, l)),
            }
        }
        self.regions = out;
    }

    /// Whether `[a, a + n)` lies inside one region (after `finish`).
    pub fn contains(&self, a: usize, n: usize) -> bool {
        let i = self.regions.partition_point(|&(s, _)| s <= a);
        i > 0 && {
            let (s, l) = self.regions[i - 1];
            a + n <= s + l
        }
    }
}

/// The fields of a texture's record one context reads and writes: its pending slots, epoch and column, and the
/// nodes already there for this epoch.
fn add_record(
    p: &mut Plan,
    rec: usize,
    idx: usize,
    slot: usize,
    epoch: u32,
    nsub: usize,
    slotted: bool,
) -> Result<(), usize> {
    if slotted {
        p.add(rec + slot * 8, 8);
        p.add(rec + 0x28 + slot * 8, 8);
    }
    p.add(rec + 0x50 + idx * 4, 4);
    p.add(rec + 0x84 + idx * nsub * 8, nsub * 8);
    if slotted && rd::<u32>(rec + 0x50 + idx * 4) == epoch {
        let sizes = [m::node_size_a(nsub as u16), m::node_size_b(nsub as u16)];
        for (at, size) in [(rec + slot * 8, sizes[0]), (rec + 0x28 + slot * 8, sizes[1])] {
            let node = rd::<usize>(at);
            if node != 0 {
                if !(0x1_0000..0x7FFF_FFFF_FFFF).contains(&node) {
                    return Err(R_POINTER);
                }
                p.add(node, size as usize);
            }
        }
    }
    Ok(())
}

/// The regions a call of the front end or the tracker for `(ctx, tex)` may write, from the state before it: this
/// context's own fields of the texture's record, its column, the pool cursor and the chain tails (and what they point
/// at), the nodes (existing, and the room the next ones take from the pool), and the tail of the barrier arrays of
/// the list the context emits to. None: the call cannot be bounded (an id outside the table, a context of another
/// class).
pub fn build(p: &mut Plan, b: usize, ctx: usize, tex: usize) -> Result<(), usize> {
    if rd::<u8>(ctx + m::CTX_ENABLE) != 1 {
        return Ok(());
    }
    // pointers the call would follow: a null or wild one is not bounded (and not read here)
    let ok = |p: usize| (0x1_0000..0x7FFF_FFFF_FFFF).contains(&p);
    let (vtable, tail_a, tail_b) = (
        rd::<usize>(ctx),
        rd::<usize>(ctx + m::CTX_TAIL_A),
        rd::<usize>(ctx + m::CTX_TAIL_B),
    );
    if !ok(tex) {
        return Err(R_TEX);
    }
    if !ok(vtable) {
        return Err(R_VTABLE);
    }
    let id = usize::from(rd::<u16>(tex + 0x12));
    let count = rd::<u64>(b + RECORD_COUNT) as usize;
    if id == 0 || id > count {
        return Err(R_ID);
    }
    let table = rd::<usize>(b + m::RECORD_TABLE);
    if !ok(table) {
        return Err(R_POINTER);
    }
    let rec = rd::<usize>(table + (id - 1) * 8);
    if !ok(rec) {
        return Err(R_POINTER);
    }
    let idx = rd::<u32>(ctx + m::CTX_INDEX) as usize;
    let slot = rd::<u32>(ctx + m::CTX_SLOT) as usize;
    let epoch = rd::<u32>(ctx + m::CTX_EPOCH);
    let nsub = usize::from(rd::<u16>(rec + 0x80));
    // A context with no list slot (slot 0xFFFFFFFF: the opening's index-0 context, epoch 0) never reaches the
    // per-slot pending fields (the title indexes `rec + slot * 8` only on a first use, and its states are known), so
    // its slot regions are left out of the plan; a write there would show as a write outside the bound.
    let slotted = slot < 5;
    if idx >= 12 || (slot >= 5 && slot != 0xFFFF_FFFF) || nsub == 0 || nsub > 2048 {
        // Which field, for the first few (the reason is counted by the caller).
        static SHOWN: AtomicU64 = AtomicU64::new(0);
        if SHOWN.fetch_add(1, Relaxed) < 12 {
            eprintln!(
                "VIctory: layer 2 check: context fields out of range: ctx {ctx:#x} index {idx} slot {slot} epoch {epoch:#x} nsub {nsub} enable {} mode {} tex {tex:#x} id {id}",
                rd::<u8>(ctx + m::CTX_ENABLE),
                rd::<u8>(ctx + 0x12295),
            );
        }
        return Err(R_FIELDS);
    }
    add_record(p, rec, idx, slot, epoch, nsub, slotted)?;
    // The pool's `+0x20..+0x30` is the shared head of the title's chunk list (`0xA370`, `cmpxchg16b`): other threads
    // change it while a call runs. The model reads it (the limit) but it is not compared.
    p.add(ctx + m::CTX_POOL, 0x30);
    p.ignore.push((ctx + m::CTX_POOL + 0x20, 0x10));
    p.add(ctx + m::CTX_TAIL_A, 16);
    // a context with no open list has no tails; a call that needs one writes through it and is skipped as stray
    if ok(tail_a) {
        p.add(tail_a, 8);
    }
    if ok(tail_b) {
        p.add(tail_b, 8);
    }
    let size_a = m::node_size_a(nsub as u16);
    let size_b = m::node_size_b(nsub as u16);
    // The alias group: the emit moves every member to `0x11C`, so the members' own record fields for this context are
    // read and written too. They are copied now, before the original runs, so that ours sees them as the original did.
    if rd::<u8>(tex + 0x10) & 4 == 0 {
        let mut node = rd::<usize>(tex + 0x30);
        let mut hops = 0;
        while ok(node) && hops < 16 && rd::<usize>(node) & 7 != 2 {
            node = rd::<usize>(node) & !7;
            hops += 1;
        }
        if ok(node) && hops < 16 {
            // Groups of 68 and 72 members were seen in the opening; past 1024 the call is left unchecked.
            let members = rd::<u32>(node + 0x14) as usize;
            if members > 1024 {
                return Err(R_FIELDS);
            }
            for i in 0..members {
                let member = rd::<usize>(node + 0x18 + i * 8);
                if !ok(member) {
                    return Err(R_POINTER);
                }
                let mid = usize::from(rd::<u16>(member + 0x12));
                if mid == 0 || mid > count {
                    return Err(R_ID);
                }
                let mrec = rd::<usize>(table + (mid - 1) * 8);
                let mnsub = usize::from(rd::<u16>(mrec.max(0x10000) + 0x80));
                if !ok(mrec) || mnsub == 0 || mnsub > 2048 {
                    return Err(R_FIELDS);
                }
                add_record(p, mrec, idx, slot, epoch, mnsub, slotted)?;
            }
        }
    }
    // the room the pool gives the next nodes (at most one of each kind per call)
    let pool = ctx + m::CTX_POOL;
    let (pbase, cursor) = (rd::<u64>(pool), rd::<u32>(pool + 0x10));
    let addr = (u64::from(cursor).wrapping_add(pbase).wrapping_add(7)) & !7;
    let pool_end = pbase.wrapping_add(u64::from(rd::<u32>(pool + 8)));
    if !ok(pbase as usize) {
        return Err(R_POINTER);
    }
    if addr < pool_end {
        let want = size_a + size_b + 32;
        p.add(addr as usize, want.min(pool_end - addr) as usize);
    }
    // the list the emit goes to, by the context's class
    let f = rd::<usize>(vtable + 0x10);
    let list = if f == b + m::EMIT_GFX_THUNK {
        ctx + m::LIST_GFX
    } else if f == b + m::EMIT_COMPUTE_THUNK {
        ctx + m::LIST_COMPUTE
    } else {
        // another class: a call that needs no barrier is judged; one that emits asks the title's virtual method
        // (the model then says so and the call is skipped)
        return Ok(());
    };
    p.add(ctx + m::CTX_FLAGS, 1);
    p.add(list + m::L_GROUP_COUNT, 16);
    let room = (2 * nsub + 2).min(m::MAX_BARRIERS as usize);
    let groups = rd::<u32>(list + m::L_GROUP_COUNT) as usize;
    let first_group = groups.max(1) - 1;
    let last_group = (first_group + room + 1).min(m::MAX_GROUPS as usize);
    p.add(
        list + m::L_GROUPS + first_group * 16,
        (last_group - first_group) * 16,
    );
    let tex_n = rd::<u32>(list + m::L_TEX_COUNT) as usize;
    let buf_n = rd::<u32>(list + m::L_BUF_COUNT) as usize;
    if tex_n >= m::MAX_BARRIERS as usize || buf_n >= m::MAX_BARRIERS as usize {
        return Err(R_FULL);
    }
    let cap = m::MAX_BARRIERS as usize;
    p.add(
        list + m::L_TEX_BARRIERS + (tex_n + 1) * 64,
        room.min(cap - tex_n) * 64,
    );
    p.add(
        list + m::L_BUF_BARRIERS + (buf_n + 1) * 40,
        room.min(cap - buf_n) * 40,
    );
    Ok(())
}

/// The number of textures with a record (the largest valid id).
const RECORD_COUNT: usize = 0xA94_3AB8;
