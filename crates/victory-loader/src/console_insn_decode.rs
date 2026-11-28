//! Decoder for instructions a console CPU has and a host CPU may lack.
//!
//! Reimplemented from the published encodings of these instructions and from
//! the behavior the exception handler needs. No code was taken from another
//! project.

/// An instruction of the console-only set at a faulting address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleOnly {
    /// `clwb m8`: write back the addressed cache line. Coherent host memory
    /// needs no writeback.
    Clwb,
    /// `clzero`: zero the 64-byte line addressed by rAX.
    Clzero,
    /// A counted sequence `clzero; add rax,40h; cmp rax,<reg>; jb -12`.
    ClzeroLoop { end_reg: u8 },
    /// `rdpru`: return the selected performance counter in edx:eax.
    Rdpru,
    Monitorx,
    Mwaitx,
    /// `rdpid r64`: place the processor number in a general register. The
    /// number follows Windows CONTEXT order: rax, rcx, rdx, ... r8..r15.
    Rdpid(u8),
    /// SSE4a `extrq`: take `len` bits starting at `idx` from the low
    /// quadword of an XMM register and zero-extend them into the destination.
    /// `src` is set for the register form, which takes both control bytes
    /// from the second register instead of from immediates.
    Extrq { dst: u8, src: Option<u8>, len: u8, idx: u8 },
    /// SSE4a `insertq`: place the low `len` bits of the source in a field at
    /// `idx` of the destination's low quadword. `reg` selects the form that
    /// reads both control bytes from the source register.
    Insertq { dst: u8, src: u8, reg: bool, len: u8, idx: u8 },
    /// The title's own trap. No emulation is offered for it.
    Ud2,
}

/// The six-bit length field of SSE4a. Zero encodes the full 64 bits.
fn bits(len: u8) -> u32 {
    let n = len & 63;
    if n == 0 { 64 } else { u32::from(n) }
}

/// Extract an SSE4a field from `v`. A field crossing bit 63 is truncated.
pub fn extrq(v: u64, len: u8, idx: u8) -> u64 {
    let shift = u32::from(idx & 63);
    let field = v.checked_shr(shift).unwrap_or(0);
    let width = bits(len);
    if width == 64 { field } else { field & ((1u64 << width) - 1) }
}

/// Insert an SSE4a field into `dst`. The bits outside the field stay as they
/// were; a field crossing bit 63 is truncated.
pub fn insertq(dst: u64, src: u64, len: u8, idx: u8) -> u64 {
    let shift = u32::from(idx & 63);
    let width = bits(len);
    let ones = if width == 64 { u64::MAX } else { (1u64 << width) - 1 };
    let placed = |v: u64| v.checked_shl(shift).unwrap_or(0);
    let mask = placed(ones);
    (dst & !mask) | (placed(src & ones) & mask)
}

/// Legacy and REX prefixes before the opcode.
struct Lead {
    /// 66 was seen.
    operand: bool,
    /// The last of F2 and F3, or zero if neither was seen.
    rep: u8,
    /// F3 was seen at least once.
    f3: bool,
    /// The REX byte directly in front of the opcode, zero if none.
    rex: u8,
    /// Index of the opcode's 0F byte.
    at: usize,
}

/// Walk the prefixes. A REX before a legacy prefix does not apply: only the
/// one next to the opcode does.
fn lead(code: &[u8]) -> Lead {
    let mut p = Lead { operand: false, rep: 0, f3: false, rex: 0, at: 0 };
    while let Some(&b) = code.get(p.at) {
        match b {
            0x66 => p.operand = true,
            0xF2 | 0xF3 => {
                p.rep = b;
                p.f3 |= b == 0xF3;
            }
            0x2E | 0x3E | 0x26 | 0x36 | 0x64 | 0x65 | 0x67 => {}
            0x40..=0x4F => {
                p.rex = b;
                p.at += 1;
                continue;
            }
            _ => break,
        }
        p.rex = 0;
        p.at += 1;
    }
    p
}

/// The ModRM's register field, extended by REX.R.
fn reg(field: u8, rex: u8) -> u8 {
    field | ((rex & 4) << 1)
}

/// The ModRM's rm field, extended by REX.B.
fn rm(field: u8, rex: u8) -> u8 {
    field | ((rex & 1) << 3)
}

/// Size of a memory operand from its ModRM byte onwards: ModRM, then SIB,
/// then displacement. Register operands have no such bytes.
fn memory_operand(bytes: &[u8], modrm: u8) -> Option<usize> {
    let mode = modrm >> 6;
    if mode == 3 {
        return Some(0);
    }
    let mut size = 1;
    let base = modrm & 7;
    let base = if base == 4 {
        size += 1;
        (*bytes.first()?) & 7
    } else {
        base
    };
    let disp = match mode {
        0 if base == 5 => 4,
        0 => 0,
        1 => 1,
        _ => 4,
    };
    (bytes.len() >= size + disp).then_some(size + disp)
}

