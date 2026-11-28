//! Run a 64-lane program on 32-lane hardware by giving each host lane two
//! guest lanes. Reimplemented from the semantics the lowering needs: a host
//! lane holds two sets of values, and scalar decisions happen once for the
//! pair. Lane 7 of a wave carries guest lanes 7 and 39.

use super::*;
use crate::emit::shader::{Shader, flags};

type Two = [V; 2];
type Done<T> = std::result::Result<T, &'static str>;

/// Control flow introduced by one vector instruction. Its body is executed in
/// two copies, joining again at the instruction's original join block.
#[derive(Clone, Copy)]
struct Branch {
    head: usize,
    join: usize,
    middle: usize,
}

/// One block id per bank, plus the ids of the extra copies.
struct Blocks {
    ids: Vec<[usize; 2]>,
    entering: Vec<Option<Branch>>,
    leaving: Vec<Option<Branch>>,
    within: Vec<Option<Branch>>,
}

impl Blocks {
    fn layout(m: &mut Module, source: &[Block], splits: &[(usize, usize)]) -> Done<Self> {
        let n = source.len();
        let mut out = Self {
            ids: (0..n).map(|_| [m.new_block(); 2]).collect(),
            entering: vec![None; n],
            leaving: vec![None; n],
            within: vec![None; n],
        };
        for &(head, join) in splits {
            let span = Branch { head, join, middle: m.new_block() };
            if out.entering[head].replace(span).is_some() || out.leaving[join].replace(span).is_some() {
                return Err("overlapping lane instructions");
            }
            let mut todo = successors(source[head].term).to_vec();
            while let Some(b) = todo.pop() {
                if b == join || out.within[b].is_some_and(|s| s.head == head) {
                    continue;
                }
                if b == head
                    || out.within[b].replace(span).is_some()
                    || source[b].term.is_none_or(|t| matches!(t, Term::Ret))
                {
                    return Err("a lane instruction without a single join");
                }
                out.ids[b][1] = m.new_block();
                todo.extend_from_slice(&successors(source[b].term));
            }
        }
        Ok(out)
    }

    /// Where a block starts executing in a bank.
    fn at(&self, b: usize, bank: usize) -> usize {
        if bank == 1 && let Some(s) = self.entering[b] {
            s.middle
        } else {
            self.ids[b][bank]
        }
    }

    /// Where an edge from `from` to `to` ends in a bank.
    fn edge(&self, from: usize, to: usize, bank: usize) -> usize {
        if bank == 0
            && let Some(s) = self.entering[from].or(self.within[from])
            && to == s.join
        {
            return s.middle;
        }
        self.ids[to][bank]
    }
}

/// A value from each bank. Constants and declarations are shared by both.
struct Values(Vec<Option<Two>>);

impl Values {
    fn both(&self, v: V) -> Done<Two> {
        match v {
            V::Inst(i) => self.0[i as usize].ok_or("a value outside its wave instruction"),
            _ => Ok([v; 2]),
        }
    }

    /// Copy an operation with each operand replaced by its bank's value.
    fn for_bank(&self, op: &Op, bank: usize) -> Done<Op> {
        let mut copy = op.clone();
        let mut problem = Ok(());
        opt::map_operands(&mut copy, |v| match self.both(v) {
            Ok(pair) => pair[bank],
            Err(why) => {
                problem = Err(why);
                v
            }
        });
        problem.map(|()| copy)
    }
}

/// Definitions before uses. Loop phis are wired after both backedges exist.
fn visit(blocks: &[Block]) -> Vec<usize> {
    let mut out = Vec::new();
    let mut seen = vec![false; blocks.len()];
    let mut todo = vec![(0, false)];
    while let Some((b, leaving)) = todo.pop() {
        if leaving {
            out.push(b);
        } else if !std::mem::replace(&mut seen[b], true) {
            todo.push((b, true));
            todo.extend(successors(blocks[b].term).iter().map(|&s| (s, false)));
        }
    }
    out.reverse();
    out
}

