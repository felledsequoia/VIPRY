//! `VICTORY_VIEW_WATCH=1` (off by default, read once at start): the title's
//! views of physical pages carry write watch, and the kernel says which of
//! their pages were written. No guard, no fault, no re-arming
//! `VirtualProtect`.
//!
//! Every reason we guard a view is "which pages changed by the next look":
//! refreshes of buffers and textures, the other views of a page a copy took,
//! the shader-visible view heap's sync. Nothing copies old bytes or holds a
//! thread at the fault. So the views can be asked as the title's private
//! memory is asked ([`super::kernel_written`]).
//!
//! It needs a Wine that keeps `MEM_WRITE_WATCH` on a mapped view and tracks
//! it in the kernel (userfaultfd WP_ASYNC and PAGEMAP_SCAN; the `proton-ww3`
//! build). Stock Wine drops the flag on a view. [`on`] maps a section of its
//! own once, writes three pages and asks: if the kernel does not say those
//! three exactly, the switch is off and the guards work as before.
//!
//! Write watch is per view. A write through another view of the same page is
//! not seen at this one, so an asking also asks the other views of its pages
//! ([`aliases`]) and counts what they found at both addresses. A view mapped
//! anew, and a write of DirectStorage through the runtime's own view, count
//! as written at once ([`noted`]): the kernel would say nothing of them.

use super::{KERNEL_PAGE, PAGE, WHOLE};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `MEM_WRITE_WATCH`.
const MEM_WRITE_WATCH: u32 = 0x0020_0000;

/// Whether the title's views carry write watch: asked for, and the kernel
/// tracks a view's writes.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_VIEW_WATCH").is_some_and(|v| v == "1") && probe())
}

/// The allocation type to add when the runtime maps a title view.
pub fn view_watch_flag() -> u32 {
    if on() { MEM_WRITE_WATCH } else { 0 }
}

/// Maps a section of three 64 KiB pages with write watch, writes three
/// kernel pages of it, and asks. True if the kernel names those three and
/// no more, and a second asking finds nothing.
fn probe() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, GetWriteWatch, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3, PAGE_READWRITE, SEC_COMMIT,
        UnmapViewOfFile,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const LEN: usize = 3 * PAGE;
    // SAFETY: a section and a view of our own, unmapped and closed here.
    let answer = unsafe {
        let section = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            PAGE_READWRITE | SEC_COMMIT,
            0,
            LEN as u32,
            std::ptr::null(),
        );
        if section.is_null() {
            tracing::info!("VICTORY_VIEW_WATCH: no section for the probe; guards as before");
            return false;
        }
        let view: MEMORY_MAPPED_VIEW_ADDRESS = MapViewOfFile3(
            section,
            GetCurrentProcess(),
            std::ptr::null(),
            0,
            LEN,
            MEM_WRITE_WATCH,
            PAGE_READWRITE,
            std::ptr::null_mut(),
            0,
        );
        let at = view.Value as *mut u8;
        let answer = if at.is_null() {
            None
        } else {
            for off in [0, 5 * KERNEL_PAGE, PAGE + KERNEL_PAGE] {
                at.add(off).write_volatile(1);
            }
            let ask = || {
                let mut found = [0usize; LEN / KERNEL_PAGE];
                let (mut count, mut granularity) = (found.len(), 0u32);
                let failed = GetWriteWatch(1, at.cast(), LEN, found.as_mut_ptr().cast(), &mut count, &mut granularity) != 0;
                (!failed).then_some(count)
            };
            let first = ask();
            let second = ask();
            UnmapViewOfFile(view);
            Some((first, second))
        };
        CloseHandle(section);
        answer
    };
    let good = matches!(answer, Some((Some(3), Some(0))));
    tracing::info!(
        "VICTORY_VIEW_WATCH: probe {:?} (wanted 3 pages written, then none): {}",
        answer,
        if good { "views carry write watch, no guards on them" } else { "this Wine does not watch views; guards as before" }
    );
    good
}

/// Since the last [`line`]: askings of other views, the pages they found
/// written, the askings that failed (their pages counted written), views
/// mapped anew and pages counted written for them, the nanoseconds the
/// askings of other views took, ranges asked view by view ([`by_views`]),
/// and the askings of those.
static COUNTS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The alias pages asked since the submission's asking began
/// ([`new_round`]). In pair 2 (L2-vw-B2) every asking asked the other views
/// of its pages again: 123,327 askings of other views a frame, 383 ms, and
/// 0 pages found written. One asking a round finds what the title wrote
/// there; its pages are noted at both addresses, so the journal answers for
/// them the rest of the round, as it does for the round's own asking.
/// (this round's, the round before's)
static ASKED: std::sync::Mutex<Option<(std::collections::HashSet<usize>, std::collections::HashSet<usize>)>> =
    std::sync::Mutex::new(None);