/// Whether the bytes after a CLZERO form the counted loop this handler can
/// run in one exception.
fn counted_loop(code: &[u8], at: usize) -> bool {
    at + 12 <= code.len()
        && !code[..at].contains(&0x67)
        && code[at + 3..at + 7] == [0x48, 0x83, 0xC0, 0x40]
        && matches!(code[at + 7], 0x48 | 0x4C)
        && code[at + 8] == 0x39
        && code[at + 10..at + 12] == [0x72, 0xF4]
}

/// The console-only instruction at the start of `code`, and its byte length.
pub fn decode(code: &[u8]) -> Option<(ConsoleOnly, usize)> {
    let p = lead(code);
    let at = p.at;
    if code.get(at) != Some(&0x0F) {
        return None;
    }
    let op = *code.get(at + 1)?;
    let modrm = code.get(at + 2).copied();
    match op {
        0x01 => match modrm? {
            0xFC => {
                if counted_loop(code, at) {
                    let end = reg((code[at + 9] >> 3) & 7, code[at + 7]);
                    Some((ConsoleOnly::ClzeroLoop { end_reg: end }, at + 12))
                } else {
                    Some((ConsoleOnly::Clzero, at + 3))
                }
            }
            0xFD => Some((ConsoleOnly::Rdpru, at + 3)),
            0xFA => Some((ConsoleOnly::Monitorx, at + 3)),
            0xFB => Some((ConsoleOnly::Mwaitx, at + 3)),
            _ => None,
        },
        0x0B => Some((ConsoleOnly::Ud2, at + 2)),
        0x78 | 0x79 => {
            let m = modrm?;
            let insert = p.rep == 0xF2;
            if m >> 6 != 3 || (!insert && (p.rep != 0 || !p.operand)) {
                return None;
            }
            let dst = reg((m >> 3) & 7, p.rex);
            let source = rm(m & 7, p.rex);
            let imm = |k: usize| code.get(at + 3 + k).copied();
            match (op, insert, (m >> 3) & 7) {
                (0x78, false, 0) => Some((
                    ConsoleOnly::Extrq { dst: source, src: None, len: imm(0)?, idx: imm(1)? },
                    at + 5,
                )),
                (0x79, false, _) => Some((
                    ConsoleOnly::Extrq { dst, src: Some(source), len: 0, idx: 0 },
                    at + 3,
                )),
                (0x78, true, _) => Some((
                    ConsoleOnly::Insertq { dst, src: source, reg: false, len: imm(0)?, idx: imm(1)? },
                    at + 5,
                )),
                (0x79, true, _) => Some((
                    ConsoleOnly::Insertq { dst, src: source, reg: true, len: 0, idx: 0 },
                    at + 3,
                )),
                _ => None,
            }
        }
        0xAE => {
            let m = modrm?;
            if p.operand && (m >> 3) & 7 == 6 && m >> 6 != 3 {
                let bytes = memory_operand(code.get(at + 2..)?, m)?;
                Some((ConsoleOnly::Clwb, at + 2 + bytes))
            } else {
                None
            }
        }
        0xC7 => {
            let m = modrm?;
            if p.f3 && (m >> 3) & 7 == 7 && m >> 6 == 3 {
                Some((ConsoleOnly::Rdpid(rm(m & 7, p.rex)), at + 3))
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{ConsoleOnly as C, decode, extrq, insertq};

    #[test]
    fn sse4a_fields() {
        let v = 0x1234_5678_9ABC_DEF0;
        assert_eq!(extrq(v, 8, 16), 0xBC);
        assert_eq!(extrq(v, 0, 0), v);
        assert_eq!(extrq(1u64 << 63, 1, 63), 1);
        assert_eq!(insertq(u64::MAX, 0xAB, 8, 8), 0xFFFF_FFFF_FFFF_ABFF);
        assert_eq!(insertq(0, 0x1FF, 4, 60), 0xF000_0000_0000_0000);
        assert_eq!(insertq(0x1111, 0xDEAD_BEEF_0000_0000, 0, 0), 0xDEAD_BEEF_0000_0000);
        for (v, len, idx) in [(0x0123_4567_89AB_CDEFu64, 12u8, 20u8), (u64::MAX, 63, 1), (0x55, 3, 0)] {
            assert_eq!(extrq(insertq(0, v, len, idx), len, idx), extrq(v, len, 0));
        }
    }

    #[test]
    fn zero_and_wait_instructions() {
        assert_eq!(decode(&[0x0F, 0x01, 0xFC]), Some((C::Clzero, 3)));
        assert_eq!(decode(&[0x0F, 0x01, 0xFD]), Some((C::Rdpru, 3)));
        assert_eq!(decode(&[0x0F, 0x01, 0xFA]), Some((C::Monitorx, 3)));
        assert_eq!(decode(&[0x0F, 0x01, 0xFB]), Some((C::Mwaitx, 3)));
        assert_eq!(decode(&[0x0F, 0x0B]), Some((C::Ud2, 2)));
        assert_eq!(decode(&[0x67, 0x0F, 0x01, 0xFC]), Some((C::Clzero, 4)));

        let loop_r10 = [0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x4C, 0x39, 0xD0, 0x72, 0xF4];
        assert_eq!(decode(&loop_r10), Some((C::ClzeroLoop { end_reg: 10 }, 12)));
        let loop_rdx = [0x0F, 0x01, 0xFC, 0x48, 0x83, 0xC0, 0x40, 0x48, 0x39, 0xD0, 0x72, 0xF4];
        assert_eq!(decode(&loop_rdx), Some((C::ClzeroLoop { end_reg: 2 }, 12)));
        // An address-size prefix makes the loop land on the prefix, so only
        // the CLZERO itself is stepped.
        let mut prefixed = [0x67; 13];
        prefixed[1..].copy_from_slice(&loop_rdx);
        assert_eq!(decode(&prefixed), Some((C::Clzero, 4)));
    }

    #[test]
    fn cache_lines_and_processor_number() {
        assert_eq!(decode(&[0x66, 0x0F, 0xAE, 0x30]), Some((C::Clwb, 4)));
        assert_eq!(decode(&[0x66, 0x0F, 0xAE, 0x71, 0x40]), Some((C::Clwb, 5)));
        assert_eq!(decode(&[0x66, 0x0F, 0xAE, 0x74, 0x24, 0x08]), Some((C::Clwb, 6)));
        assert_eq!(decode(&[0x66, 0x0F, 0xAE, 0x35, 1, 2, 3, 4]), Some((C::Clwb, 8)));
        assert_eq!(decode(&[0x66, 0x41, 0x0F, 0xAE, 0x30]), Some((C::Clwb, 5)));
        assert_eq!(decode(&[0xF3, 0x0F, 0xC7, 0xF8]), Some((C::Rdpid(0), 4)));
        assert_eq!(decode(&[0xF3, 0x41, 0x0F, 0xC7, 0xF9]), Some((C::Rdpid(9), 5)));
        assert_eq!(decode(&[0x66, 0x0F, 0xAE, 0x38]), None);
        assert_eq!(decode(&[0x0F, 0xAE, 0x30]), None);
        assert_eq!(decode(&[0x66, 0x0F, 0xAE, 0x74, 0x24]), None);
    }

    #[test]
    fn sse4a_encodings() {
        assert_eq!(
            decode(&[0xF2, 0x0F, 0x78, 0xC1, 0x08, 0x10]),
            Some((C::Insertq { dst: 0, src: 1, reg: false, len: 8, idx: 16 }, 6))
        );
        assert_eq!(
            decode(&[0xF2, 0x45, 0x0F, 0x79, 0xC1]),
            Some((C::Insertq { dst: 8, src: 9, reg: true, len: 0, idx: 0 }, 5))
        );
        assert_eq!(
            decode(&[0x66, 0x0F, 0x78, 0xC2, 0x04, 0x08]),
            Some((C::Extrq { dst: 2, src: None, len: 4, idx: 8 }, 6))
        );
        assert_eq!(
            decode(&[0x66, 0x0F, 0x79, 0xCA]),
            Some((C::Extrq { dst: 1, src: Some(2), len: 0, idx: 0 }, 4))
        );
        assert_eq!(decode(&[0xF2, 0x0F, 0x78, 0xC1, 0x08]), None, "an immediate missing");
        assert_eq!(decode(&[0x0F, 0x78, 0xC1, 0x08, 0x10]), None, "VMREAD is not SSE4a");
    }

    #[test]
    fn prefix_order_matters() {
        let insert = Some((C::Insertq { dst: 0, src: 1, reg: false, len: 16, idx: 16 }, 7));
        for code in [
            [0x66, 0xF2, 0x0F, 0x78, 0xC1, 0x10, 0x10],
            [0xF2, 0x66, 0x0F, 0x78, 0xC1, 0x10, 0x10],
            [0xF3, 0xF2, 0x0F, 0x78, 0xC1, 0x10, 0x10],
            [0x67, 0xF2, 0x0F, 0x78, 0xC1, 0x10, 0x10],
            [0x41, 0xF2, 0x0F, 0x78, 0xC1, 0x10, 0x10],
        ] {
            assert_eq!(decode(&code), insert, "{code:02x?}");
        }
        for code in [
            [0xF2, 0xF3, 0x0F, 0x78, 0xC1, 0x10, 0x10],
            [0xF3, 0x66, 0x0F, 0x78, 0xC1, 0x10, 0x10],
            [0x66, 0xF3, 0x0F, 0x78, 0xC0, 0x10, 0x10],
        ] {
            assert_eq!(decode(&code), None, "#UD on the CPU: {code:02x?}");
        }
        assert_eq!(decode(&[0x48, 0x8B, 0x01]), None, "a plain mov");
        assert_eq!(decode(&[0x0F]), None, "truncated opcode");
    }
}
