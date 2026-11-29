//! Which console compute programs only clear or only copy (rhi plan step 5,
//! `docs/passes.md`). Read from the GFX10 code, by its SP3 text
//! ([`crate::gfx10::Instruction::text`]); a program is named only when the
//! text proves it, so anything unusual (a branch, a bounds test, any
//! arithmetic on the data, an atomic, LDS) is `None`.
//!
//! * [`PassKind::ZeroClear`]: every store writes registers that only a
//!   `v_mov_b32 vN, 0` ever wrote. No loads other than the scalar load of
//!   the descriptors, no branches, no exec masks. The program writes zero to
//!   the elements `group * threads + thread` of each of its stored views, and
//!   to nothing else.
//! * [`PassKind::Copy`]: every store writes registers that a load put there
//!   (directly or by `v_mov_b32` from them), with the load's own address
//!   registers, left untouched after the first memory access. What this does
//!   *not* prove: that the source and destination views have the same format
//!   (a typed load converts, a typed store converts back), which only the
//!   views at a dispatch show.

use crate::gfx10;

/// What a program does, as far as its code proves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassKind {
    /// Writes zero, only that.
    ZeroClear { stores: u8 },
    /// Writes what it read at the same coordinate, only that.
    Copy { pairs: u8 },
}

/// The kind of the program whose GFX10 code is `code`.
pub fn classify_code(code: &[u8], wave64: bool) -> Option<PassKind> {
    let insts = gfx10::decode(code).ok()?;
    let text: Vec<String> = insts.iter().map(|i| i.text(wave64)).collect();
    classify(&text)
}

/// Register numbers of a VGPR operand, `v3` or `v[4:7]`.
fn vgprs(op: &str) -> Option<std::ops::RangeInclusive<u16>> {
    let op = op.trim_end_matches(',');
    let rest = op.strip_prefix('v')?;
    if let Some(inner) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let (a, b) = inner.split_once(':')?;
        Some(a.parse().ok()?..=b.parse().ok()?)
    } else {
        let n = rest.parse().ok()?;
        Some(n..=n)
    }
}

fn is_store(name: &str) -> bool {
    name.starts_with("buffer_store") || name == "image_store"
}

fn is_load(name: &str) -> bool {
    name.starts_with("buffer_load") || name == "image_load"
}

/// Instructions that move no data a clear or copy cares about.
fn is_plain(name: &str) -> bool {
    matches!(
        name,
        "v_nop" | "s_nop" | "s_inst_prefetch" | "s_mov_b32" | "s_waitcnt" | "s_waitcnt_vscnt" | "s_endpgm"
    ) || name.starts_with("s_load_dword")
}

/// Address arithmetic: writes a VGPR, which must then not be data.
fn is_address_math(name: &str) -> bool {
    matches!(name, "v_lshl_add_u32" | "v_lshlrev_b32" | "v_add_nc_u32")
}

