//! Copies of title memory into windows outside buffers (`crate::shadow`'s
//! loose copies): what they copy in a frame and why, and the windows let go
//! lately, so that a window made again over one of them is known.
//!
//! What triggers a window's copy (`Shadow::refresh` from a draw, a root view,
//! the heap pass; done at submission in `Batch::refresh_*`, `Shadow::update`):
//! of the span its steps ask for in the submission (one span per copy, from
//! the lowest asked byte to the highest), the 64 KiB pages it never took, the
//! 4 KiB parts written since it last took them, and the ends of the span where
//! a page lies in it only in part, unless a span taken whole holds the span
//! (`Shadow::copy_stale`). Each window keeps its own record of what it took,
//! so title bytes that lie in two windows and are written are copied into
//! each that is refreshed over them. `VICTORY_WINDOW_COPIES=1` (off by
//! default; live with `VICTORY_AB` or `VICTORY_LIVE` in diagnostics builds)
//! says how much of the copying that is, per frame, on a line beside the
//! frame-rate line's "copies by kind".
//!
//! `VICTORY_WINDOW_KEEP_RETURNED=1` (off by default, live the same way): a
//! window made again over title memory a window was let go of in the last
//! minute is kept for [`RETURNED_KEEP_MS`] unused (instead of the 2 s the
//! RAM floor gives while the PC's memory is short), up to [`RETURNED_MOST`]
//! bytes of such windows beyond the floor, unless commit is short.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::watch::PAGE;

/// Whether the copies into windows are counted ([`line`]).
pub(crate) fn on() -> bool {
    crate::asked_on!("VICTORY_WINDOW_COPIES")
}

/// Whether windows made again over memory let go lately stay longer
/// (module docs).
pub(crate) fn keep_returned() -> bool {
    crate::asked_on!("VICTORY_WINDOW_KEEP_RETURNED")
}

/// A window let go this long ago or less is "lately" for [`returning`].
const RECENT_MS: u64 = 60_000;

/// A window made again is kept this long unused (`keep_returned`).
pub(crate) const RETURNED_KEEP_MS: u64 = 15_000;

/// At most so many bytes of windows made again are kept past the floor.
pub(crate) const RETURNED_MOST: u64 = 1 << 30;

/// Why bytes were copied into a window.
#[derive(Clone, Copy)]
pub(crate) enum Cause {
    /// Whole pages the window never took, in a window made fresh.
    New = 0,
    /// The same, in a window made over memory a window was let go of lately.
    Returned = 1,
    /// Pages the span holds only in part: never noted as taken, so copied
    /// at each refresh unless a span taken whole holds the span.
    Edge = 2,
    /// Parts written since the window took them.
    Written = 3,
    /// Memory not write-watched: the span copied whole.
    Whole = 4,
}

const CAUSES: usize = 5;

/// Bytes by [`Cause`] since the last line.
static CAUSE: [AtomicU64; CAUSES] = [const { AtomicU64::new(0) }; CAUSES];

/// Of parts written since taken, sampled ([`sample_now`]): bytes looked at,
/// and of them bytes in 4 KiB that were as the window held them already.
static SAMPLED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Windows made over memory let go lately, and their bytes, since the last
/// line; windows kept past the floor ([`keep_returned`]) at the last sweep
/// that spared any, and their bytes.
static RETURNED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A range copied into a window: the frame, the window, the title range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rec {
    frame: u64,
    id: u64,
    from: usize,
    to: usize,
}

/// The ranges copied since the last line (at most [`RECS_MOST`]).
static RECS: Mutex<Vec<Rec>> = Mutex::new(Vec::new());
const RECS_MOST: usize = 1 << 20;
/// Ranges not kept for want of room.
static RECS_LEFT: AtomicU64 = AtomicU64::new(0);

