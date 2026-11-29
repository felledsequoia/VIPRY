//! Pure tables and arithmetic of the title's texture usage model that the tracker model (`tracker_model`) uses: the usage
//! maps (sync and access bits by usage id, read off the title's jump tables), the range packing the title does for a
//! texture, and the size of a texture's state record. Ported from cyberclanker/victory-rhi (GPL-3.0), `batch2.rs`.

/// `USAGE_SYNC` by usage id 1..33 and `[dl set][r8d set]`: the sync bits (read off the title's jump table).
const SYNC: [[u32; 4]; 33] = [
    [0x1000, 0x1000, 0x1000, 0x1000], // usage 1
    [0x80, 0x80, 0x88, 0x88],         // usage 2
    [0x1, 0x1, 0x1, 0x1],             // usage 3
    [0x1, 0x1, 0x1, 0x1],             // usage 4
    [0x1000, 0x1000, 0x1000, 0x1000], // usage 5
    [0x800, 0x800, 0x800, 0x800],     // usage 6
    [0x1000, 0x1000, 0x1000, 0x1000], // usage 7
    [0x4, 0x4, 0x4, 0x4],             // usage 8
    [0x8, 0x8, 0x8, 0x8],             // usage 9
    [0x1004, 0x1004, 0x1004, 0x1004], // usage 10
    [0x1000, 0x1000, 0x1000, 0x1000], // usage 11
    [0x1, 0x1, 0x1, 0x1],             // usage 12
    [0x1, 0x1, 0x1, 0x1],             // usage 13
    [0x40, 0x40, 0x40, 0x40],         // usage 14
    [0x20, 0x20, 0x20, 0x20],         // usage 15
    [0x20, 0x20, 0x20, 0x20],         // usage 16
    [0x20, 0x20, 0x20, 0x20],         // usage 17
    [0x20, 0x20, 0x20, 0x20],         // usage 18
    [0x1020, 0x1020, 0x1020, 0x1020], // usage 19
    [0x1000, 0x20, 0x1000, 0x20],     // usage 20
    [0x20, 0x1000, 0x20, 0x1000],     // usage 21
    [0x0, 0x0, 0x0, 0x0],             // usage 22
    [0x10, 0x10, 0x10, 0x10],         // usage 23
    [0x200, 0x200, 0x200, 0x200],     // usage 24
    [0x200, 0x200, 0x200, 0x200],     // usage 25
    [0x200, 0x200, 0x200, 0x200],     // usage 26
    [0x200, 0x200, 0x200, 0x200],     // usage 27
    [0x0, 0x0, 0x0, 0x0],             // usage 28
    [0x40, 0x40, 0x40, 0x40],         // usage 29
    [0x20, 0x20, 0x20, 0x20],         // usage 30
    [0x1, 0x1, 0x1, 0x1],             // usage 31
    [0x400, 0x400, 0x400, 0x400],     // usage 32
    [0x400, 0x400, 0x400, 0x400],     // usage 33
];
/// `USAGE_ACCESS` by usage id 1..33 and `[edx set]` (columns 0 and 2): the access bits.
const ACCESS: [[u32; 4]; 33] = [
    [0x80, 0x80, 0x80, 0x80],                         // usage 1
    [0x80, 0x80, 0x80, 0x80],                         // usage 2
    [0x0, 0x0, 0x0, 0x0],                             // usage 3
    [0x0, 0x0, 0x0, 0x0],                             // usage 4
    [0x10, 0x10, 0x10, 0x10],                         // usage 5
    [0x200, 0x200, 0x200, 0x200],                     // usage 6
    [0x2, 0x2, 0x2, 0x2],                             // usage 7
    [0x4, 0x4, 0x4, 0x4],                             // usage 8
    [0x1, 0x1, 0x1, 0x1],                             // usage 9
    [0x84, 0x84, 0x84, 0x84],                         // usage 10
    [0x81, 0x81, 0x81, 0x81],                         // usage 11
    [0x0, 0x0, 0x0, 0x0],                             // usage 12
    [0x0, 0x0, 0x0, 0x0],                             // usage 13
    [0x8, 0x8, 0x8, 0x8],                             // usage 14
    [0x20, 0x20, 0x20, 0x20],                         // usage 15
    [0x40, 0x40, 0x40, 0x40],                         // usage 16
    [0x40, 0x40, 0x20, 0x20],                         // usage 17
    [0x20, 0x20, 0x40, 0x40],                         // usage 18
    [0xC0, 0xC0, 0xC0, 0xC0],                         // usage 19
    [0xC0, 0xC0, 0x20, 0x20],                         // usage 20
    [0x20, 0x20, 0xC0, 0xC0],                         // usage 21
    [0x80000000, 0x80000000, 0x80000000, 0x80000000], // usage 22
    [0x10000, 0x10000, 0x10000, 0x10000],             // usage 23
    [0x800, 0x800, 0x800, 0x800],                     // usage 24
    [0x400, 0x400, 0x400, 0x400],                     // usage 25
    [0x800, 0x800, 0x800, 0x800],                     // usage 26
    [0x400, 0x400, 0x400, 0x400],                     // usage 27
    [0x80000000, 0x80000000, 0x80000000, 0x80000000], // usage 28
    [0x8, 0x8, 0x8, 0x8],                             // usage 29
    [0x20, 0x20, 0x20, 0x20],                         // usage 30
    [0x0, 0x0, 0x0, 0x0],                             // usage 31
    [0x2000, 0x2000, 0x2000, 0x2000],                 // usage 32
    [0x1000, 0x1000, 0x1000, 0x1000],                 // usage 33
];

