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
//!
//! `VICTORY_WINDOW_PART_TAKEN=1` (off by default, live the same way): a
//! window remembers, of a 64 KiB page a refresh's span holds only in part,
//! the 4 KiB parts it took and after which asking ([`PartTaken`]), so a
//! later refresh over them does not copy them again unless they were
//! written since. Without it such a page is noted as taken only once a span
//! holds all of it, and until then each refresh over any of it copies what
//! is written since the page was last taken whole, again and again.
//!
//! Why written parts are mostly as the window held them: title memory the
//! kernel cannot watch (views of physical pages, the runtime's table) is
//! watched by guards of 64 KiB, and a write anywhere in a block notes all
//! of it written (`crate::watch`'s `writes_of_views`, `Shard::parts_since`);
//! the line says how much of what was copied was noted so.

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

/// Whether windows skip the parts of span-end pages they took and nothing
/// wrote since (module docs). What the copy decides is the same whichever
/// way it was the moment before: the records are kept while this or [`on`]
/// is, and a record only ever lowers what is copied when it is right.
pub(crate) fn part_taken() -> bool {
    crate::asked_on!("VICTORY_WINDOW_PART_TAKEN")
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

/// Of the sampled 4 KiB pieces that were not as the window held them, their
/// bytes by how many of them differed: up to 16, 256, 2048, more.
static DIFFER: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Since the last line, of parts written since taken: bytes on pages noted
/// written whole (64 KiB guards, the runtime's table, or all 16 parts),
/// bytes on pages noted by 4 KiB parts; bytes on pages the window took
/// before that the span holds in part; and bytes of span-end parts a window
/// took before and nothing wrote since ([`PartTaken`]: left alone with
/// [`part_taken`], copied again without).
static WRITTEN: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The 4 KiB parts of a 64 KiB page.
pub(crate) const PARTS: usize = 16;
const PART: usize = PAGE / PARTS;

/// Of a window's 64 KiB page that refreshes' spans held only in part
/// (`Shadow::copy_stale`): the asking after which each 4 KiB part was taken
/// by such a span (0: not), and what the window's page-wide note
/// (`Shadow::copied`) was when they were. A record whose page note changed
/// since is not used: the page was taken whole, or its note was set by
/// other means, and the page note says it all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PartTaken {
    pub(crate) page: usize,
    pub(crate) base: u64,
    pub(crate) at: [u64; PARTS],
}

/// Of 64 KiB page `page`, the 4 KiB parts that `[from, to)` holds all of,
/// each cut to the copy `[start, end)` (a part outside the copy is in
/// neither).
pub(crate) fn parts_held(page: usize, from: usize, to: usize, start: usize, end: usize) -> u16 {
    (0..PARTS).fold(0, |m, k| {
        let (a, b) = ((page * PAGE + k * PART).max(start), (page * PAGE + (k + 1) * PART).min(end));
        if a < b && a >= from && b <= to { m | 1 << k } else { m }
    })
}

/// Of the parts `stale` of a page (its newest note `write`, its table stamp
/// `stamp`) that are to be copied as written after the window took the page
/// whole (after asking `taken`), those still to be copied given the parts'
/// record `at`: a part taken after an asking `t` newer than `taken` stays
/// only if it was written after `t`. Nothing was if neither the page's note
/// nor its stamp is newer than `t`; else as `since(t)` says (the parts
/// written after `t`, as `crate::watch::parts_written` gives them: all 16
/// for a page noted whole).
pub(crate) fn still_stale(
    stale: u16,
    taken: u64,
    write: u64,
    stamp: Option<u64>,
    at: &[u64; PARTS],
    mut since: impl FnMut(u64) -> u16,
) -> u16 {
    let mut out = stale;
    for (k, &t) in at.iter().enumerate() {
        if out >> k & 1 == 0 || t <= taken {
            continue;
        }
        let quiet = write <= t && stamp.is_none_or(|s| s <= t);
        if quiet || since(t) >> k & 1 == 0 {
            out &= !(1 << k);
        }
    }
    out
}

/// Notes in a page's record `at` that the parts `held` were taken after
/// asking `now`. When every part of the page that lies in the copy
/// (`in_copy`) has been taken so, the asking after which all of it was:
/// the page's own note may say it, and the record is done with.
pub(crate) fn took_parts(at: &mut [u64; PARTS], held: u16, in_copy: u16, now: u64) -> Option<u64> {
    for (k, t) in at.iter_mut().enumerate() {
        if held >> k & 1 != 0 {
            *t = (*t).max(now);
        }
    }
    let mut least = u64::MAX;
    for (k, &t) in at.iter().enumerate() {
        if in_copy >> k & 1 != 0 {
            if t == 0 {
                return None;
            }
            least = least.min(t);
        }
    }
    (least != u64::MAX).then_some(least)
}

