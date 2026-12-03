//! Where the bytes refreshes copy lie in the title's address space
//! (`VICTORY_MAP_CENSUS=1`, read by `victory-hle`'s `xmem::soft::census`):
//! the title's reservations are named here by the memory side, and each
//! copy of title memory into a copy of ours ([`crate::shadow`]'s
//! `count_copy`) is added to the reservation its copy begins in. Counts
//! only; nothing is decided by them. Off (one load of a flag per copy)
//! until the memory side names ranges; on, a copy takes no lock (the first
//! census took one shared lock per copy, and the drive it ran in was slow).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Ranges counted apart, at most; what lies in none is counted together.
const MOST: usize = 24;

/// Counters a thread adds to are one of this many sets, by thread, each on
/// cache lines of its own: a copy then takes no lock and writes no line
/// another list thread writes.
const SHARDS: usize = 16;

static ON: AtomicBool = AtomicBool::new(false);
/// The ranges named (base, bytes) and how many of them there are. Changed
/// only by [`census_ranges`], and only when the title's reservations
/// changed: the count is 0 while they are rewritten, so that a copy counted
/// meanwhile is counted as in none, never by half a range.
static RANGES: [[AtomicUsize; 2]; MOST] = [const { [const { AtomicUsize::new(0) }; 2] }; MOST];
static NAMED: AtomicUsize = AtomicUsize::new(0);

/// Bytes copied since the last taking, by range (the last: in none) and by
/// kind of copy: in the card's memory, a title buffer's in the PC's memory,
/// a window outside buffers.
#[repr(align(128))]
struct Counts([[AtomicU64; 3]; MOST + 1]);
static COPIED: [Counts; SHARDS] = [const { Counts([const { [const { AtomicU64::new(0) }; 3] }; MOST + 1]) }; SHARDS];

fn shard() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static MINE: usize = NEXT.fetch_add(1, Relaxed) % SHARDS;
    }
    MINE.with(|m| *m)
}

/// Writes into title memory the layer learnt of since the last taking, by
/// range and kind: 0 guard faults that opened a block (a first write to a
/// 64 KiB block one of our copies lies over), 1 writes done for the writer
/// by `crate::titlewrite`, 2 bytes written through views of the runtime's
/// own and told (file reads into physical pages), 3 bytes of reads to
/// plain addresses told.
#[repr(align(128))]
struct Writes([[AtomicU64; 4]; MOST + 1]);
static WROTE: [Writes; SHARDS] = [const { Writes([const { [const { AtomicU64::new(0) }; 4] }; MOST + 1]) }; SHARDS];

fn range_of(at: usize) -> usize {
    let named = NAMED.load(Relaxed).min(MOST);
    RANGES[..named]
        .iter()
        .position(|r| {
            let base = r[0].load(Relaxed);
            at >= base && at - base < r[1].load(Relaxed)
        })
        .unwrap_or(MOST)
}

/// A write at `at` in title memory of `kind` (see [`WROTE`]), `n` of it.
#[inline]
pub(crate) fn wrote(at: usize, kind: usize, n: u64) {
    if ON.load(Relaxed) {
        WROTE[shard()].0[range_of(at)][kind.min(3)].fetch_add(n, Relaxed);
    }
}

fn take_writes(i: usize) -> [u64; 4] {
    std::array::from_fn(|k| WROTE.iter().map(|c| c.0[i][k].swap(0, Relaxed)).sum())
}

fn take(i: usize) -> [u64; 3] {
    std::array::from_fn(|k| COPIED.iter().map(|c| c.0[i][k].swap(0, Relaxed)).sum())
}