/// `USAGE_SYNC`: the sync bits of usage `usage` (1..33; anything else 1).
pub fn usage_sync(usage: u16, dl: bool, r8: bool) -> u32 {
    match usize::from(usage).checked_sub(1).filter(|&i| i < 33) {
        Some(i) => SYNC[i][(usize::from(dl) << 1) | usize::from(r8)],
        None => 1,
    }
}

/// `USAGE_ACCESS`: the access bits of usage `usage` (1..33; anything else 0).
pub fn usage_access(usage: u16, edx_set: bool) -> u32 {
    match usize::from(usage).checked_sub(1).filter(|&i| i < 33) {
        Some(i) => ACCESS[i][usize::from(edx_set) << 1],
        None => 0,
    }
}

/// The texture fields `RANGE_PACK` reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RangeTex {
    pub array: u16, // +0x3C
    pub dim: u8,    // +0x3E
    pub format: u8, // +0x3F
    pub levels: u8, // +0x42
}

/// `RANGE_PACK`: the output range for the input range `inp` (6 bytes: dword, word) of a texture.
pub fn range_pack(inp: [u8; 6], t: &RangeTex) -> [u8; 6] {
    if u16::from_le_bytes([inp[4], inp[5]]) <= 0xEFFF {
        return inp;
    }
    let fmt = u32::from(t.format);
    // formats 0x14, 0x28, 0x37 (the mask) and 0x76 take the second branch of the flag computation
    let special = (fmt <= 0x37 && (0x0080_0100_0010_0000u64 >> fmt) & 1 == 1) || fmt == 0x76;
    let flag = if special {
        if fmt != 0x14 {
            u32::from(fmt != 0x76) << 4
        } else {
            0
        }
    } else {
        0x10
    };
    let levels = u32::from(t.levels);
    let count = if t.dim == 3 { 1 } else { u32::from(t.array) };
    let w1 = ((count << 5 | (levels & 0xF)) | flag) ^ 0x10;
    let w2 = (count & 0xFFF) | (levels << 12);
    let mut out = [0u8; 6];
    out[2..4].copy_from_slice(&(w1 as u16).to_le_bytes());
    out[4..6].copy_from_slice(&(w2 as u16).to_le_bytes());
    out
}

/// `RANGE_SELECT`: `range_pack` when `flags & 0x1F80 == 0x980` (`flags` is the word at texture `+0x10`), else the
/// default range.
pub fn range_select(inp: [u8; 6], flags: u16, t: &RangeTex) -> [u8; 6] {
    if flags & 0x1F80 == 0x0980 {
        range_pack(inp, t)
    } else {
        DEFAULT_RANGE
    }
}

/// `RANGE_DEFAULT`: the default range.
pub const DEFAULT_RANGE: [u8; 6] = [0x00, 0x00, 0x21, 0x00, 0x01, 0x10];

/// `STATS_RING_SLOT`: the slot's address.
pub fn stats_slot(index: u32, v: u32, table: u64) -> u64 {
    let nine = v.wrapping_add(v).wrapping_mul(9);
    (u64::from(nine) << 2)
        .wrapping_add(table)
        .wrapping_add(u64::from(index) * 4)
}

/// `TRACK_RECORD_SIZE`: the state size for `count` subresources.
pub fn record_size(count: u16) -> u64 {
    let n = u32::from(count).wrapping_mul(5);
    u64::from((n.wrapping_mul(2).wrapping_add(7)) >> 3) + 0x10
}
