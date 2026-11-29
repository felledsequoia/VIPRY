//! Fills behind a copy at its place, shown that copy's bytes on the card
//! (`VICTORY_PLACED_FILLS`; on by default, `0`: off).
//!
//! A constant-buffer fill that reads only bytes a copy at its place in an
//! earlier list writes ([`place`]) is refused by [`super::plan`]
//! (`BEHIND_PLACED`): done on the card in front of the lists it would read the
//! destination as it was before the copy, and on the CPU it waits for the
//! flights. The submission was cut behind the copy's list or waited.
//!
//! With this on such a fill is left out of what is done in front of the lists
//! and its own constant-buffer descriptor slot is pointed at the copy's
//! destination host copy on the card. The copy writes it in its list, behind
//! its own `wait_for_all` barrier (`place.rs`), before any draw of that list
//! or a later one reads the slot. This takes no extra copy and also works
//! where the copy's source has no host copy on the card (what the mirrored
//! sources of [`super::mirrored_source`] need). Fills whose source was mirrored
//! are left to that path: only fills still reading the copy's destination
//! are served.
//!
//! A fill is served only if: it has a slot of its own (not a buffer, which our
//! list would have to fill at the copy's place), the copy is the last one
//! ahead of it that writes any of its bytes and holds all of them, nothing
//! behind the copy that stays on the CPU reads the copy's bytes (title memory
//! has them only after the flights landed), flights in the air do not hold
//! the copy up ([`place::Waits`]), and the card address is one a constant
//! buffer view may start at with its bytes inside the host copy's buffer.
//! Else the submission is refused as before.
//!
//! Upstream measured on an RTX 3060 12 GB (Series X, 1440p): card-steps
//! refusals 0.8-1.0 to 0.00 a frame, waiting_flights 72 ms to 0.1 ms. Not
//! measured on our hardware.
//!
//! Reimplemented from trustno1-coder/VIctory-NVIDIA 44fc465c7 (GPL-3.0)
//! against our `card_steps` (mirrored sources, `fill_to` with its source).

use super::*;

/// Whether fills behind a copy at its place are shown its bytes. On by
/// default; `VICTORY_PLACED_FILLS=0`: refused for it as before.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLACED_FILLS").is_none_or(|v| v != "0"))
}

/// A fill's slot made to show a copy at its place's bytes: the slot (title
/// heap, slot), the host copy the copy writes, and the card address and
/// bytes of the fill's part of it.
pub(super) struct Shown {
    heap: usize,
    index: u32,
    shadow: Arc<Shadow>,
    gpu: u64,
    len: u32,
}

/// Since the last frame-rate line: fills shown a copy at its place's bytes.
static SERVED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Which fills of `does` may be served: those that still read where a copy
/// at its place writes (their source was not mirrored) and have a slot of
/// their own. `None` when the switch is off or `does` has no such fill (the
/// usual submission: nothing is looked up).
pub(super) fn servable(does: &[Does], steps: &[(usize, usize)], runs: &[&HostList]) -> Option<Vec<bool>> {
    if !on() || !does.iter().any(|d| matches!(d, Does::Placed { .. })) {
        return None;
    }
    let mut any = false;
    let out: Vec<bool> = does
        .iter()
        .enumerate()
        .map(|(i, d)| {
            // Only a fill the plan would take for being behind a copy.
            let Does::Fill { src, asked: true, to: true, .. } = *d else {
                return false;
            };
            let ok = matches!(fill_to(runs, steps[i]), Some((FillTo::Slot(..), at)) if at == src);
            any |= ok;
            ok
        })
        .collect();
    any.then_some(out)
}

/// For [`super::plan_with`]: the fills of `does` that are `taken` and
/// servable and read only bytes that the last copy at its place ahead of
/// them writes, as `(fill, copy)`, in `served`. Not by a copy whose bytes
/// something behind it that stays on the CPU reads (including another placed
/// copy that may read from CPU memory).
pub(super) fn served_fills(does: &[Does], taken: &[bool], servable: &[bool], served: &mut Vec<(usize, usize)>) {
    // Each copy at its place: where it stands, what it writes, and whether it
    // can serve. (One or two a submission, against thousands of fills.)
    let placed: Vec<(usize, (usize, usize), bool)> = does
        .iter()
        .enumerate()
        .filter_map(|(p, d)| match *d {
            Does::Placed { dst, len, .. } => Some((p, (dst, dst + len))),
            _ => None,
        })
        .map(|(p, to)| {
            let read_on_cpu = does.iter().enumerate().skip(p + 1).any(|(i, d)| {
                !taken[i]
                    && match *d {
                        Does::Read { from, to: end, .. } => meet((from, end), to),
                        Does::Placed { src, len: n, .. } => meet((src, src + n), to),
                        _ => reads_writes(d).is_some_and(|(r, _)| meet(r, to)),
                    }
            });
            (p, to, !read_on_cpu)
        })
        .collect();
    if !placed.iter().any(|&(.., can)| can) {
        return;
    }
    for (i, d) in does.iter().enumerate() {
        let Does::Fill { src, len, .. } = *d else {
            continue;
        };
        let reads = (src, src + len);
        if !taken[i] || !servable[i] || len == 0 {
            continue;
        }
        // The last copy at its place ahead of it that writes any of its
        // bytes; one that cannot serve leaves it where it was.
        let last = placed.iter().rev().find(|&&(p, to, _)| p < i && meet(to, reads));
        if let Some(&(p, to, true)) = last
            && to.0 <= reads.0
            && reads.1 <= to.1
        {
            served.push((i, p));
        }
    }
}

