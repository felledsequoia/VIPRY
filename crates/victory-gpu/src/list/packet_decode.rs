//! The title's inline command packets, decoded (`VICTORY_LAYER_PACKETS`, `docs/rhi-replacement-plan.md` step 4).
//!
//! The title's recording code writes packets at a list's put pointer while the pointer is below a limit, and
//! calls the list's method otherwise. Reverse engineered from `title.exe` (`0x32520`, `0x32130`, `0x248C2A0`,
//! `0x248C6B0`, `0x248CE00`, `0x274750`, `0xBFA70`, `0x56B17`, `0x13E3F0`; no other code compares the put
//! pointer with the limits at list `+0x28` / `+0x30`). All dwords are little endian. Headers:
//!
//! | Packet | Bytes | Header | Payload |
//! |---|---|---|---|
//! | `Draw` | 20 | `0x4003C300` full, `0x4003E600` light | instances, vertices, first vertex, 0 |
//! | `DrawIndexed` | 24 | `0x4004C200` full, `0x4004E700` light | instances, first index, indices, base vertex, 0 |
//! | `Dispatch` | 16 | `0x4002C400`, `0x4002E800`, `0x4002EC00` | x, y, z |
//! | topology | 8 | `0xC000B600` | one byte, `TOPOLOGY_BYTES[title topology]` |
//! | stencil reference | 8 | `0xC000B800` | the value |
//! | index buffer | 12 | `0x4001B700 \| DXGI format` (`0x2A`, `0x39`) | 64-bit address (no size) |
//! | vertex buffers | 4 + 16 n | `0x3FFFC600 + (n << 17)` | per slot a qword: address + (stride << 48) |
//! | pipeline | 28 | ours: [`PIPELINE_MAGIC`] | the pipeline object's bytes `+0x10..+0x2C` (ours, below) |
//! | root arguments | see below | ours: [`root_header`] plus what the title adds | |
//!
//! The root argument headers come from tables in the list object that the console runtime fills at
//! SetRootSignature; ours are filled by [`crate::list`]'s root signature methods: `0x4E000000 | compute << 11 |
//! kind << 12 | index`, `kind` the root parameter type (0 table, 1 constants, 2 CBV, 3 SRV, 4 UAV). The title
//! adds only bits 8-10 (`0x100`, `0x200`, `0x300`, `0x400`, `0x500`) and bits 16-21 (`(n - 1) << 16` for n
//! constants), so those are ignored here. A table is the header and a 32-bit address (8 bytes); constants the
//! header and n dwords; a view the header and a 64-bit address (12 bytes).
//!
//! The pipeline packet is a raw copy of 28 bytes of the pipeline object the title passes to SetPipelineState:
//! our pipeline objects hold [`pipeline_packet`] there. Everything that is not exactly one of these is an
//! error; nothing is guessed.

/// First dword of a pipeline packet, then: 0, the object's address (low, high), the low half inverted, 0, 0.
pub(crate) const PIPELINE_MAGIC: u32 = 0x4F50_5350;

/// The pipeline object bytes `+0x10..+0x2C` that stand for `object` in a packet.
pub(crate) fn pipeline_packet(object: u64) -> [u32; 7] {
    let (lo, hi) = (object as u32, (object >> 32) as u32);
    [PIPELINE_MAGIC, 0, lo, hi, !lo, 0, 0]
}

/// The header of root argument `index` of root parameter type `kind` in the compute or graphics table.
pub(crate) const fn root_header(compute: bool, kind: u8, index: u8) -> u32 {
    0x4E00_0000 | (compute as u32) << 11 | (kind as u32 & 7) << 12 | index as u32
}

/// `TOPOLOGY_BYTES` of the title (`0x1461ECF30`, one byte per title topology): what the title writes for the
/// topology it passes (types 6 and 0x13 are passed as 4). Entry 0 is also what the unused types give, so it
/// names no topology.
pub(crate) const TOPOLOGY_BYTES: [u8; 32] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x06, 0x05, 0x00, 0x00, 0x00, 0x0a, 0x0b, 0x0c, 0x0d, 0x00, 0x00, 0x10, 0x11,
    0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x00, 0x00, 0x00,
];

/// The title topology a packet's byte stands for: the one type that makes it. `None` where several do (0, 9)
/// or none does.
pub(crate) fn topology_of(byte: u8) -> Option<u32> {
    // The title passes types 6 and 0x13 as 4, so their entries are never written. Entries above the table's 32
    // (the title's table has 256) give 0 or 9, which is why those two bytes name nothing.
    let mut found = None;
    for (topology, &b) in TOPOLOGY_BYTES.iter().enumerate() {
        if b == byte && b != 0 && topology != 6 && topology != 0x13 {
            if found.is_some() {
                return None;
            }
            found = Some(topology as u32);
        }
    }
    found
}

