//! Console threads in a group of several host waves take their base from an
//! LDS counter, not from a rounded-down flat id.
//!
//! A 32-lane host need not give each wave a wave-aligned run of flat ids: a
//! group laid out as 16 x 2 tiles gives two waves of a 32 x 2 group the same
//! first id. The waves instead reserve console threads in entry order, as a
//! wave64-in-halves program already does. `VICTORY_THREAD_TICKET=1` turns this
//! on; the switch is part of the shader cache key.

use super::*;

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_TICKET: std::cell::Cell<Option<bool>> =
        const { std::cell::Cell::new(None) };
}

pub(super) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_TICKET.with(|c| c.get()) {
        return on;
    }
    std::env::var_os("VICTORY_THREAD_TICKET").is_some_and(|v| v == "1")
}

/// The first console thread of this host wave, with the counter in `slot`.
pub(super) fn wave_base(l: &mut Lower<'_>) -> Option<V> {
    let slot = l.halves.or(l.ticket)?;
    if slot == super::super::lds_exact::NO_COUNTER {
        return None;
    }
    if let Some(v) = l.wave_base {
        return Some(v);
    }
    let (e, i32t) = (l.s.entry, l.s.t.i32);
    let lds = l.s.lds();
    let k = l.s.m.i32(slot);
    let ptr = l.s.m.element(e, lds, k);
    let zero = l.s.m.i32(0);
    l.s.m.store(e, ptr, zero);
    if let (Some(first), StageIo::Cs(cs)) = (l.pairs, &l.x.native.io) {
        // The console waves' meeting counters too: thread n zeroes counter n
        // (the last one past them).
        let waves = cs.threads.iter().product::<u32>() / 64;
        let flat = l.s.op(e, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let last = l.s.m.i32(waves - 1);
        let past = l.s.m.cmp(e, pred::IUGT, flat, last);
        let n = l.s.m.select(e, past, last, flat);
        let first = l.s.m.i32(first);
        let at = l.s.m.bin(e, Bin::Add, first, n);
        let ptr = l.s.m.element(e, lds, at);
        l.s.m.store(e, ptr, zero);
    }
    l.group_sync(e);
    let base = if l.ticket.is_some() {
        // Rank the active lanes, so each wave takes its next run of console
        // threads even when the group's flat ids are not wave-aligned.
        let w = l.s.wave_size.unwrap_or(32);
        let group: u32 = l.s.threads.map_or(w, |t| t.iter().product());
        let one = l.s.m.i32(1);
        let (sum, unsigned) = (l.s.m.i8(0), l.s.m.i8(1));
        let count = l.s.op(e, "waveActiveOp.i32", Attr::NoUnwind, i32t, 119, &[one, sum, unsigned]);
        let rank = l.s.op(e, "wavePrefixOp.i32", Attr::NoUnwind, i32t, 121, &[one, sum, unsigned]);
        let kw = l.s.m.i32(w);
        let full = l.s.m.cmp(e, pred::EQ, count, kw);
        let first = l.s.m.cmp(e, pred::EQ, rank, zero);
        let sixteen = l.s.m.i32(16);
        let high = l.s.m.bin(e, Bin::Shl, count, sixteen);
        let take = l.s.m.select(e, full, kw, high);
        let add = l.s.m.select(e, first, take, zero);
        let ptr = l.s.m.element(e, lds, k);
        let old = l.s.m.atomic(e, Rmw::Add, ptr, add);
        let found = l.s.op(e, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[old]);
        let low_mask = l.s.m.i32(0xffff);
        let low = l.s.m.bin(e, Bin::And, found, low_mask);
        let past = l.s.m.bin(e, Bin::LShr, found, sixteen);
        let blocks = l.s.m.i32(group / w * w);
        let tail = l.s.m.bin(e, Bin::Add, blocks, past);
        l.wave_rank = Some(rank);
        l.s.m.select(e, full, low, tail)
    } else {
        let lane = l.s.op(e, "waveGetLaneIndex", Attr::ReadOnly, i32t, 111, &[]);
        let first = l.s.m.cmp(e, pred::EQ, lane, zero);
        let k32 = l.s.m.i32(32);
        let add = l.s.m.select(e, first, k32, zero);
        let ptr = l.s.m.element(e, lds, k);
        let old = l.s.m.atomic(e, Rmw::Add, ptr, add);
        l.s.op(e, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[old])
    };
    l.s.flags |= flags::WAVE_OPS;
    l.wave_base = Some(base);
    Some(base)
}

/// This thread's console thread id: the base plus its place in the wave.
pub(super) fn add_thread(l: &mut Lower<'_>, base: V) -> V {
    let e = l.s.entry;
    if l.ticket.is_some() {
        let rank = l.wave_rank.expect("made with the base");
        return l.s.m.bin(e, Bin::Add, base, rank);
    }
    let lane = l.s.op(e, "waveGetLaneIndex", Attr::ReadOnly, l.s.t.i32, 111, &[]);
    l.s.m.bin(e, Bin::Add, base, lane)
}