/// Notes what a refresh of window `id` copies: `runs` (from, to, whether the
/// window held it before) of the span `[from, to)` of a copy of `[start,
/// end)`; `returned`: the window was made over memory let go lately.
#[allow(clippy::too_many_arguments)]
pub(crate) fn note_runs(id: u64, returned: bool, runs: &[(usize, usize, bool)], from: usize, to: usize, start: usize, end: usize) {
    if runs.is_empty() {
        return;
    }
    let mut bytes = [0u64; CAUSES];
    for &(a, b, known) in runs {
        if known {
            bytes[Cause::Written as usize] += (b - a) as u64;
            continue;
        }
        let edge = edge_bytes(a, b, from, to, start, end);
        bytes[Cause::Edge as usize] += edge as u64;
        let fresh = if returned { Cause::Returned } else { Cause::New };
        bytes[fresh as usize] += (b - a - edge) as u64;
    }
    for (c, n) in CAUSE.iter().zip(bytes) {
        if n > 0 {
            c.fetch_add(n, Relaxed);
        }
    }
    record(id, runs.iter().map(|&(a, b, _)| (a, b)));
}

/// Notes a whole copy of `[from, to)` into window `id` (memory not watched).
pub(crate) fn note_whole(id: u64, from: usize, to: usize) {
    if to > from {
        CAUSE[Cause::Whole as usize].fetch_add((to - from) as u64, Relaxed);
        record(id, std::iter::once((from, to)));
    }
}

fn record(id: u64, ranges: impl Iterator<Item = (usize, usize)>) {
    let frame = crate::frame::current();
    let mut recs = RECS.lock().unwrap_or_else(|e| e.into_inner());
    for (from, to) in ranges {
        if recs.len() >= RECS_MOST {
            RECS_LEFT.fetch_add(1, Relaxed);
            continue;
        }
        recs.push(Rec { frame, id, from, to });
    }
}

/// Of a run `[a, b)` the span `[from, to)` of a copy of `[start, end)`
/// copies, the bytes on pages the span holds only in part (its first and
/// last page; what `Shadow::copy_stale` never notes as taken).
fn edge_bytes(a: usize, b: usize, from: usize, to: usize, start: usize, end: usize) -> usize {
    if a >= b || from >= to {
        return 0;
    }
    let partial = |page: usize| (page * PAGE).max(start) < from || ((page + 1) * PAGE).min(end) > to;
    let on = |page: usize| b.min((page + 1) * PAGE).saturating_sub(a.max(page * PAGE));
    let (first, last) = (from / PAGE, (to - 1) / PAGE);
    let mut bytes = if partial(first) { on(first) } else { 0 };
    if last != first && partial(last) {
        bytes += on(last);
    }
    bytes
}

/// Whether to look at this run of parts written since taken (one in 16).
pub(crate) fn sample_now() -> bool {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Relaxed).is_multiple_of(16)
}

