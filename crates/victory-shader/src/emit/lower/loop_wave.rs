//! Branches that close or leave a loop, taken by each host wave together
//! (`VICTORY_LOOPS_WAVE=1`; see `emit/loops_wave.rs`).
//!
//! The lowering turns the console's wave loops into loops each lane leaves on its own, and
//! takes the code behind a loop as code the whole wave runs together. On NVIDIA the lanes
//! that left a loop early run on as a wave of their own, so a ballot, a first-lane read or an
//! exchange between the halves of a console wave behind the loop sees a part of the wave.
//! Taking those loop branches wave-wide per host wave ([`crate::structure::structure_wide_host`])
//! keeps the lanes one wave behind the loop.
//!
//! From trustno1-coder 2be0a9f68 (GPL-3.0), behind a switch that is off by default.

use super::*;

/// The per-lane branches (by block) that close a loop or leave one, whose wave-wide meaning
/// is known ([`Structured::wave_any`]): the ones a host wave takes together
/// ([`crate::structure::structure_wide_host`]) so that its lanes stay one wave behind the
/// loop. Not the branches the wave takes together already, nor those on scalar conditions.
pub(crate) fn loop_branches(p: &Program, st: &Structured) -> HashSet<usize> {
    let n = p.blocks.len();
    let mut rpo = vec![usize::MAX; n];
    for (i, b) in crate::ir::reverse_postorder(&p.blocks).into_iter().enumerate() {
        rpo[b] = i;
    }
    let succ = |b: usize| -> Vec<usize> {
        match p.blocks[b].exit {
            Exit::Jump(t) => vec![t],
            Exit::Branch { taken, not_taken } => vec![taken, not_taken],
            _ => Vec::new(),
        }
    };
    let mut out = HashSet::new();
    for latch in (0..n).filter(|&b| rpo[b] != usize::MAX) {
        for head in succ(latch).into_iter().filter(|&h| rpo[h] <= rpo[latch]) {
            // the loop's blocks: the head, and what reaches the latch without passing it
            let mut body = vec![false; n];
            body[head] = true;
            let mut stack = vec![latch];
            while let Some(b) = stack.pop() {
                if body[b] {
                    continue;
                }
                body[b] = true;
                stack.extend(p.blocks[b].preds.iter().copied().filter(|&q| rpo[q] != usize::MAX));
            }
            for b in (0..n).filter(|&b| body[b]) {
                let LaneExit::Branch { when, taken, not_taken } = st.exits[b] else { continue };
                let leaves = !body[taken] || !body[not_taken] || b == latch;
                let per_lane = !st.wide.contains(&b)
                    && !st.bools.support(when).iter().all(|a| matches!(a, Atom::Uniform(_)));
                if leaves && per_lane && st.wave_any.get(b).copied().flatten().is_some() {
                    out.insert(b);
                }
            }
        }
    }
    out
}

/// Puts back what [`take_needs`] gave (a lowering tried in between is forgotten).
pub(crate) fn set_needs(needs: Vec<usize>) {
    NEEDS.set(needs);
}

impl Lower<'_> {
    /// The answer of a loop's branch each host wave takes for itself ([`Structured::host_wide`]):
    /// the host wave's own `waveAnyTrue` (`any`) or `waveAllTrue` of `when`.
    pub(super) fn wave_wide_host(&mut self, when: Bool, any: bool) -> Result<V, Why> {
        // Its lanes then leave the loop together and are one wave behind it. A host wave
        // whose lanes are all done goes on while the other half of its console wave still
        // loops: the console would run the loop's code with those lanes off, which changes
        // nothing of theirs.
        let c = self.cur;
        let mine = self.boolean(when, c)?;
        let i1t = self.s.t.i1;
        self.s.flags |= flags::WAVE_OPS;
        let (name, code) = if any { ("waveAnyTrue", 113) } else { ("waveAllTrue", 114) };
        Ok(self.s.op(c, name, Attr::NoUnwind, i1t, code, &[mine]))
    }
}
