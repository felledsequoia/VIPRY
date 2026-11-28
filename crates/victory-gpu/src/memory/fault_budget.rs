//! `VICTORY_FAULT_BUDGET=1` (off): the pages made from the ray programs'
//! fault notes are a budget held at a time, not a limit for the run.
//!
//! Off, [`Memory::fault_full`] is the old test (`faulted >= faults_all()`).
//! On, at the budget (512 MB, or `VICTORY_FAULT_BUDGET_MB`) the oldest page
//! made from a fault is given back for the new one: never in its first
//! [`YOUNG`] frames, never one a list names (it leaves the budget when named),
//! never one a packed structure has bytes in. A page still read leaves its
//! note again and is made again first (counted). A page whose title memory is
//! gone is given back at once.
//!
//! After fxceless 3e573d2556 (GPL-3.0), reimplemented.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use super::{Memory, PAGE, land_sent, note_landed};

/// A page from a fault is not given back for so many frames after it came.
const YOUNG: u64 = 128;
/// A page given back and wanted again within so many frames was still read.
const SOON: u64 = 4;
/// Pages given back that are remembered, at most.
const REMEMBERED: usize = 1 << 16;

fn on() -> bool {
    crate::asked_for!("VICTORY_FAULT_BUDGET")
}

/// Pages the budget holds.
fn budget_pages() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        let mb = std::env::var("VICTORY_FAULT_BUDGET_MB").ok().and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(512);
        ((mb << 20) / PAGE as usize).max(1)
    })
}

/// What an entry of the order is, now.
#[derive(Debug, PartialEq)]
pub(super) enum Look {
    /// Not the holding it was made for: given back already, named by a list,
    /// or owned by a packed structure.
    Stale,
    /// Held, and its title memory is gone.
    Dead,
    /// Held; made in this frame.
    Live(u64),
}

/// The page to give back: the front of `order` (page, frame made) that is
/// still held from a fault and old enough, or one whose memory is gone.
/// Entries that are stale are dropped on the way; a young front is kept.
pub(super) fn choose(order: &mut VecDeque<(u64, u64)>, frame: u64, mut look: impl FnMut(u64, u64) -> Look) -> Option<u64> {
    while let Some(&(page, born)) = order.front() {
        match look(page, born) {
            Look::Stale => {
                order.pop_front();
            }
            Look::Dead => {
                order.pop_front();
                return Some(page);
            }
            Look::Live(made) => {
                if frame.wrapping_sub(made) < YOUNG {
                    return None;
                }
                order.pop_front();
                return Some(page);
            }
        }
    }
    None
}

/// The budget's books.
#[derive(Default)]
pub(super) struct State {
    /// Pages held from faults, and in the order they came (page, frame).
    held: HashSet<u64>,
    order: VecDeque<(u64, u64)>,
    /// Pages given back: the frame.
    given: HashMap<u64, u64>,
    gave: u64,
    again: u64,
    soon: u64,
    dead: u64,
    named: u64,
    said: Option<Instant>,
}

impl State {
    /// Drops the entries of `order` that are no longer held (named, given
    /// back) once they are more than the held ones: under the budget nothing
    /// pops them, and a run would keep every one.
    fn compact(&mut self) {
        if self.order.len() > 2 * self.held.len() + 1024 {
            let held = &self.held;
            self.order.retain(|(page, _)| held.contains(page));
        }
    }

    /// A list names `page`: it is no longer one of these.
    pub(super) fn adopt(&mut self, page: u64) {
        if !self.held.is_empty() && self.held.remove(&page) {
            self.named += 1;
        }
    }
}

impl Memory {
    /// Whether no page more may be made from a fault now (the old limit for
    /// the run; or, with the budget, none was free to give back).
    pub(super) fn fault_full(&mut self) -> bool {
        if !on() {
            return self.faulted >= super::faults_all();
        }
        self.fb_say();
        if self.fb.held.len() < budget_pages() {
            return false;
        }
        let frame = self.frame;
        let (pages, fb) = (&self.pages, &mut self.fb);
        let held = &mut fb.held;
        let chosen = choose(&mut fb.order, frame, |page, born| {
            match pages.get(&page) {
                Some(h) if h.born == born && held.contains(&page) => {
                    if h.owners != 0 {
                        held.remove(&page);
                        Look::Stale
                    } else if !crate::texture::committed((page * PAGE) as *const u8, 8) {
                        Look::Dead
                    } else {
                        Look::Live(h.born)
                    }
                }
                _ => Look::Stale,
            }
        });
        let Some(page) = chosen else { return true };
        if !crate::texture::committed((page * PAGE) as *const u8, 8) {
            self.fb.dead += 1;
        }
        self.fb_give(page);
        false
    }