/// The kind of a program given as the SP3 text of its instructions.
pub fn classify(text: &[String]) -> Option<PassKind> {
    // Registers that hold zero / a loaded value; and the address operand of
    // the load that put each there (copies only).
    let mut zero = [false; 256];
    let mut loaded: [Option<String>; 256] = std::array::from_fn(|_| None);
    let mut address_regs: Vec<u16> = Vec::new();
    let mut touched_memory = false;
    let (mut stores, mut pairs, mut loads) = (0u8, 0u8, 0u8);
    let mut copy_ok = true;
    let mut clear_ok = true;
    for line in text {
        let (name, ops) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        let args: Vec<&str> = ops.split_whitespace().collect();
        if is_plain(name) {
            continue;
        }
        if name == "v_mov_b32" && args.len() == 2 {
            let dst = vgprs(args[0])?;
            if dst.clone().count() != 1 || *dst.start() > 255 {
                return None;
            }
            let d = usize::from(*dst.start());
            if touched_memory && address_regs.contains(dst.start()) {
                return None;
            }
            let src = args[1];
            zero[d] = src == "0";
            loaded[d] = None;
            if let Some(from) = vgprs(src).filter(|r| r.start() == r.end()) {
                // A copy of a register: it carries what that one carries.
                let f = usize::from(*from.start());
                if f > 255 {
                    return None;
                }
                zero[d] = zero[f];
                loaded[d] = loaded[f].clone();
            }
            continue;
        }
        if is_address_math(name) {
            let dst = vgprs(args.first()?)?;
            if touched_memory && dst.clone().any(|r| address_regs.contains(&r)) {
                return None;
            }
            for r in dst {
                if r > 255 {
                    return None;
                }
                zero[usize::from(r)] = false;
                loaded[usize::from(r)] = None;
            }
            continue;
        }
        if is_load(name) {
            // `buffer_load_x v0, v4, s[0:3], 0 idxen` / `image_load v0, v[4:5], s[8:15] ...`
            let dst = vgprs(args.first()?)?;
            let addr = *args.get(1)?;
            let key = format!("{name} {addr} {}", args.get(2)?);
            touched_memory = true;
            loads = loads.checked_add(1)?;
            clear_ok = false;
            if let Some(a) = vgprs(addr) {
                address_regs.extend(a);
            }
            for r in dst {
                if r > 255 {
                    return None;
                }
                zero[usize::from(r)] = false;
                loaded[usize::from(r)] = Some(key.clone());
            }
            continue;
        }
        if is_store(name) {
            let data = vgprs(args.first()?)?;
            let addr = *args.get(1)?;
            touched_memory = true;
            stores = stores.checked_add(1)?;
            if let Some(a) = vgprs(addr) {
                address_regs.extend(a);
            }
            if !data.clone().all(|r| r <= 255 && zero[usize::from(r)]) {
                clear_ok = false;
            }
            // A copy: every register of the data came from a load with this
            // store's own address register.
            let from_load = data.clone().all(|r| {
                r <= 255
                    && loaded[usize::from(r)]
                        .as_deref()
                        .is_some_and(|k| k.split(' ').nth(1) == Some(addr))
            });
            if from_load {
                pairs = pairs.checked_add(1)?;
            } else {
                copy_ok = false;
            }
            continue;
        }
        // Anything else: not proven.
        return None;
    }
    if stores == 0 {
        return None;
    }
    if clear_ok && loads == 0 {
        return Some(PassKind::ZeroClear { stores });
    }
    (copy_ok && pairs == stores && loads > 0).then_some(PassKind::Copy { pairs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Vec<String> {
        s.lines().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect()
    }

    #[test]
    fn zero_clear_of_a_typed_buffer() {
        let t = text(
            "v_nop
             s_inst_prefetch 0x0003
             s_mov_b32 s2, s5
             s_mov_b32 s5, 0
             v_lshl_add_u32 v4, s2, 6, v0
             s_load_dwordx4 s[4:7], s[4:5], 0x000780
             v_mov_b32 v0, 0
             v_mov_b32 v1, 0
             v_mov_b32 v2, 0
             v_mov_b32 v3, 0
             s_waitcnt lgkmcnt(0)
             buffer_store_format_xyzw v[0:3], v4, s[4:7], 0 idxen
             s_endpgm",
        );
        assert_eq!(classify(&t), Some(PassKind::ZeroClear { stores: 1 }));
    }

    #[test]
    fn a_store_of_a_register_not_zeroed_is_not_a_clear() {
        let t = text(
            "v_mov_b32 v0, 0
             v_mov_b32 v1, 0
             v_mov_b32 v2, 0
             s_waitcnt lgkmcnt(0)
             buffer_store_format_xyzw v[0:3], v4, s[4:7], 0 idxen
             s_endpgm",
        );
        assert_eq!(classify(&t), None);
    }

    #[test]
    fn image_copy_at_one_coordinate() {
        let t = text(
            "v_lshl_add_u32 v4, s2, 3, v0
             v_lshl_add_u32 v5, s6, 3, v1
             s_waitcnt lgkmcnt(0)
             image_load v0, v[4:5], s[8:15] dim:SQ_RSRC_IMG_2D unorm
             s_waitcnt vmcnt(0)
             v_mov_b32 v1, v0
             v_mov_b32 v2, v0
             v_mov_b32 v3, v0
             image_store v[0:3], v[4:5], s[0:7] dmask:0xf dim:SQ_RSRC_IMG_2D unorm
             s_endpgm",
        );
        // v1..v3 duplicate the loaded v0: the load has key of v0, and the
        // v_mov copies carry it, so all four registers are loaded.
        assert_eq!(classify(&t), Some(PassKind::Copy { pairs: 1 }));
    }

    #[test]
    fn math_on_the_data_is_not_a_copy() {
        let t = text(
            "image_load v0, v[4:5], s[8:15] dim:SQ_RSRC_IMG_2D unorm
             v_add_f32 v0, 1.0, v0
             image_store v[0:3], v[4:5], s[0:7] dmask:0xf dim:SQ_RSRC_IMG_2D unorm
             s_endpgm",
        );
        assert_eq!(classify(&t), None);
    }

    #[test]
    fn a_bounds_test_is_not_proven() {
        let t = text(
            "v_cmpx_gt_u32 s2, v4
             v_mov_b32 v0, 0
             buffer_store_dword v0, v4, s[0:3], 0 idxen
             s_endpgm",
        );
        assert_eq!(classify(&t), None);
    }
}