/// Guest lane numbers and flat thread numbers at entry. The flat numbers use
/// one group rendezvous when more than one physical wave takes part.
fn thread_ids(s: &mut Shader, group: u32) -> (Two, Two) {
    let entry = s.entry;
    let lane = s.op(entry, "waveGetLaneIndex", Attr::ReadOnly, s.t.i32, 111, &[]);
    let high = s.m.i32(32);
    let lanes = [lane, s.m.bin(entry, Bin::Add, lane, high)];
    if group == 64 {
        return (lanes, lanes);
    }
    s.lds_dwords = s.lds_dwords.max(1);
    let shared = s.lds();
    let zero = s.m.i32(0);
    let flat = s.op(entry, "flattenedThreadIdInGroup.i32", Attr::ReadNone, s.t.i32, 96, &[]);
    let first = s.m.cmp(entry, pred::EQ, flat, zero);
    let init = s.m.new_block();
    let join = s.m.new_block();
    s.m.terminate(entry, Term::CondBr(first, init, join));
    let slot = s.m.element(init, shared, zero);
    s.m.store(init, slot, zero);
    s.m.terminate(init, Term::Br(join));
    let mode = s.m.i32(9);
    s.op(join, "barrier", Attr::NoDuplicate, s.t.void, 80, &[mode]);
    let leader = s.m.cmp(join, pred::EQ, lane, zero);
    let stride = s.m.i32(64);
    let add = s.m.select(join, leader, stride, zero);
    let slot = s.m.element(join, shared, zero);
    let ticket = s.m.atomic(join, Rmw::Add, slot, add);
    let base = s.op(join, "waveReadLaneFirst.i32", Attr::NoUnwind, s.t.i32, 118, &[ticket]);
    s.op(join, "barrier", Attr::NoDuplicate, s.t.void, 80, &[mode]);
    s.entry = join;
    (lanes, lanes.map(|l| s.m.bin(join, Bin::Add, base, l)))
}

/// A group must be made of whole 64-lane waves. Numbering several waves needs
/// the group barrier, which some diagnostic runs turn off.
fn admit(shape: [u32; 3], group_waits: bool) -> Done<u32> {
    let count = shape.into_iter().try_fold(1u32, u32::checked_mul).ok_or("invalid compute group")?;
    if count == 0 || count > 1024 || count % 64 != 0 {
        return Err("paired execution needs complete guest waves");
    }
    if count > 64 && !group_waits {
        return Err("numbering several paired waves requires group synchronization");
    }
    Ok(count)
}