/// One decoded packet. Addresses are the title's, 64-bit except a table's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Packet {
    Draw { vertices: u32, instances: u32, first: u32, first_instance: u32 },
    DrawIndexed { indices: u32, instances: u32, first: u32, base: i32, first_instance: u32 },
    Dispatch { x: u32, y: u32, z: u32 },
    Topology(u32),
    StencilRef(u32),
    /// DXGI format and address.
    IndexBuffer { format: u32, address: u64 },
    /// Slots from 0: address and stride.
    VertexBuffers(Vec<(u64, u32)>),
    /// The pipeline object's address.
    Pipeline(u64),
    /// A descriptor table: the low 32 bits of its address.
    Table { compute: bool, index: u8, low: u32 },
    Constants { compute: bool, index: u8, values: Vec<u32> },
    /// A root CBV, SRV or UAV.
    View { compute: bool, index: u8, address: u64 },
}

/// Why a stream is not decodable: the byte offset of the packet, and what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Error {
    pub(crate) offset: usize,
    pub(crate) what: &'static str,
    pub(crate) header: u32,
}

fn dword(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn qword(bytes: &[u8], at: usize) -> u64 {
    u64::from(dword(bytes, at)) | u64::from(dword(bytes, at + 4)) << 32
}

/// Decodes `bytes`, all the packets written since the last drain, in order. On an error, the packets before it
/// are returned too: they are good, and the rest of the stream is lost with the position.
pub(crate) fn decode(bytes: &[u8]) -> (Vec<Packet>, Option<Error>) {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match one(&bytes[at..]) {
            Ok((packet, used)) => {
                out.push(packet);
                at += used;
            }
            Err((what, header)) => return (out, Some(Error { offset: at, what, header })),
        }
    }
    (out, None)
}