/// A range over more views than this is not asked view by view: an asking
/// ahead joins ranges over gaps, and in pair 2 63 such ranges a frame took
/// 11,212 askings. Refused, it is asked by halves and then range by range.
const MOST_PIECES: usize = 8;

/// A submission's asking begins: alias pages are asked again.
pub(super) fn new_round() {
    if !on() {
        return;
    }
    if let Some((now, before)) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        std::mem::swap(now, before);
        now.clear();
    }
}

/// After an asking of pages `[first, last)` found `pages`: asks the other
/// views of those pages and adds what they found, at both addresses.
pub(super) fn aliases(first: usize, last: usize, pages: &mut Vec<(usize, u16)>) {
    if !on() {
        return;
    }
    // (alias page, page here), in alias order: runs of both in step are
    // one asking.
    let mut pairs: Vec<(usize, usize)> = crate::inplace::shown_elsewhere(first * PAGE, last * PAGE)
        .into_iter()
        .flat_map(|(here, others)| others.into_iter().map(move |o| (o / PAGE, here / PAGE)))
        .filter(|&(_, here)| (first..last).contains(&here))
        .collect();
    if pairs.is_empty() {
        return;
    }
    pairs.sort_unstable();
    pairs.dedup();
    // Alias pages the round before asked too: a write found there now may
    // have come after that asking, within its submission, and been copied
    // one submission late (left to the round's asking).
    let late: std::collections::HashSet<usize>;
    {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        let (asked, before) = asked.get_or_insert_with(Default::default);
        let all = pairs.len();
        // (Rounds are the submission's one asking: without it, no cache.)
        if super::once() {
            pairs.retain(|&(alias, _)| !asked.contains(&alias));
        }
        for &(alias, _) in &pairs {
            asked.insert(alias);
        }
        COUNTS[8].fetch_add((all - pairs.len()) as u64, Relaxed);
        late = pairs.iter().filter(|p| before.contains(&p.0)).map(|p| p.0).collect();
    }
    if pairs.is_empty() {
        return;
    }
    let began = std::time::Instant::now();
    let before = pages.len();
    let mut i = 0;
    while i < pairs.len() {
        let mut k = i + 1;
        while k < pairs.len() && pairs[k].0 == pairs[k - 1].0 + 1 && pairs[k].1 == pairs[k - 1].1 + 1 {
            k += 1;
        }
        ask_alias(&pairs[i..k], pages, &late);
        i = k;
    }
    // (Counted with the other askings' time too: the A/B weighs faults
    // against askings.)
    let us = began.elapsed().as_micros() as u64;
    COUNTS[5].fetch_add(us * 1000, Relaxed);
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(crate::copystat::C::WatchUs, us);
    if pages.len() != before {
        pages.sort_unstable_by_key(|p| p.0);
        let mut merged: Vec<(usize, u16)> = Vec::with_capacity(pages.len());
        for &(page, parts) in pages.iter() {
            match merged.last_mut() {
                Some((p, q)) if *p == page => *q |= parts,
                _ => merged.push((page, parts)),
            }
        }
        *pages = merged;
    }
}

/// An asking of pages `[first, last)` failed: Wine answers within one view
/// only, and a range may lie over several views (and memory between them).
/// Asks each piece by itself; the addresses found written, reset, or `None`
/// if any piece is not write-watched (the guards take the range, as before).
pub(super) fn by_views(first: usize, last: usize) -> Option<Vec<usize>> {
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    if !on() {
        return None;
    }
    let (start, end) = (first * PAGE, last * PAGE);
    let views = crate::inplace::view_pieces(start, end - start);
    if views.is_empty() {
        return None;
    }
    // The views, and what lies between them, in order.
    let mut pieces = Vec::with_capacity(views.len() * 2 + 1);
    let mut at = start;
    for (from, len) in views {
        if from > at {
            pieces.push((at, from - at));
        }
        pieces.push((from, len));
        at = from + len;
    }
    if at < end {
        pieces.push((at, end - at));
    }
    if pieces.len() < 2 || pieces.len() > MOST_PIECES {
        return None;
    }
    let mut written = Vec::new();
    let mut found = vec![0usize; (end - start) / KERNEL_PAGE];
    for (from, len) in pieces {
        let (mut count, mut granularity) = (len / KERNEL_PAGE, 0u32);
        COUNTS[7].fetch_add(1, Relaxed);
        // SAFETY: the answer buffer holds `count` entries.
        let failed = unsafe {
            GetWriteWatch(super::ask_noreset::flags(), from as *const _, len, found.as_mut_ptr().cast(), &mut count, &mut granularity)
        } != 0;
        if failed {
            // What the pieces before found is reset: counted written, so the
            // guards' answer for the range misses none of it.
            if !written.is_empty() {
                let mut j = super::journal_mut();
                let now = super::next_asking();
                for &at in &written {
                    j.note(at / PAGE, WHOLE, now);
                }
            }
            return None;
        }
        super::ask_noreset::reset_found(&found[..count]);
        written.extend_from_slice(&found[..count]);
    }
    COUNTS[6].fetch_add(1, Relaxed);
    Some(written)
}