/// Names the ranges (base, bytes) copies are counted by from now on, and
/// gives what was counted since the last call: each range of before with its
/// bytes by kind (card memory, title buffers, windows), and last, as range
/// `(0, 0)`, what lay in none; with each, the writes learnt of there
/// ([`wrote`]'s kinds). (One caller at a time: the census.)
pub fn census_ranges(ranges: &[(usize, usize)]) -> Vec<((usize, usize), [u64; 3], [u64; 4])> {
    let before: Vec<(usize, usize)> =
        RANGES[..NAMED.load(Relaxed)].iter().map(|r| (r[0].load(Relaxed), r[1].load(Relaxed))).collect();
    let mut out: Vec<((usize, usize), [u64; 3], [u64; 4])> = before.iter().enumerate().map(|(i, r)| (*r, take(i), take_writes(i))).collect();
    out.push(((0, 0), take(MOST), take_writes(MOST)));
    let ranges = &ranges[..ranges.len().min(MOST)];
    if ranges != before {
        NAMED.store(0, Relaxed);
        for (slot, r) in RANGES.iter().zip(ranges) {
            slot[0].store(r.0, Relaxed);
            slot[1].store(r.1, Relaxed);
        }
        NAMED.store(ranges.len(), Relaxed);
    }
    ON.store(true, Relaxed);
    out
}

/// A refresh copied `bytes` into a copy of ours that begins at `at` in
/// title memory; `kind`: 0 in the card's memory, 1 a title buffer's, 2 a
/// window outside buffers. No lock: loads of the ranges and one add to
/// this thread's counters.
#[inline]
pub(crate) fn copied(at: usize, bytes: usize, kind: usize) {
    if !ON.load(Relaxed) {
        return;
    }
    let i = range_of(at);
    COPIED[shard()].0[i][kind.min(2)].fetch_add(bytes as u64, Relaxed);
}

/// Whether the census counts (`VICTORY_MAP_CENSUS=1`, after its first line).
#[inline]
pub(crate) fn on() -> bool {
    ON.load(Relaxed)
}

/// A part of title memory the windows' copies are sampled by: 4 KiB.
pub(crate) const PART: usize = 4096;

/// Whether the part at `at` is one of the sampled: the fourth and the twelfth
/// 4 KiB of each 64 KiB page, an eighth of the bytes. By the place within
/// the page, so that a physical page shown at another address is sampled at
/// the same parts.
#[inline]
pub(crate) fn sampled(at: usize) -> bool {
    at % PART == 0 && matches!((at >> 12) & 15, 3 | 11)
}

/// How many contents are remembered (a newer one with the same place in the
/// table replaces an older: then an old content copied again is counted as
/// new, never the other way).
const SEEN: usize = 1 << 18;
/// For each remembered content, its hash (0: none) and the address it was
/// last copied from, in parts.
static SEEN_HASH: [AtomicU64; SEEN] = [const { AtomicU64::new(0) }; SEEN];
static SEEN_AT: [AtomicU64; SEEN] = [const { AtomicU64::new(0) }; SEEN];
/// Sampled parts the windows copied since the last taking: all of them, those
/// whose bytes a window copied before from the same address, from another
/// address, and those all zeros (counted in neither).
static SAME: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn hash_of(part: &[u8]) -> Option<u64> {
    let (mut h, mut any) = (0x9E37_79B9_7F4A_7C15u64, 0u64);
    for word in part.chunks_exact(8) {
        let w = u64::from_le_bytes(word.try_into().unwrap());
        any |= w;
        h = (h ^ w).wrapping_mul(0xFF51_AFD7_ED55_8CCD).rotate_left(29);
    }
    (any != 0).then_some((h ^ (h >> 32)).max(1))
}

/// A window's copy took the sampled part at `at` in title memory, whose
/// bytes are `part` now. Counts whether the same bytes were copied by a
/// window before (how much of the copying a copy kept by physical page,
/// taken once per change, would not do).
pub(crate) fn window_took(at: usize, part: &[u8]) {
    SAME[0].fetch_add(1, Relaxed);
    let Some(hash) = hash_of(part) else {
        SAME[3].fetch_add(1, Relaxed);
        return;
    };
    let slot = (hash >> 20) as usize % SEEN;
    let part_at = (at / PART) as u64;
    if SEEN_HASH[slot].swap(hash, Relaxed) == hash {
        let k = if SEEN_AT[slot].swap(part_at, Relaxed) == part_at { 1 } else { 2 };
        SAME[k].fetch_add(1, Relaxed);
    } else {
        SEEN_AT[slot].store(part_at, Relaxed);
    }
}