/// Convert one complete compute group. Partial waves need an entry mask and
/// are left to the other lowering.
pub(crate) fn run(s: &mut Shader, splits: &[(usize, usize)], wave_exits: &[Option<usize>]) -> Done<()> {
    let shape = s.threads.ok_or("missing compute group")?;
    let group = admit(shape, crate::emit::group_sync() != 0)?;
    let old_blocks = std::mem::take(&mut s.m.blocks);
    let old_insts = std::mem::take(&mut s.m.insts);
    s.m.tags.clear();
    let mut vals = Values(vec![None; old_insts.len()]);
    s.entry = s.m.new_block();
    let (lanes, flat) = thread_ids(s, group);
    let blocks = Blocks::layout(&mut s.m, &old_blocks, splits)?;
    s.m.terminate(s.entry, Term::Br(blocks.ids[0][0]),);
    s.entry = 0;
    let mut whole = vec![false; old_blocks.len()];
    for b in wave_exits.iter().flatten() {
        whole[*b] = true;
    }
    let mut phis = Vec::new();
    for b in visit(&old_blocks) {
        let block = &old_blocks[b];
        if matches!(block.term, Some(Term::CondBr(..)))
            && !whole[b]
            && blocks.entering[b].is_none()
            && blocks.within[b].is_none()
        {
            return Err("a conditional outside the guest wave and lane instruction regions");
        }
        let ids = blocks.ids[b];
        for &i in &block.phis {
            let ty = old_insts[i as usize].ty;
            let head = blocks.leaving[b].map_or(ids[0], |s| s.middle);
            let pair = [s.m.phi(head, ty), s.m.phi(ids[1], ty)];
            vals.0[i as usize] = Some(pair);
            phis.push((i, pair));
        }
        for &i in &block.body {
            let Inst { ty, op } = old_insts[i as usize].clone();
            let special = match &op {
                Op::Call(f, args) => {
                    let code = opcode(&s.m, args)?;
                    call_pair(s, ids, shape, *f, code, args, &vals, &lanes, &flat)?
                }
                Op::Extract(V::Inst(a), field)
                    if matches!(&old_insts[*a as usize].op, Op::Call(_, args) if s.m.int_value(args[0]) == Some(116)) =>
                {
                    let ballot = vals.both(V::Inst(*a))?;
                    let word = if *field < 2 {
                        s.m.extract(ids[0], ballot[*field as usize], 0)
                    } else {
                        s.m.i32(0)
                    };
                    Some([
                        word,
                        if ids[0] == ids[1] || *field >= 2 { word } else { s.m.extract(ids[1], ballot[*field as usize], 0) },
                    ])
                }
                _ => None,
            };
            let pair = match special {
                Some(pair) => pair,
                None => [
                    s.m.push(ids[0], ty, vals.for_bank(&op, 0)?),
                    s.m.push(ids[1], ty, vals.for_bank(&op, 1)?),
                ],
            };
            vals.0[i as usize] = Some(pair);
        }
        let banks = if blocks.entering[b].is_some() || blocks.within[b].is_some() { 2 } else { 1 };
        for bank in 0..banks {
            let dest = |next| blocks.edge(b, next, bank);
            let term = match block.term.ok_or("unterminated compute block")? {
                Term::Br(t) => Term::Br(dest(t)),
                Term::CondBr(c, t, f) => Term::CondBr(vals.both(c)?[bank], dest(t), dest(f)),
                Term::Ret => Term::Ret,
            };
            s.m.terminate(blocks.at(b, bank), term);
        }
    }
    for (i, pair) in phis {
        let Op::Phi(edges) = &old_insts[i as usize].op else {
            unreachable!()
        };
        for (bank, phi) in pair.into_iter().enumerate() {
            let wired = edges.iter().map(|&(v, pred)| Ok((vals.both(v)?[bank], blocks.at(pred, bank)))).collect::<Done<Vec<_>>>()?;
            s.m.set_phi(phi, wired);
        }
    }
    for (_, handle) in s.root_cbvs.iter_mut().chain(&mut s.root_srvs).chain(&mut s.root_uavs) {
        *handle = vals.both(*handle)?[0];
    }
    s.m.drop_unused_functions();
    s.flags |= flags::WAVE_OPS;
    s.wave_size = Some(32);
    s.threads = Some([group / 2, 1, 1]);
    Ok(())
}

/// The DXIL opcode of a call, when its first argument is a constant.
fn opcode(m: &Module, args: &[V]) -> Done<i64> {
    args.first().and_then(|&a| m.int_value(a)).ok_or("unknown DXIL call")
}

/// Calls that need one pair of results instead of two independent copies.
fn call_pair(
    s: &mut Shader,
    ids: [usize; 2],
    shape: [u32; 3],
    f: u32,
    code: i64,
    args: &[V],
    vals: &Values,
    lanes: &Two,
    flat: &Two,
) -> Done<Option<Two>> {
    Ok(match code {
        111 => Some(*lanes),
        112 => Some([s.m.i32(64); 2]),
        96 => Some(*flat),
        95 => {
            let dim = usize::try_from(s.m.int_value(args[1]).ok_or("dynamic thread dimension")?)
                .ok()
                .filter(|&d| d < 3)
                .ok_or("invalid thread dimension")?;
            let stride = s.m.i32(shape[..dim].iter().product());
            let size = s.m.i32(shape[dim]);
            Some(std::array::from_fn(|k| {
                let at = s.m.bin(ids[k], Bin::UDiv, flat[k], stride);
                s.m.bin(ids[k], Bin::URem, at, size)
            }))
        }
        80 if ids[0] == ids[1] => Some([s.m.call(ids[0], V::Func(f), args.to_vec()); 2]),
        80 => return Err("a group barrier inside a guarded lane instruction"),
        110 | 113..=123 if ids[0] == ids[1] => Some(wave_op(s, ids[0], f, code, args, vals)?),
        110 | 113..=123 => return Err("a wave operation inside a guarded lane instruction"),
        _ => None,
    })
}