/// One asking of the alias pages of `run` (in step with their pages here).
fn ask_alias(run: &[(usize, usize)], pages: &mut Vec<(usize, u16)>, late: &std::collections::HashSet<usize>) {
    use windows_sys::Win32::System::Memory::GetWriteWatch;
    let (alias, here) = run[0];
    let len = run.len() * PAGE;
    let mut found = vec![0usize; len / KERNEL_PAGE];
    let (mut count, mut granularity) = (found.len(), 0u32);
    COUNTS[0].fetch_add(1, Relaxed);
    // SAFETY: the answer buffer holds `count` entries.
    let failed = unsafe {
        GetWriteWatch(super::ask_noreset::flags(), (alias * PAGE) as *const _, len, found.as_mut_ptr().cast(), &mut count, &mut granularity)
    } != 0;
    if failed && run.len() > 1 {
        // (Across two views: by halves.)
        let (a, b) = run.split_at(run.len() / 2);
        ask_alias(a, pages, late);
        ask_alias(b, pages, late);
        return;
    }
    if failed {
        // Not watched there (another Wine's view, or gone): counted written,
        // as a guard opened by it would have been.
        COUNTS[2].fetch_add(1, Relaxed);
        pages.extend(run.iter().map(|&(_, h)| (h, WHOLE)));
        return;
    }
    super::ask_noreset::reset_found(&found[..count]);
    COUNTS[1].fetch_add(count as u64, Relaxed);
    for &at in &found[..count] {
        let (page, part) = (at / PAGE, 1u16 << (at % PAGE / KERNEL_PAGE));
        pages.push((page, part));
        pages.push((here + (page - alias), part));
        if late.contains(&page) {
            COUNTS[9].fetch_add(1, Relaxed);
        }
    }
}

/// `[at, end)` changed with no write the kernel saw at a title view (mapped
/// anew, or written through the runtime's own view): its pages count as
/// written now, as [`super::wrote`] counts ours.
pub(super) fn noted(at: usize, end: usize) {
    if !on() || at >= end {
        return;
    }
    let (first, last) = (at / PAGE, end.div_ceil(PAGE));
    COUNTS[3].fetch_add(1, Relaxed);
    COUNTS[4].fetch_add((last - first) as u64, Relaxed);
    let mut j = super::journal_mut();
    let now = super::next_asking();
    if j.kept {
        j.ahead_asked = now;
    }
    for page in first..last {
        j.note(page, WHOLE, now);
    }
}