/// Nanoseconds the sampling took since the last taking, and the samplings
/// left out because it had taken [`BUDGET_NS`] by then.
static SAMPLING: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// The sampling's time between two takings (ten seconds apart) at most:
/// 300 ms on all threads together. (The first drive with it, 035625, ran at
/// 80-115 ms of copies a frame against 15: the sampling read the copies' own
/// memory back, at about 90 us a part. It reads the title's now, and stays
/// timed and bounded. With samplings left out the shares are wrong as well:
/// a part counts as copied before only if its earlier copy was sampled.)
const BUDGET_NS: u64 = 300_000_000;

/// Whether a sampling may run now; if not it is counted as left out.
#[inline]
pub(crate) fn sampling_allowed() -> bool {
    if SAMPLING[0].load(Relaxed) < BUDGET_NS {
        return true;
    }
    SAMPLING[1].fetch_add(1, Relaxed);
    false
}

/// A sampling took `ns`.
#[inline]
pub(crate) fn sampling_took(ns: u64) {
    SAMPLING[0].fetch_add(ns, Relaxed);
}

/// Since the last call, bytes the windows' copies took, estimated from the
/// sampled eighth: all, those whose bytes a window had copied before from
/// the same address, from another address, and those all zeros; then the
/// nanoseconds the sampling took and the samplings left out for its budget
/// (with any left out, the bytes are too few and only their shares count).
pub fn census_same() -> [u64; 6] {
    std::array::from_fn(|k| if k < 4 { SAME[k].swap(0, Relaxed) * 8 * PART as u64 } else { SAMPLING[k - 4].swap(0, Relaxed) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_a_window_copied_before_are_told_from_new_ones_and_zeros() {
        // (The counters are the process's: other tests copy no windows with the census on.)
        assert!(sampled(0x7_0000_3000) && sampled(0x7_0001_b000));
        assert!(!sampled(0x7_0000_4000) && !sampled(0x7_0000_3008));
        let (a, b, zeros) = ([7u8; PART], [9u8; PART], [0u8; PART]);
        census_same();
        window_took(0x7_0000_3000, &a); // new
        window_took(0x7_0000_3000, &a); // the same bytes from the same address
        window_took(0x7_0010_3000, &a); // the same bytes from another address
        window_took(0x7_0000_b000, &b); // new
        window_took(0x7_0020_3000, &zeros);
        let unit = 8 * PART as u64;
        assert_eq!(census_same()[..4], [5 * unit, unit, unit, unit]);
        assert_eq!(census_same()[..4], [0; 4]);
        // The sampling's time is bounded between two takings.
        assert!(sampling_allowed());
        sampling_took(BUDGET_NS);
        assert!(!sampling_allowed());
        let got = census_same();
        assert!(got[4] >= BUDGET_NS && got[5] >= 1);
        assert!(sampling_allowed());
    }

    #[test]
    fn copies_are_counted_by_the_range_they_begin_in() {
        census_ranges(&[(0x1000, 0x1000), (0x4000, 0x2000)]);
        copied(0x1800, 10, 2);
        copied(0x5fff, 7, 1);
        copied(0x6000, 3, 2);
        copied(0x0fff, 4, 0);
        wrote(0x4100, 0, 2);
        wrote(0x4100, 2, 65536);
        let got = census_ranges(&[]);
        assert_eq!((got[0].0, got[0].1), ((0x1000, 0x1000), [0, 0, 10]));
        assert_eq!((got[1].0, got[1].1), ((0x4000, 0x2000), [0, 7, 0]));
        assert_eq!(got[1].2, [2, 0, 65536, 0]);
        // What lay in no range is last (other tests' copies may be in it too).
        assert_eq!(got[2].0, (0, 0));
        assert!(got[2].1[0] >= 4 && got[2].1[2] >= 3);
        // Taken: no range is named any more.
        assert_eq!(census_ranges(&[]).len(), 1);
    }
}