/// Notes, of parts written since taken, `whole` bytes on pages noted
/// written whole and `parts` bytes on pages noted by parts.
pub(crate) fn note_written(whole: u64, parts: u64) {
    for (i, n) in [(0, whole), (1, parts)] {
        if n > 0 {
            WRITTEN[i].fetch_add(n, Relaxed);
        }
    }
}

/// Notes `bytes` of span-end parts a window took before and nothing wrote
/// since (left alone or copied again, [`part_taken`]).
pub(crate) fn note_spared(bytes: u64) {
    if bytes > 0 {
        WRITTEN[3].fetch_add(bytes, Relaxed);
    }
}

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

/// The ranges copied since the last line, by the thread that noted them (a
/// lock each: the refreshes of a submission run on many threads at once,
/// and one lock was taken by all of them at every refresh); at most
/// [`RECS_MOST`] in each.
static RECS: [Mutex<Vec<Rec>>; RECS_SHARDS] = [const { Mutex::new(Vec::new()) }; RECS_SHARDS];
const RECS_SHARDS: usize = 16;
const RECS_MOST: usize = 1 << 18;

/// The [`RECS`] of this thread.
fn recs_shard() -> &'static Mutex<Vec<Rec>> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    thread_local! {
        static SHARD: usize = NEXT.fetch_add(1, Relaxed) as usize % RECS_SHARDS;
    }
    &RECS[SHARD.with(|s| *s)]
}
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
    let mut known_ends = 0u64;
    for &(a, b, known) in runs {
        if known {
            bytes[Cause::Written as usize] += (b - a) as u64;
            known_ends += edge_bytes(a, b, from, to, start, end) as u64;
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
    if known_ends > 0 {
        WRITTEN[2].fetch_add(known_ends, Relaxed);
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
    let mut recs = recs_shard().lock().unwrap_or_else(|e| e.into_inner());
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

/// Whether to look at this run of parts written since taken (one in 16, by
/// a count of the thread's own: one count for all threads was a cache line
/// they all wrote at every run).
pub(crate) fn sample_now() -> bool {
    thread_local! {
        static N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    N.with(|n| {
        let at = n.get();
        n.set(at.wrapping_add(1));
        at.is_multiple_of(16)
    })
}

/// The [`DIFFER`] slot of a 4 KiB piece with `n` bytes not as held.
fn differ_slot(n: usize) -> usize {
    match n {
        0..=16 => 0,
        17..=256 => 1,
        257..=2048 => 2,
        _ => 3,
    }
}

/// Compares title memory `[at, at + held.len())` with what the window holds
/// there (`held`), 4 KiB at a time from `at`, before the refresh copies it.
/// Title memory is read up to 256 KiB at a time (it was read 4 KiB at a
/// time, a kernel copy each).
pub(crate) fn sample(at: usize, held: &[u8]) {
    thread_local! {
        static TITLE: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    const READ: usize = 64 * PART;
    TITLE.with_borrow_mut(|title| {
        let mut same = 0u64;
        let mut differ = [0u64; 4];
        let mut off = 0;
        while off < held.len() {
            let n = READ.min(held.len() - off);
            title.resize(n, 0);
            // (Pages that are not there read as zeros.)
            crate::host::copy_mapped(title.as_mut_ptr(), (at + off) as *const u8, n, false);
            let (same_here, differ_here) = compare_pieces(&title[..n], &held[off..off + n]);
            same += same_here;
            differ.iter_mut().zip(differ_here).for_each(|(d, n)| *d += n);
            off += n;
        }
        SAMPLED[0].fetch_add(held.len() as u64, Relaxed);
        SAMPLED[1].fetch_add(same, Relaxed);
        for (d, n) in DIFFER.iter().zip(differ) {
            if n > 0 {
                d.fetch_add(n, Relaxed);
            }
        }
    });
}

/// Of `title` and `held` (as long), 4 KiB pieces from the first byte on:
/// the bytes of pieces alike, and those of the others by [`differ_slot`].
fn compare_pieces(title: &[u8], held: &[u8]) -> (u64, [u64; 4]) {
    let (mut same, mut differ) = (0u64, [0u64; 4]);
    for (t, h) in title.chunks(PART).zip(held.chunks(PART)) {
        if t == h {
            same += t.len() as u64;
        } else {
            let n = t.iter().zip(h).filter(|(a, b)| a != b).count();
            differ[differ_slot(n)] += t.len() as u64;
        }
    }
    (same, differ)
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
    let differ = DIFFER.each_ref().map(|c| c.swap(0, Relaxed));
    let written = WRITTEN.each_ref().map(|c| c.swap(0, Relaxed));
    let left = RECS_LEFT.swap(0, Relaxed);
    let now = crate::frame::current();
    let mut done = Vec::new();
    for shard in &RECS {
        let mut recs = shard.lock().unwrap_or_else(|e| e.into_inner());
        if !recs.is_empty() {
            done.append(&mut take_done(&mut recs, now));
        }
    }
    let parting = part_taken();
    if !on() && !keep_returned() && !parting && done.is_empty() && cause.iter().all(|&c| c == 0) && written[3] == 0 {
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
         {} kept past the floor ({:.0} MB, VICTORY_WINDOW_KEEP_RETURNED={}); {left} ranges not counted; \
         written since taken by how it was noted: {:.1} MB on pages noted written whole (64 KiB guards, the runtime's table, or all 16 \
         parts), {:.1} MB by 4 KiB parts; {:.1} MB of it on pages taken before that the span holds in part; span-end parts taken before \
         and not written since {:.1} MB ({} with VICTORY_WINDOW_PART_TAKEN={}); of sampled 4 KiB pieces not as held, by bytes that \
         differed: up to 16 {:.2} MB, 17-256 {:.2} MB, 257-2048 {:.2} MB, more {:.2} MB",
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
        mb(written[0], frames),
        mb(written[1], frames),
        mb(written[2], frames),
        mb(written[3], frames),
        if parting { "left alone" } else { "copied again" },
        u8::from(parting),
        mb(differ[0], frames),
        mb(differ[1], frames),
        mb(differ[2], frames),
        mb(differ[3], frames),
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
    fn parts_held_are_those_the_span_holds_all_of_in_the_copy() {
        use super::{PART, parts_held};
        let page = 10;
        let at = |part: usize| page * PAGE + part * PART;
        // The whole page, a copy over it.
        assert_eq!(parts_held(page, at(0), at(16), at(0), at(16)), u16::MAX);
        // Parts 2-5, and a span that cuts parts 1 and 6.
        assert_eq!(parts_held(page, at(2), at(6), 0, usize::MAX), 0b11_1100);
        assert_eq!(parts_held(page, at(1) + 1, at(6) + 1, 0, usize::MAX), 0b11_1100);
        // The copy begins in part 3: part 3 is its piece in the copy, and the
        // parts before it are in neither.
        assert_eq!(parts_held(page, at(3) + 100, at(5), at(3) + 100, usize::MAX), 0b1_1000);
        assert_eq!(parts_held(page, at(0), at(16), at(3) + 100, usize::MAX), !0b111);
    }

    #[test]
    fn a_part_taken_after_its_last_write_is_not_stale() {
        use super::still_stale;
        let mut at = [0u64; 16];
        at[1] = 20;
        at[2] = 8;
        let never = |_: u64| -> u16 { panic!("not asked") };
        // Taken whole at 10, written at 15; part 1 taken at 20: clean; part
        // 2 at 8 (before the page was): as the page says.
        assert_eq!(still_stale(0b111, 10, 15, None, &at, never), 0b101);
        // Written at 25: by what the parts noted say.
        assert_eq!(still_stale(0b111, 10, 25, None, &at, |t| if t == 20 { 0b1 } else { u16::MAX }), 0b101);
        assert_eq!(still_stale(0b111, 10, 25, None, &at, |_| u16::MAX), 0b111);
        // A stamp after the part was taken.
        assert_eq!(still_stale(0b111, 10, 15, Some(21), &at, |_| u16::MAX), 0b111);
        // A part not to copy anyway stays out.
        assert_eq!(still_stale(0b100, 10, 15, None, &at, never), 0b100);
    }

    #[test]
    fn a_page_whose_parts_were_all_taken_is_taken_as_of_the_oldest() {
        use super::took_parts;
        let mut at = [0u64; 16];
        assert_eq!(took_parts(&mut at, 0x00ff, u16::MAX, 7), None);
        assert_eq!(took_parts(&mut at, 0x0f00, u16::MAX, 9), None);
        // Newer askings only raise a part.
        assert_eq!(took_parts(&mut at, 0x0001, u16::MAX, 3), None);
        assert_eq!(at[0], 7);
        assert_eq!(took_parts(&mut at, 0xf000, u16::MAX, 12), Some(7));
        // Only the parts in the copy count.
        let mut at = [0u64; 16];
        assert_eq!(took_parts(&mut at, 0b110, 0b110, 4), Some(4));
    }

    #[test]
    fn sampled_pieces_are_told_by_how_much_differs() {
        use super::{PART, compare_pieces};
        let held = vec![0u8; 4 * PART + 100];
        let mut title = held.clone();
        title[PART + 3] = 1; // 1 byte
        title[2 * PART..2 * PART + 300].fill(1); // 300 bytes
        title[4 * PART + 50] = 1; // the short last piece, 1 byte
        let (same, differ) = compare_pieces(&title, &held);
        assert_eq!(same, 2 * PART as u64);
        assert_eq!(differ, [PART as u64 + 100, 0, PART as u64, 0]);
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