/// Logs [`COUNTS`] per frame over `frames` frames and starts again; says
/// nothing with the switch off.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let c = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    let f = frames.max(1.0);
    tracing::info!(
        "views under write watch, per frame: {:.0} askings of other views ({:.0} pages found written, {:.1} failed and counted written); {:.1} views mapped anew or written by DirectStorage ({:.0} pages counted written); the askings of other views {:.2} ms; {:.0} ranges over several views asked view by view in {:.0} askings; {:.0} alias pages left to the round's asking, {:.1} 4 KiB pages written through another view found in a later round (maybe copied one submission late)",
        c[0] as f64 / f,
        c[1] as f64 / f,
        c[2] as f64 / f,
        c[3] as f64 / f,
        c[4] as f64 / f,
        c[5] as f64 / 1e6 / f,
        c[6] as f64 / f,
        c[7] as f64 / f,
        c[8] as f64 / f,
        c[9] as f64 / f,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two write-watched views of one section: a write through the second is
    /// found by an asking of the first, at both addresses, and once only.
    /// A view mapped anew counts as written. (Runs only where the probe
    /// passes: `VICTORY_VIEW_WATCH=1` under a Wine that watches views.)
    #[test]
    fn asks_the_other_views() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3, PAGE_READWRITE, SEC_COMMIT, UnmapViewOfFile,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        if !on() {
            eprintln!("VICTORY_VIEW_WATCH off or not supported by this Wine: skipped");
            return;
        }
        const LEN: usize = 2 * PAGE;
        // SAFETY: a section and two views of our own, unmapped and closed here.
        unsafe {
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE | SEC_COMMIT, 0, LEN as u32, std::ptr::null());
            assert!(!section.is_null());
            let map = || {
                MapViewOfFile3(section, GetCurrentProcess(), std::ptr::null(), 0, LEN, MEM_WRITE_WATCH, PAGE_READWRITE, std::ptr::null_mut(), 0).Value as usize
            };
            let (one, two) = (map(), map());
            assert!(one != 0 && two != 0);
            crate::inplace::title_memory_view(one, LEN, section as usize, 0);
            crate::inplace::title_memory_view(two, LEN, section as usize, 0);
            let (a, b) = (one / PAGE, two / PAGE);
            // Clean to start with.
            let _ = super::super::kernel_written(a, a + 2);
            let _ = super::super::kernel_written(b, b + 2);
            ((two + PAGE + 3 * KERNEL_PAGE) as *mut u8).write_volatile(7);
            // Within a round the alias pages are asked once: the write is
            // found at the next round.
            assert_eq!(super::super::kernel_written(a, a + 2), Some(Vec::new()));
            new_round();
            let pages = super::super::kernel_written(a, a + 2).expect("the view is write-watched");
            let part = 1u16 << 3;
            assert!(pages.contains(&(a + 1, part)), "{pages:?}");
            assert!(pages.contains(&(b + 1, part)), "{pages:?}");
            assert_eq!(super::super::kernel_written(a, a + 2), Some(Vec::new()));
            assert_eq!(super::super::kernel_written(b, b + 2), Some(Vec::new()));
            // Mapped anew: written at once.
            noted(one, one + LEN);
            let j = super::super::journal();
            assert!(j.written.contains_key(&a) && j.written.contains_key(&(a + 1)));
            drop(j);
            for at in [one, two] {
                crate::inplace::views_gone(at, LEN);
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: at as *mut _ });
            }
            CloseHandle(section);
        }
    }

    /// A range over two views side by side (placeholders, as the runtime
    /// maps the title's) is asked view by view, not refused.
    #[test]
    fn asks_over_two_views() {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER, MEM_RESERVE,
            MEM_RESERVE_PLACEHOLDER, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3, PAGE_NOACCESS, PAGE_READWRITE,
            SEC_COMMIT, UnmapViewOfFile, VirtualAlloc2, VirtualFree,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        if !on() {
            eprintln!("VICTORY_VIEW_WATCH off or not supported by this Wine: skipped");
            return;
        }
        // SAFETY: a placeholder, a section and two views of our own, all
        // given back here.
        unsafe {
            let base = VirtualAlloc2(
                GetCurrentProcess(),
                std::ptr::null(),
                2 * PAGE,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                std::ptr::null_mut(),
                0,
            ) as usize;
            assert_ne!(base, 0);
            assert_ne!(VirtualFree(base as *mut _, PAGE, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER), 0);
            let section = CreateFileMappingW(INVALID_HANDLE_VALUE, std::ptr::null(), PAGE_READWRITE | SEC_COMMIT, 0, (2 * PAGE) as u32, std::ptr::null());
            assert!(!section.is_null());
            for k in 0..2 {
                let at = MapViewOfFile3(
                    section,
                    GetCurrentProcess(),
                    (base + k * PAGE) as *const _,
                    (k * PAGE) as u64,
                    PAGE,
                    MEM_REPLACE_PLACEHOLDER | MEM_WRITE_WATCH,
                    PAGE_READWRITE,
                    std::ptr::null_mut(),
                    0,
                )
                .Value as usize;
                assert_eq!(at, base + k * PAGE);
                crate::inplace::title_memory_view(at, PAGE, section as usize, (k * PAGE) as u64);
            }
            let a = base / PAGE;
            let _ = super::super::kernel_written(a, a + 2);
            ((base + PAGE + KERNEL_PAGE) as *mut u8).write_volatile(1);
            ((base + 2 * KERNEL_PAGE) as *mut u8).write_volatile(1);
            let pages = super::super::kernel_written(a, a + 2).expect("asked view by view");
            assert_eq!(pages, vec![(a, 1 << 2), (a + 1, 1 << 1)]);
            assert_eq!(super::super::kernel_written(a, a + 2), Some(Vec::new()));
            for k in 0..2 {
                crate::inplace::views_gone(base + k * PAGE, PAGE);
                UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: (base + k * PAGE) as *mut _ });
            }
            CloseHandle(section);
        }
    }
}