    /// `page` was made from a fault.
    pub(super) fn fault_made(&mut self, page: u64) {
        if !on() {
            return;
        }
        let Some(held) = self.pages.get(&page) else { return };
        self.fb.held.insert(page);
        self.fb.order.push_back((page, held.born));
        self.fb.compact();
        if let Some(at) = self.fb.given.remove(&page) {
            self.fb.again += 1;
            if self.frame.wrapping_sub(at) <= SOON {
                self.fb.soon += 1;
            }
        }
    }

    /// Gives `page`'s place back: free, and the directory entry empty.
    fn fb_give(&mut self, page: u64) {
        self.fb.held.remove(&page);
        let Some(held) = self.pages.remove(&page) else { return };
        self.free.push((held.copy, held.at));
        // Out of the sweep's list too: made again, the page would be in it
        // twice for the rest of the run (`hold` adds it each time).
        if let Some(i) = self.order.iter().position(|&p| p == page) {
            self.order.swap_remove(i);
        }
        // SAFETY: an entry of the directory, under the mutex.
        unsafe { self.entry(page).write_volatile(0) };
        // As `gone`: the card's directory learns of the zero with this
        // submission when the place may be given again in it.
        if land_sent() {
            let entry = self.entry(page) as usize;
            crate::watch::wrote(entry, 8);
            note_landed(&self.directory.1, entry, entry + 8);
        }
        if self.fb.given.len() >= REMEMBERED {
            self.fb.given.clear();
        }
        self.fb.given.insert(page, self.frame);
        self.fb.gave += 1;
    }

    /// The counts, every 10 s.
    fn fb_say(&mut self) {
        let now = Instant::now();
        if self.fb.said.is_some_and(|t| now.duration_since(t) < Duration::from_secs(10)) {
            return;
        }
        self.fb.said = Some(now);
        let s = &self.fb;
        tracing::info!(
            target: "victory_gpu::memory",
            held = s.held.len(),
            budget = budget_pages(),
            given_back = s.gave,
            made_again = s.again,
            made_again_soon = s.soon,
            gone = s.dead,
            named = s.named,
            "fault page budget"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(v: &[(u64, u64)]) -> VecDeque<(u64, u64)> {
        v.iter().copied().collect()
    }

    #[test]
    fn oldest_old_page_goes() {
        let mut o = order(&[(1, 0), (2, 10)]);
        assert_eq!(choose(&mut o, 500, |_, b| Look::Live(b)), Some(1));
        assert_eq!(o.len(), 1);
    }

    #[test]
    fn young_front_is_kept() {
        let mut o = order(&[(1, 100), (2, 0)]);
        assert_eq!(choose(&mut o, 100 + YOUNG - 1, |_, b| Look::Live(b)), None);
        assert_eq!(o.len(), 2);
        assert_eq!(choose(&mut o, 100 + YOUNG, |_, b| Look::Live(b)), Some(1));
    }

    #[test]
    fn named_or_given_back_are_skipped() {
        let mut o = order(&[(1, 0), (2, 0), (3, 0)]);
        let got = choose(&mut o, 1000, |p, b| if p == 3 { Look::Live(b) } else { Look::Stale });
        assert_eq!(got, Some(3));
        assert!(o.is_empty());
    }

    #[test]
    fn dead_page_goes_even_when_young() {
        let mut o = order(&[(1, 990)]);
        assert_eq!(choose(&mut o, 1000, |_, _| Look::Dead), Some(1));
    }

    #[test]
    fn nothing_to_give() {
        let mut o = order(&[(1, 0)]);
        assert_eq!(choose(&mut o, 1000, |_, _| Look::Stale), None);
        assert!(o.is_empty());
        assert_eq!(choose(&mut o, 1000, |_, _| Look::Stale), None);
    }

    #[test]
    fn budget_is_pages_of_64k() {
        assert_eq!((512usize << 20) / PAGE as usize, 8192);
    }

    #[test]
    fn compact_drops_what_is_not_held() {
        let mut s = State::default();
        s.held.insert(1);
        s.order = (0..3000).map(|p| (p, 0)).collect();
        s.compact();
        assert_eq!(s.order, VecDeque::from([(1, 0)]));
        // under the bound: left as it is
        s.order.extend((2..100).map(|p| (p, 0)));
        s.compact();
        assert_eq!(s.order.len(), 99);
    }

    #[test]
    fn adopt_leaves_the_budget() {
        let mut s = State::default();
        s.held.insert(7);
        s.adopt(7);
        s.adopt(8);
        assert!(s.held.is_empty());
        assert_eq!(s.named, 1);
    }
}
