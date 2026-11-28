//! Sorted index of the page ranges a submission asked ahead
//! (`VICTORY_AHEAD_SEARCH=1`, off by default).
//!
//! Reimplemented from a GPL-3.0 fork's "ranges asked ahead found by
//! halving" change: the ranges are kept by their starts, and each one also
//! holds the furthest end of it and those before it. Whether one of them
//! holds a range is then a bisection, not a walk through every range of the
//! journal. Refresh asks this two or three times each, thousands of times a
//! frame. The old linear walk stays in place while the switch is off.

/// Whether the sorted index is used for the journal's ranges.
#[inline]
pub(crate) fn on() -> bool {
    crate::asked_for!("VICTORY_AHEAD_SEARCH")
}

/// The ranges asked ahead, sorted by their starts, with the furthest end up
/// to each. Built again whenever the journal's ranges are replaced.
#[derive(Default)]
pub(crate) struct Index {
    ranges: Vec<(usize, usize)>,
    most: Vec<usize>,
}

impl Index {
    pub(crate) const fn new() -> Index {
        Index { ranges: Vec::new(), most: Vec::new() }
    }

    /// Indexes the ranges just stored in the journal. Overlapping ranges are
    /// kept: the furthest end answers every containment question.
    pub(crate) fn set(&mut self, ranges: &[(usize, usize)]) {
        self.clear();
        self.ranges.extend_from_slice(ranges);
        self.ranges.sort_unstable();
        let mut most = 0;
        self.most.extend(self.ranges.iter().map(|&(_, end)| {
            most = most.max(end);
            most
        }));
    }

    pub(crate) fn clear(&mut self) {
        self.ranges.clear();
        self.most.clear();
    }

    /// Whether no ranges were indexed. A journal built by hand, without the
    /// calls that keep the index, still has its old walk to answer with.
    pub(crate) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Whether one of the indexed ranges holds pages `[first, last)`.
    #[inline]
    pub(crate) fn holds(&self, first: usize, last: usize) -> bool {
        // Of the ranges that start at `first` or before, take the furthest
        // end. Sorted starts make that one bisection.
        let n = self.ranges.partition_point(|&(start, _)| start <= first);
        n > 0 && self.most[n - 1] >= last
    }
}

#[cfg(test)]
mod tests {
    use super::Index;

    #[test]
    fn the_index_holds_what_one_of_the_ranges_holds() {
        let all = [(10, 20), (12, 14), (30, 40), (15, 35), (50, 51)];
        let mut index = Index::new();
        index.set(&all);
        for first in 0..60 {
            for last in first + 1..62 {
                let slow = all.iter().any(|&(a, b)| a <= first && last <= b);
                assert_eq!(index.holds(first, last), slow, "{first}..{last}");
            }
        }
        assert!(!Index::new().holds(0, 1));
    }

    #[test]
    fn clearing_the_index_leaves_nothing_held() {
        let mut index = Index::new();
        index.set(&[(10, 20), (30, 40)]);
        assert!(index.holds(12, 18));
        index.clear();
        assert!(!index.holds(12, 18));
    }
}
