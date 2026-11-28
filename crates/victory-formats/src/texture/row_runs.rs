//! Reuse the runs of contiguous texels in one tile for every row of a mip
//! (`VICTORY_TILED_ROW_RUNS`), instead of finding the runs again for each
//! row. The offsets come from the pattern's X axis and the tile alignment;
//! they are the same for all mips and rows, including shifted mip tails.

use std::sync::OnceLock;

use super::{Layout, Mip};

/// Whether the shared runs are used. Off by default; the old per-row walk
/// stays as the fallback.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_TILED_ROW_RUNS").is_some_and(|v| v == "1"))
}

/// The X offsets of the runs in one tile, and where this mip starts in them.
pub(crate) struct Runs<'a> {
    columns: &'a [u32],
    /// Bytes in a whole run. 8, 16 or 32.
    pub(crate) bytes: usize,
    /// Elements in a whole run.
    elements: usize,
    /// Runs inside one tile (a power of two).
    per_tile: usize,
    /// First run of this mip, from a shifted tail's X position.
    first: usize,
    alignment: usize,
}

impl Runs<'_> {
    /// Tiled byte offset of run `i` of the mip, relative to the row's base.
    fn offset(&self, i: usize) -> usize {
        let i = self.first + i;
        (i / self.per_tile) * self.alignment
            + self.columns[(i % self.per_tile) * self.elements] as usize
    }
}

/// Whether the shared runs can copy this mip: the pattern's low X bits must
/// name contiguous bytes, and a run must fit the tile's alignment.
pub(crate) fn for_mip<'a>(layout: &'a Layout, mip: &Mip) -> Option<Runs<'a>> {
    let columns = &layout.pattern[0];
    let element = layout.desc.element_bytes;
    if columns.is_empty() || columns.len() != layout.block[0] as usize {
        return None;
    }
    let mut run = 1usize;
    while run < columns.len() && columns[run] == run as u32 * element {
        run *= 2;
    }
    let bytes = run * element as usize;
    if !matches!(bytes, 8 | 16 | 32) {
        return None;
    }
    let start = mip.tail.map_or(0, |t| t.x);
    if start % run as u32 != 0
        || !layout.alignment.is_power_of_two()
        || layout.alignment < bytes as u64
    {
        return None;
    }
    Some(Runs {
        columns,
        bytes,
        elements: run,
        per_tile: columns.len() / run,
        first: start as usize / run,
        alignment: layout.alignment as usize,
    })
}

/// Copies a row in fixed-size runs; the last run of a short row is partial.
pub(crate) fn row<const N: usize, const DETILE: bool>(
    runs: &Runs<'_>,
    src: &[u8],
    dst: &mut [u8],
    tiled: usize,
    linear: usize,
    bytes: usize,
) {
    let whole = bytes / N;
    if DETILE {
        let chunks = src[tiled..].as_chunks::<N>().0;
        let rows = dst[linear..][..bytes].as_chunks_mut::<N>().0;
        for (i, out) in rows.iter_mut().enumerate().take(whole) {
            *out = chunks[(tiled + runs.offset(i)) / N];
        }
    } else {
        let chunks = dst[tiled..].as_chunks_mut::<N>().0;
        let rows = src[linear..][..bytes].as_chunks::<N>().0;
        for (i, input) in rows.iter().enumerate().take(whole) {
            chunks[(tiled + runs.offset(i)) / N] = *input;
        }
    }
    let tail = bytes % N;
    if tail != 0 {
        super::copy_run::<DETILE>(src, dst, tiled + runs.offset(whole), linear + whole * N, tail);
    }
}

#[cfg(test)]
mod tests {
    use super::for_mip;
    use crate::texture::{Desc, Dimension, Layout, Swizzle};

    /// The shared runs give each texel the same address as the layout's own
    /// column walk, for shifted mip tails and rows spanning several tiles.
    #[test]
    fn shared_runs_agree_with_the_column_addresses() {
        let layout = Layout::new(&Desc {
            dimension: Dimension::Tex2d,
            width: 1031,
            height: 777,
            depth: 1,
            mips: 10,
            element_bytes: 16,
            block: 4,
            samples: 1,
            swizzle: Swizzle::SW_64KB_D,
        })
        .unwrap();
        let mut shifted = false;
        let mut spanning = false;
        for mip in &layout.mips {
            let runs = for_mip(&layout, mip).unwrap();
            let elements = runs.elements;
            let per_tile = layout.pattern[0].len() / elements;
            for x in 0..mip.width {
                let expected = layout.column(mip, x) as usize;
                let run = x as usize / elements;
                let within = (x as usize % elements) * layout.desc.element_bytes as usize;
                let tile = mip.tail.map_or(0, |t| t.x as usize / elements) + run;
                let got = (tile / per_tile) * layout.alignment as usize
                    + layout.pattern[0][(tile % per_tile) * elements] as usize
                    + within;
                assert_eq!(got, expected);
                shifted |= mip.tail.is_some_and(|t| t.x != 0);
            }
            spanning |= mip.width as usize > per_tile * elements;
        }
        assert!(shifted && spanning);
    }
}