type Parsed = Result<(Packet, usize), (&'static str, u32)>;

fn one(b: &[u8]) -> Parsed {
    if b.len() < 4 {
        return Err(("a packet cut short", 0));
    }
    let h = dword(b, 0);
    let need = |n: usize, packet: Packet| -> Parsed {
        if b.len() < n {
            Err(("a packet cut short", h))
        } else {
            Ok((packet, n))
        }
    };
    match h {
        0x4003_C300 | 0x4003_E600 if b.len() >= 20 => {
            if dword(b, 16) != 0 {
                return Err(("a draw with a first instance", h));
            }
            need(20, Packet::Draw { instances: dword(b, 4), vertices: dword(b, 8), first: dword(b, 12), first_instance: 0 })
        }
        0x4004_C200 | 0x4004_E700 if b.len() >= 24 => {
            if dword(b, 20) != 0 {
                return Err(("an indexed draw with a first instance", h));
            }
            need(
                24,
                Packet::DrawIndexed {
                    instances: dword(b, 4),
                    first: dword(b, 8),
                    indices: dword(b, 12),
                    base: dword(b, 16) as i32,
                    first_instance: 0,
                },
            )
        }
        0x4002_C400 | 0x4002_E800 | 0x4002_EC00 if b.len() >= 16 => {
            need(16, Packet::Dispatch { x: dword(b, 4), y: dword(b, 8), z: dword(b, 12) })
        }
        0x4003_C300 | 0x4003_E600 | 0x4004_C200 | 0x4004_E700 | 0x4002_C400 | 0x4002_E800 | 0x4002_EC00 => {
            Err(("a packet cut short", h))
        }
        0xC000_B600 if b.len() >= 8 => {
            let byte = dword(b, 4);
            let topology = u8::try_from(byte).ok().and_then(topology_of);
            match topology {
                Some(t) => need(8, Packet::Topology(t)),
                None => Err(("a topology byte no single title topology gives", h)),
            }
        }
        0xC000_B800 if b.len() >= 8 => need(8, Packet::StencilRef(dword(b, 4))),
        0xC000_B600 | 0xC000_B800 => Err(("a packet cut short", h)),
        _ if h & !0xff == 0x4001_B700 => {
            let format = h & 0xff;
            if format != 0x2A && format != 0x39 {
                return Err(("an index buffer of another format", h));
            }
            if b.len() < 12 {
                return Err(("a packet cut short", h));
            }
            need(12, Packet::IndexBuffer { format, address: qword(b, 4) })
        }
        _ if h >> 30 == 1 && h & 0xffff == 0xc600 => {
            let payload = (h >> 16 & 0x3fff) as usize + 1;
            if payload % 2 != 0 || payload / 2 > 32 || payload == 0 {
                return Err(("vertex buffers with an odd payload", h));
            }
            let n = payload / 2;
            if b.len() < 4 + 8 * n {
                return Err(("a packet cut short", h));
            }
            let slots = (0..n)
                .map(|i| {
                    let q = qword(b, 4 + 8 * i);
                    (q & 0xffff_ffff_ffff, (q >> 48) as u32)
                })
                .collect();
            need(4 + 8 * n, Packet::VertexBuffers(slots))
        }
        PIPELINE_MAGIC => {
            if b.len() < 28 {
                return Err(("a packet cut short", h));
            }
            let (lo, hi) = (dword(b, 8), dword(b, 12));
            if dword(b, 4) != 0 || dword(b, 16) != !lo || dword(b, 20) != 0 || dword(b, 24) != 0 {
                return Err(("a pipeline packet that is not ours", h));
            }
            need(28, Packet::Pipeline(u64::from(lo) | u64::from(hi) << 32))
        }
        _ if h >> 24 == 0x4E => {
            let (compute, kind, index) = (h >> 11 & 1 != 0, (h >> 12 & 7) as u8, h as u8);
            let n = (h >> 16 & 0xff) as usize + 1;
            match kind {
                0 => {
                    if h >> 16 & 0xff != 0 {
                        return Err(("a table with a constant count", h));
                    }
                    if b.len() < 8 {
                        return Err(("a packet cut short", h));
                    }
                    need(8, Packet::Table { compute, index, low: dword(b, 4) })
                }
                1 => {
                    if b.len() < 4 + 4 * n {
                        return Err(("a packet cut short", h));
                    }
                    let values = (0..n).map(|i| dword(b, 4 + 4 * i)).collect();
                    need(4 + 4 * n, Packet::Constants { compute, index, values })
                }
                2..=4 => {
                    if h >> 16 & 0xff != 0 {
                        return Err(("a view with a constant count", h));
                    }
                    if b.len() < 12 {
                        return Err(("a packet cut short", h));
                    }
                    need(12, Packet::View { compute, index, address: qword(b, 4) })
                }
                _ => Err(("a root argument of an unknown kind", h)),
            }
        }
        _ => Err(("a header no writer of the title makes", h)),
    }
}

/// The parameter types (0 table, 1 constants, 2 CBV, 3 SRV, 4 UAV) of a serialized root signature, in order;
/// `None` if the blob is not a version 1.0 or 1.1 description or is cut short.
pub(crate) fn root_parameter_kinds(blob: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(blob.get(at..at + 4)?.try_into().ok()?)) };
    let (version, count, offset) = (word(0)?, word(4)? as usize, word(8)? as usize);
    if version != 1 && version != 2 || count > 128 {
        return None;
    }
    (0..count)
        .map(|i| {
            let kind = word(offset.checked_add(i.checked_mul(12)?)?)?;
            u8::try_from(kind).ok().filter(|&k| k <= 4)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dw(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn draws_decode_in_both_header_variants() {
        for h in [0x4004_C200, 0x4004_E700] {
            let (p, e) = decode(&dw(&[h, 2, 3, 600, 0xffff_fffe, 0]));
            assert_eq!(e, None);
            assert_eq!(p, [Packet::DrawIndexed { instances: 2, first: 3, indices: 600, base: -2, first_instance: 0 }]);
        }
        for h in [0x4003_C300, 0x4003_E600] {
            let (p, e) = decode(&dw(&[h, 5, 36, 7, 0]));
            assert_eq!(e, None);
            assert_eq!(p, [Packet::Draw { instances: 5, vertices: 36, first: 7, first_instance: 0 }]);
        }
        for h in [0x4002_C400, 0x4002_E800, 0x4002_EC00] {
            assert_eq!(decode(&dw(&[h, 8, 4, 1])).0, [Packet::Dispatch { x: 8, y: 4, z: 1 }]);
        }
    }

    #[test]
    fn state_packets_decode_as_the_title_writes_them() {
        let mut s = dw(&[0xC000_B600, TOPOLOGY_BYTES[4].into()]);
        s.extend(dw(&[0xC000_B800, 0x80]));
        s.extend(dw(&[0x4001_B700 | 0x39, 0x1122_3344, 0x0000_5566]));
        // Two vertex buffers: header 0x3FFFC600 + (2 << 17), address + (stride << 48).
        let a = 0x0000_1234_5678_9000u64 | 24u64 << 48;
        let b = 0x0000_0000_0010_0000u64 | 12u64 << 48;
        s.extend(dw(&[0x3fff_c600u32.wrapping_add(2 << 17), a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32]));
        let (p, e) = decode(&s);
        assert_eq!(e, None);
        assert_eq!(
            p,
            [
                Packet::Topology(4),
                Packet::StencilRef(0x80),
                Packet::IndexBuffer { format: 0x39, address: 0x0000_5566_1122_3344 },
                Packet::VertexBuffers(vec![(0x0000_1234_5678_9000, 24), (0x10_0000, 12)]),
            ]
        );
        // One buffer: 0x3FFFC600 + (1 << 17) = 0x4001C600.
        assert_eq!(0x3fff_c600u32 + (1 << 17), 0x4001_c600);
    }

    #[test]
    fn the_title_topologies_that_name_one_byte_decode() {
        // The title passes 6 and 0x13 as 4.
        for t in [1u32, 2, 3, 4, 5, 0x0a, 0x0b, 0x0c, 0x0d, 0x10, 0x11, 0x12, 0x14, 0x1c] {
            assert_eq!(topology_of(TOPOLOGY_BYTES[t as usize]), Some(t), "topology {t}");
        }
        assert_eq!(topology_of(0), None);
        assert_eq!(topology_of(9), None);
        assert_eq!(topology_of(0x55), None);
    }

    #[test]
    fn root_arguments_ignore_the_bits_the_title_adds() {
        let table = root_header(true, 0, 3);
        let constants = root_header(false, 1, 5);
        let view = root_header(false, 3, 7);
        let mut s = dw(&[table, 0xdead_beef]);
        // Three constants: (n - 1) << 16, and the graphics flush's 0x300 (n other than 1, 2, 4).
        s.extend(dw(&[constants + 0x300 + (2 << 16), 1, 2, 3]));
        // A view with the graphics flush's + 0x500.
        s.extend(dw(&[view + 0x500, 0x10, 0x20]));
        // A table with 0x400 added.
        s.extend(dw(&[root_header(false, 0, 1) + 0x400, 0x4000]));
        let (p, e) = decode(&s);
        assert_eq!(e, None);
        assert_eq!(
            p,
            [
                Packet::Table { compute: true, index: 3, low: 0xdead_beef },
                Packet::Constants { compute: false, index: 5, values: vec![1, 2, 3] },
                Packet::View { compute: false, index: 7, address: 0x20_0000_0010 },
                Packet::Table { compute: false, index: 1, low: 0x4000 },
            ]
        );
    }

    #[test]
    fn a_pipeline_packet_is_ours_or_an_error() {
        let words = pipeline_packet(0x0000_7ff6_1234_5670);
        assert_eq!(decode(&dw(&words)).0, [Packet::Pipeline(0x0000_7ff6_1234_5670)]);
        let mut bad = words;
        bad[4] ^= 1;
        let (p, e) = decode(&dw(&bad));
        assert!(p.is_empty());
        assert_eq!(e.unwrap().what, "a pipeline packet that is not ours");
    }

    #[test]
    fn nothing_is_guessed() {
        // Unknown header, cut-short packets, a packet the title never writes.
        for s in [
            dw(&[0x1234_5678]),
            dw(&[0x4004_C200, 1, 2]),
            dw(&[0x4001_B700 | 0x28, 0, 0]),
            dw(&[0xC000_B600, 0]),
            dw(&[root_header(false, 5, 0), 0]),
            dw(&[root_header(false, 1, 0) | 2 << 16, 1, 2]),
            vec![1, 2],
        ] {
            let (p, e) = decode(&s);
            assert!(p.is_empty() && e.is_some(), "{s:x?}");
        }
        // The packets before a bad one are kept, with the offset of the bad one.
        let mut s = dw(&[0xC000_B800, 7]);
        s.extend(dw(&[0xFFFF_FFFF]));
        let (p, e) = decode(&s);
        assert_eq!(p, [Packet::StencilRef(7)]);
        assert_eq!(e.unwrap().offset, 8);
    }

    #[test]
    fn root_signature_parameter_kinds_come_from_the_blob() {
        // Version 1.0 header (24 bytes), three parameters of 12 bytes: table, constants, SRV.
        let mut blob = dw(&[1, 3, 24, 0, 60, 0]);
        for kind in [0u32, 1, 3] {
            blob.extend(dw(&[kind, 0, 0]));
        }
        assert_eq!(root_parameter_kinds(&blob), Some(vec![0, 1, 3]));
        assert_eq!(root_parameter_kinds(&blob[..40]), None);
        assert_eq!(root_parameter_kinds(&dw(&[7, 0, 24, 0, 24, 0])), None);
        assert_eq!(root_parameter_kinds(&[1, 2, 3, 4]), None);
        let mut other = blob.clone();
        other[24] = 9;
        assert_eq!(root_parameter_kinds(&other), None);
    }

    #[test]
    fn the_title_never_makes_our_headers_from_its_own_additions() {
        // Whatever the title adds (bits 8-10, 16-21) leaves kind, compute flag and index as they were.
        for add in [0x100u32, 0x200, 0x300, 0x400, 0x500, 0x3f_0000, 0x3f_0500] {
            let h = root_header(true, 4, 200) + add;
            assert_eq!(h & 0xff, 200);
            assert_eq!(h >> 12 & 7, 4);
            assert_eq!(h >> 11 & 1, 1);
            assert_eq!(h >> 24, 0x4E);
        }
    }
}
