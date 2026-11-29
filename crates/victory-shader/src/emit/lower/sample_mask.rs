//! The sample-mask test at a pixel program's entry, a child module so it
//! shares the emitter's state. Reimplemented from mandy 0807f9cbac
//! (SAMPLE_MASK, GPL-3.0), itself from trustno1-coder/VIctory-NVIDIA 0938dd9
//! (GPL-3.0-or-later).

use super::super::bitcode::{Attr, Bin, Cast, pred};
use super::super::container::SigElement;
use super::super::shader::{USER_PIXEL_MASK, flags};
use super::super::PixelMask;
use super::{Lower, Val};
use crate::io::Input;
use crate::native::RootType;

type Why = &'static str;

/// Adds the mask's test at entry: the pixel's place in its 2x2 quad from
/// `SV_Position`, its bit in the host's dword, and a discard where the bit is
/// clear. The host's early depth test is dropped: a discarded pixel must not
/// write depth.
pub(super) fn apply(lower: &mut Lower, mask: PixelMask) -> Result<(), Why> {
    lower.s.flags &= !flags::EARLY_DEPTH_STENCIL;
    if !lower.s.inputs.iter().any(|e| e.kind == 3) {
        let after = lower.s.inputs.iter().filter_map(|e| e.row).map(|r| r + 1).max().unwrap_or(0);
        let row = mask.position_row.unwrap_or(after);
        if lower.s.inputs.iter().any(|e| e.row == Some(row)) {
            return Err("the row of the position the sample mask reads is another input's");
        }
        // Centroid beside a conservative depth output, as `emit` makes one.
        let interp = if lower.s.outputs.iter().any(|e| matches!(e.kind, 18 | 19)) { 5 } else { 4 };
        lower.s.inputs.push(SigElement {
            name: "SV_Position".into(),
            index: 0,
            kind: 3,
            comp: 9,
            interp,
            row: Some(row),
            col: 0,
            cols: 4,
            usage: 0,
            half: false,
        });
    }
    let entry = lower.s.entry;
    let one = lower.s.m.i32(1);
    let mut parity = [one; 2];
    for (c, bit) in parity.iter_mut().enumerate() {
        let Val::I32(bits) = lower.input(Input::Position(c as u8)) else {
            return Err("the pixel's position for the sample mask");
        };
        let f = lower.s.m.cast(entry, Cast::Bitcast, bits, lower.s.t.f32);
        let i = lower.s.m.cast(entry, Cast::FpToUi, f, lower.s.t.i32);
        *bit = lower.s.m.bin(entry, Bin::And, i, one);
    }
    let y = lower.s.m.bin(entry, Bin::Shl, parity[1], one);
    let place = lower.s.m.bin(entry, Bin::Or, parity[0], y);
    let mask = lower.host_word(RootType::Other(USER_PIXEL_MASK), 0, 0);
    let kept = lower.s.m.bin(entry, Bin::LShr, mask, place);
    let kept = lower.s.m.bin(entry, Bin::And, kept, one);
    let zero = lower.s.m.i32(0);
    let kill = lower.s.m.cmp(entry, pred::EQ, kept, zero);
    lower.s.op(entry, "discard", Attr::NoUnwind, lower.s.t.void, 82, &[kill]);
    Ok(())
}