/// Apply a wave intrinsic once per half, then reduce the two answers into the
/// answer the guest wave would have produced.
fn wave_op(s: &mut Shader, b: usize, f: u32, code: i64, args: &[V], vals: &Values) -> Done<Two> {
    let operand = |i: usize| args.get(i).ok_or("missing wave operand").and_then(|&v| vals.both(v));
    let half = |s: &mut Shader, bank: usize| -> Done<V> {
        let inputs = args.iter().map(|&v| Ok(vals.both(v)?[bank])).collect::<Done<Vec<_>>>()?;
        Ok(s.m.call(b, V::Func(f), inputs))
    };
    Ok(match code {
        110 => [half(s, 0)?, s.m.bool(false)],
        113 | 114 => {
            let answers = [half(s, 0)?, half(s, 1)?];
            let join = if code == 113 { Bin::Or } else { Bin::And };
            [s.m.bin(b, join, answers[0], answers[1]); 2]
        }
        116 | 122 | 123 => [half(s, 0)?, half(s, 1)?],
        117 => {
            let source = operand(1)?;
            let indices = operand(2)?;
            let mask = s.m.i32(31);
            let mut read = |at: V| {
                let lane = s.m.bin(b, Bin::And, at, mask);
                let low = s.m.cmp(b, pred::IULE, at, mask);
                let answers = source.map(|v| s.m.call(b, V::Func(f), vec![args[0], v, lane]));
                s.m.select(b, low, answers[0], answers[1])
            };
            [read(indices[0]), read(indices[1])]
        }
        118 => [half(s, 0)?; 2],
        119..=121 => reduce(s, b, f, code, args, vals, half)?,
        _ => return Err("unsupported paired wave instruction"),
    })
}

/// Reductions combine the two halves. Prefix scans keep the lower prefix and
/// use the whole-wave result only for the upper half.
fn reduce(
    s: &mut Shader,
    b: usize,
    f: u32,
    code: i64,
    args: &[V],
    vals: &Values,
    half: impl Fn(&mut Shader, usize) -> Done<V>,
) -> Done<Two> {
    let answers = [half(s, 0)?, half(s, 1)?];
    let kind = s.m.int_value(args[2]).ok_or("dynamic wave operation")?;
    let ty = s.m.type_of(answers[0]);
    let lower = if code == 121 {
        let name = s.m.funcs[f as usize].name.replace("dx.op.wavePrefixOp.", "waveActiveOp.");
        s.op(b, &name, Attr::NoUnwind, ty, 119, &[vals.both(args[1])?[0], args[2], args[3]])
    } else {
        answers[0]
    };
    let joined = match (code, kind) {
        (120, 0) => s.m.bin(b, Bin::And, lower, answers[1]),
        (120, 1) => s.m.bin(b, Bin::Or, lower, answers[1]),
        (120, 2) => s.m.bin(b, Bin::Xor, lower, answers[1]),
        (120, _) => return Err("unknown wave bit operation"),
        (_, 0) => s.m.bin(b, Bin::Add, lower, answers[1]),
        (_, 1) => s.m.bin(b, Bin::Mul, lower, answers[1]),
        (_, 2 | 3) => {
            let (name, min, max) = match s.m.types[ty.0 as usize] {
                TypeDef::Float => ("binary.f32", 36, 35),
                TypeDef::Double => ("binary.f64", 36, 35),
                TypeDef::Int(32) if s.m.int_value(args[3]) == Some(1) => ("binary.i32", 40, 39),
                TypeDef::Int(32) => ("binary.i32", 38, 37),
                _ => return Err("unknown wave arithmetic type"),
            };
            s.op(b, name, Attr::ReadNone, ty, if kind == 2 { min } else { max }, &[lower, answers[1]])
        }
        _ => return Err("unknown wave arithmetic operation"),
    };
    Ok(if code == 121 { [answers[0], joined] } else { [joined; 2] })
}

#[cfg(test)]
#[test]
fn admitted_waves_need_complete_groups_and_group_waits() {
    assert_eq!(admit([8, 8, 1], false), Ok(64));
    assert_eq!(admit([8, 8, 2], true), Ok(128));
    assert!(admit([8, 8, 2], false).is_err());
    for shape in [[48, 1, 1], [96, 1, 1], [0, 1, 1], [1025, 1, 1], [u32::MAX, 2, 1]] {
        assert!(admit(shape, true).is_err());
    }
}