/// Compares title memory `[at, at + held.len())` with what the window holds
/// there (`held`), 4 KiB at a time, before the refresh copies it.
pub(crate) fn sample(at: usize, held: &[u8]) {
    thread_local! {
        static TITLE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    const PART: usize = 4096;
    TITLE.with_borrow_mut(|title| {
        let mut same = 0u64;
        let mut off = 0;
        while off < held.len() {
            let n = PART.min(held.len() - off);
            title.resize(n, 0);
            // (Pages that are not there read as zeros.)
            crate::host::copy_mapped(title.as_mut_ptr(), (at + off) as *const u8, n, false);
            if title[..n] == held[off..off + n] {
                same += n as u64;
            }
            off += n;
        }
        SAMPLED[0].fetch_add(held.len() as u64, Relaxed);
        SAMPLED[1].fetch_add(same, Relaxed);
    });
}

/// What the ranges of one line copied: in all; each window's bytes once a
/// frame, summed; each title byte once a frame, summed; windows a frame,
/// summed; frames.
#[derive(Debug, Default, PartialEq, Eq)]
struct Tally {
    total: u64,
    per_window: u64,
    distinct: u64,
    windows: u64,
    frames: u64,
}

/// The bytes `ranges` (from, to; sorted by from) cover, each once.
fn union(ranges: impl Iterator<Item = (usize, usize)>) -> u64 {
    let (mut bytes, mut reached) = (0u64, 0usize);
    for (from, to) in ranges {
        let from = from.max(reached);
        if to > from {
            bytes += (to - from) as u64;
            reached = to;
        }
    }
    bytes
}

fn tally(recs: &mut [Rec]) -> Tally {
    let mut t = Tally { total: recs.iter().map(|r| (r.to - r.from) as u64).sum(), ..Tally::default() };
    // Per window and frame.
    recs.sort_unstable();
    for group in recs.chunk_by(|a, b| a.frame == b.frame && a.id == b.id) {
        t.per_window += union(group.iter().map(|r| (r.from, r.to)));
        t.windows += 1;
    }
    // Per frame, all windows.
    recs.sort_unstable_by_key(|r| (r.frame, r.from, r.to));
    for group in recs.chunk_by(|a, b| a.frame == b.frame) {
        t.distinct += union(group.iter().map(|r| (r.from, r.to)));
        t.frames += 1;
    }
    t
}

/// The ranges of frames before `now` taken out (those of `now` stay: the
/// frame is not over).
fn take_done(recs: &mut Vec<Rec>, now: u64) -> Vec<Rec> {
    let (done, open): (Vec<Rec>, Vec<Rec>) = recs.drain(..).partition(|r| r.frame < now);
    *recs = open;
    done
}

/// For the frame-rate line, beside "copies by kind": per frame, what was
/// copied into windows, how much of it was the same title bytes copied into
/// the same window again in the frame or into a second window, why, and of
/// the parts written since taken that were looked at, how many were as the
/// window held them. Said while [`on`] or [`keep_returned`], and once after
/// they went off.
pub(crate) fn line(frames: f64) {
    let made = [0, 1].map(|i| RETURNED[i].swap(0, Relaxed));
    let kept = [2, 3].map(|i| RETURNED[i].load(Relaxed));
    let cause = CAUSE.each_ref().map(|c| c.swap(0, Relaxed));
    let sampled = SAMPLED.each_ref().map(|c| c.swap(0, Relaxed));
    let left = RECS_LEFT.swap(0, Relaxed);
    let mut done = {
        let mut recs = RECS.lock().unwrap_or_else(|e| e.into_inner());
        take_done(&mut recs, crate::frame::current())
    };
    if !on() && !keep_returned() && done.is_empty() && cause.iter().all(|&c| c == 0) {
        return;
    }
    let t = tally(&mut done);
    let mb = |v: u64, n: f64| v as f64 / (1 << 20) as f64 / n.max(1.0);
    let n = t.frames as f64;
    let caused: u64 = cause.iter().sum();
    tracing::info!(
        "window copies per frame (VICTORY_WINDOW_COPIES=1), over {} frames: {:.1} MB into {:.0} windows, {:.1} MB of it distinct title \
         bytes; {:.1} MB the same window took again in the frame, {:.1} MB a second window took (title bytes in more than one window); \
         by cause, per frame of the line ({frames:.0}): {:.1} MB of all, new windows {:.1} MB, windows made again over memory let go in the \
         last minute {:.1} MB, ends of spans (pages held in part) {:.1} MB, written since taken {:.1} MB, not watched (whole) {:.1} MB; \
         of written parts sampled, {:.1} of {:.1} MB were as the window held them; {:.1} windows made again {:.1} MB per frame, \
         {} kept past the floor ({:.0} MB, VICTORY_WINDOW_KEEP_RETURNED={}); {left} ranges not counted",
        t.frames,
        mb(t.total, n),
        t.windows as f64 / n.max(1.0),
        mb(t.distinct, n),
        mb(t.total - t.per_window, n),
        mb(t.per_window - t.distinct, n),
        mb(caused, frames),
        mb(cause[Cause::New as usize], frames),
        mb(cause[Cause::Returned as usize], frames),
        mb(cause[Cause::Edge as usize], frames),
        mb(cause[Cause::Written as usize], frames),
        mb(cause[Cause::Whole as usize], frames),
        mb(sampled[1], frames),
        mb(sampled[0], frames),
        made[0] as f64 / frames.max(1.0),
        mb(made[1], frames),
        kept[0],
        mb(kept[1], 1.0),
        u8::from(keep_returned()),
    );
}

/// Windows let go lately: start, and end and when (ms).
static GONE: Mutex<BTreeMap<u64, (u64, u64)>> = Mutex::new(BTreeMap::new());

/// Notes the window `[start, start + len)` let go at `now` (ms).
pub(crate) fn let_go(start: u64, len: u64, now: u64) {
    let mut gone = GONE.lock().unwrap_or_else(|e| e.into_inner());
    note_gone(&mut gone, start, len, now);
}

fn note_gone(gone: &mut BTreeMap<u64, (u64, u64)>, start: u64, len: u64, now: u64) {
    const MOST: usize = 8192;
    if gone.len() >= MOST {
        gone.retain(|_, (_, at)| *at + RECENT_MS >= now);
    }
    let end = start + len;
    let entry = gone.entry(start).or_insert((end, now));
    *entry = (entry.0.max(end), now);
}

/// Whether a window made at `now` (ms) over `[start, start + len)` lies over
/// a window let go in the last minute (`longest`: no window is longer).
/// Counted for the line.
pub(crate) fn returning(start: u64, len: u64, now: u64, longest: u64) -> bool {
    let back = {
        let gone = GONE.lock().unwrap_or_else(|e| e.into_inner());
        over_gone(&gone, start, len, now, longest)
    };
    if back {
        RETURNED[0].fetch_add(1, Relaxed);
        RETURNED[1].fetch_add(len, Relaxed);
    }
    back
}

fn over_gone(gone: &BTreeMap<u64, (u64, u64)>, start: u64, len: u64, now: u64, longest: u64) -> bool {
    let end = start + len;
    gone.range(start.saturating_sub(longest)..end)
        .any(|(_, &(e, at))| e > start && at + RECENT_MS >= now)
}

/// Of `eligible` windows (when used, whether made again and used within
/// [`RETURNED_KEEP_MS`], bytes, the copy's identity; oldest first), those
/// that stay: the youngest made again first, until `most` bytes. A copy under
/// several entries counts once.
pub(crate) fn spared(eligible: &[(u64, bool, u64, usize)], most: u64) -> Vec<bool> {
    let mut out = vec![false; eligible.len()];
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0u64;
    for (i, &(_, young, len, id)) in eligible.iter().enumerate().rev() {
        if !young {
            continue;
        }
        if !seen.insert(id) {
            out[i] = true;
            continue;
        }
        if bytes + len > most {
            seen.remove(&id);
            continue;
        }
        bytes += len;
        out[i] = true;
    }
    out
}

/// Notes the windows a sweep kept past the floor (for the line).
pub(crate) fn kept(count: u64, bytes: u64) {
    // (Read first: at every submission, mostly the same.)
    if RETURNED[2].load(Relaxed) != count {
        RETURNED[2].store(count, Relaxed);
    }
    if RETURNED[3].load(Relaxed) != bytes {
        RETURNED[3].store(bytes, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::{PAGE, Rec, Tally, edge_bytes, note_gone, over_gone, spared, take_done, tally, union};
    use std::collections::BTreeMap;

    fn rec(frame: u64, id: u64, from: usize, to: usize) -> Rec {
        Rec { frame, id, from, to }
    }

    #[test]
    fn ranges_count_once_where_they_overlap() {
        assert_eq!(union(std::iter::empty()), 0);
        assert_eq!(union([(0, 10), (5, 20), (20, 30), (40, 41)].into_iter()), 31);
        assert_eq!(union([(0, 100), (10, 20)].into_iter()), 100);
    }

    #[test]
    fn copies_into_a_second_window_and_again_into_the_same_are_told_apart() {
        let mut recs = vec![
            // Frame 1: window 1 takes [0, 100) and [50, 150) (50 again);
            // window 2 takes [100, 200) (50 over window 1's).
            rec(1, 1, 0, 100),
            rec(1, 1, 50, 150),
            rec(1, 2, 100, 200),
            // Frame 2: window 1 takes [0, 100) again: not a duplicate of
            // frame 1's (the title wrote it again).
            rec(2, 1, 0, 100),
        ];
        let t = tally(&mut recs);
        assert_eq!(
            t,
            Tally {
                total: 100 + 100 + 100 + 100,
                per_window: 150 + 100 + 100,
                distinct: 200 + 100,
                windows: 3,
                frames: 2,
            }
        );
        // Same window again in the frame: total - per_window; second window:
        // per_window - distinct.
        assert_eq!(t.total - t.per_window, 50);
        assert_eq!(t.per_window - t.distinct, 50);
    }

    #[test]
    fn the_open_frame_stays_for_the_next_line() {
        let mut recs = vec![rec(3, 1, 0, 1), rec(4, 1, 0, 1), rec(5, 2, 0, 1)];
        let done = take_done(&mut recs, 5);
        assert_eq!(done, vec![rec(3, 1, 0, 1), rec(4, 1, 0, 1)]);
        assert_eq!(recs, vec![rec(5, 2, 0, 1)]);
    }

    #[test]
    fn only_pages_the_span_holds_in_part_are_ends() {
        let (start, end) = (10 * PAGE, 20 * PAGE);
        // A span on whole pages has no ends.
        assert_eq!(edge_bytes(12 * PAGE, 14 * PAGE, 12 * PAGE, 14 * PAGE, start, end), 0);
        // A span from 100 bytes into page 12 to 200 bytes into page 15: the
        // run over all of it has PAGE - 100 and 200 bytes of ends.
        let (from, to) = (12 * PAGE + 100, 15 * PAGE + 200);
        assert_eq!(edge_bytes(from, to, from, to, start, end), PAGE - 100 + 200);
        // A run on the middle pages only has none.
        assert_eq!(edge_bytes(13 * PAGE, 15 * PAGE, from, to, start, end), 0);
        // A span inside one page: all of it.
        assert_eq!(edge_bytes(12 * PAGE + 8, 12 * PAGE + 64, 12 * PAGE + 8, 12 * PAGE + 64, start, end), 56);
        // The copy's own ends cut a page: a span to the copy's end on a page
        // the copy holds in part is whole for the copy.
        let short_end = 15 * PAGE + 200;
        assert_eq!(edge_bytes(14 * PAGE, short_end, 14 * PAGE, short_end, start, short_end), 0);
        let short_start = 12 * PAGE + 100;
        assert_eq!(edge_bytes(short_start, 13 * PAGE, short_start, 13 * PAGE, short_start, end), 0);
    }

    #[test]
    fn a_window_over_one_let_go_lately_is_known() {
        let mut gone = BTreeMap::new();
        const MB: u64 = 1 << 20;
        note_gone(&mut gone, 4 * MB, MB, 1_000);
        // The same range, and one overlapping from below.
        assert!(over_gone(&gone, 4 * MB, MB, 2_000, 8 * MB));
        assert!(over_gone(&gone, 3 * MB, 2 * MB, 2_000, 8 * MB));
        // Touching only, or elsewhere.
        assert!(!over_gone(&gone, 5 * MB, MB, 2_000, 8 * MB));
        assert!(!over_gone(&gone, 3 * MB, MB, 2_000, 8 * MB));
        // A window from below that reaches over it, as long as `longest`.
        assert!(over_gone(&gone, 0, 6 * MB, 2_000, 8 * MB));
        // Over a minute later: not lately.
        assert!(!over_gone(&gone, 4 * MB, MB, 1_000 + super::RECENT_MS + 1, 8 * MB));
        // Let go again later: lately again, and the longer end kept.
        note_gone(&mut gone, 4 * MB, 2 * MB, 100_000);
        assert!(over_gone(&gone, 5 * MB, MB, 100_500, 8 * MB));
    }

    #[test]
    fn the_youngest_made_again_stay_up_to_the_most() {
        // (used, made again and young, bytes, id), oldest first.
        let eligible = [(1, true, 30, 1), (2, false, 50, 2), (3, true, 40, 3), (4, true, 40, 4)];
        assert_eq!(spared(&eligible, 100), vec![false, false, true, true]);
        assert_eq!(spared(&eligible, 110), vec![true, false, true, true]);
        assert_eq!(spared(&eligible, 0), vec![false; 4]);
        // One copy under two entries counts once.
        let twice = [(1, true, 60, 7), (2, true, 60, 7)];
        assert_eq!(spared(&twice, 60), vec![true, true]);
    }
}