/// For [`Host::take_steps`]: where each fill of `served` (fill, copy at its
/// place, by place in `does` and `steps`) is shown its bytes. Refused unless
/// every one can be.
pub(super) fn show_placed(
    written: &[(usize, usize)],
    runs: &[&HostList],
    does: &[Does],
    steps: &[(usize, usize)],
    served: &[(usize, usize)],
) -> Result<Vec<Shown>, &'static str> {
    // A constant buffer view starts at a multiple of 256 bytes and covers a
    // multiple of 256 bytes (`descriptor/host.rs` `constant_bytes`).
    const ALIGN: u64 = 256;
    let mut shown = Vec::with_capacity(served.len());
    for &(i, p) in served {
        let Does::Fill { src, len, .. } = does[i] else {
            continue;
        };
        let slot = match fill_to(runs, steps[i]) {
            Some((FillTo::Slot(heap, index), _)) => Some((heap, index)),
            _ => None,
        };
        let placed = runs.iter().find(|l| std::ptr::from_ref::<HostList>(l) as usize == steps[p].0).and_then(|list| {
            match list.deferred().copies.get(steps[p].1) {
                Some(Step::Placed(placed)) => {
                    Some((placed.shadow.clone(), matches!(placed.waits(written), place::Waits::Yes)))
                }
                _ => None,
            }
        });
        let view = (len as u64).min(64 << 10).next_multiple_of(ALIGN);
        match (slot, placed) {
            (Some((heap, index)), Some((shadow, false)))
                if !shadow.in_place()
                    && shadow.gpu(src as u64).is_multiple_of(ALIGN)
                    && shadow.offset(src as u64) + view <= shadow.width() =>
            {
                let gpu = shadow.gpu(src as u64);
                shown.push(Shown { heap, index, shadow, gpu, len: len as u32 });
            }
            _ => return Err("a fill behind a copy at its place cannot be shown that copy's bytes"),
        }
    }
    Ok(shown)
}

/// Points the slots at the copies' host copies, after the steps' own slots.
pub(super) fn point(shown: &[Shown]) {
    for s in shown {
        crate::descriptor::constant_slot(s.heap, s.index, &s.shadow.buffer, s.gpu, s.len);
    }
    SERVED.fetch_add(shown.len() as u64, Ordering::Relaxed);
}

/// The frame-rate line's part.
pub(super) fn log(frames: f64) {
    let served = SERVED.swap(0, Ordering::Relaxed) as f64 / frames;
    if on() {
        tracing::info!(
            "fills behind a copy at its place shown that copy's bytes on the card, per frame (VICTORY_PLACED_FILLS): {served:.2}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(src: usize, len: usize) -> Does {
        Does::Fill { src, len, asked: true, to: true }
    }

    /// (what is done in front, fills served by a copy at its place), or why not.
    fn serving(does: &[Does]) -> Result<(Vec<(usize, u32)>, Vec<(usize, usize)>), &'static str> {
        let mut served = Vec::new();
        let all = vec![true; does.len()];
        super::super::plan_with(does, 2, true, Some(&all), &mut None, &mut served).map(|chosen| (chosen, served))
    }

    #[test]
    fn fills_behind_a_copy_at_its_place_are_shown_its_bytes() {
        let placed = Does::Placed { dst: 2000, src: 3000, len: 64, mirror: false };
        // Inside it, at its ends, and twice.
        assert_eq!(serving(&[placed, fill(2032, 32)]), Ok((vec![], vec![(1, 0)])));
        assert_eq!(serving(&[placed, fill(2000, 64), fill(2000, 8)]), Ok((vec![], vec![(1, 0), (2, 0)])));
        // Beside it, the others are still done in front; ahead of it, it reads what was there before.
        assert_eq!(serving(&[placed, fill(2000, 8), fill(5000, 8)]), Ok((vec![(2, 0)], vec![(1, 0)])));
        assert_eq!(serving(&[fill(2000, 8), placed]), Ok((vec![(0, 0)], vec![])));
        // Without the switch, refused as before.
        assert_eq!(super::super::plan(&[placed, fill(2032, 32)], 2, true, &mut None), Err(super::super::BEHIND_PLACED));
        // Past its end: part of it is not the copy's.
        assert_eq!(serving(&[placed, fill(2032, 64)]), Err(super::super::BEHIND_PLACED));
        // A later copy at its place over part of it decides, and does not hold all of it.
        let over = Does::Placed { dst: 2040, src: 4000, len: 8, mirror: false };
        assert_eq!(serving(&[placed, over, fill(2000, 64)]), Err(super::super::BEHIND_PLACED));
        assert_eq!(serving(&[placed, over, fill(2040, 8)]), Ok((vec![], vec![(2, 1)])));
        // Something behind it reads its bytes on the CPU: title memory has them only once the flights landed.
        assert_eq!(
            serving(&[placed, fill(2000, 8), Does::Read { from: 2010, to: 2012, asked: false }]),
            Err(super::super::BEHIND_PLACED)
        );
        assert_eq!(
            serving(&[placed, fill(2000, 8), Does::Fill { src: 2050, len: 4, asked: false, to: false }]),
            Err(super::super::BEHIND_PLACED)
        );
        // A copy behind it in its way still refuses.
        assert_eq!(
            serving(&[placed, fill(2000, 8), Does::Copy { dst: 2000, src: 5000, len: 8, asked: true }]),
            Err(super::super::BEHIND_PLACED)
        );
    }
}
