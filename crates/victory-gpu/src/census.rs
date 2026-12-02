//! Where the bytes refreshes copy lie in the title's address space
//! (`VICTORY_MAP_CENSUS=1`, read by `victory-hle`'s `xmem::soft::census`):
//! the title's reservations are named here by the memory side, and each
//! copy of title memory into a copy of ours ([`crate::shadow`]'s
//! `count_copy`) is added to the reservation its copy begins in. Counts
//! only; nothing is decided by them. Off (one load of a flag per copy)
//! until the memory side names ranges.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Ranges counted apart, at most; what lies in none is counted together.
const MOST: usize = 24;

static ON: AtomicBool = AtomicBool::new(false);
static RANGES: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());
/// Bytes copied since the last taking, by range (the last: in none) and by
/// kind of copy: in the card's memory, a title buffer's in the PC's memory,
/// a window outside buffers.
static COPIED: [[AtomicU64; 3]; MOST + 1] = [const { [const { AtomicU64::new(0) }; 3] }; MOST + 1];

fn take(i: usize) -> [u64; 3] {
    std::array::from_fn(|k| COPIED[i][k].swap(0, Relaxed))
}

/// Names the ranges (base, bytes) copies are counted by from now on, and
/// gives what was counted since the last call: each range of before with its
/// bytes by kind (card memory, title buffers, windows), and last, as range
/// `(0, 0)`, what lay in none.
pub fn census_ranges(ranges: &[(usize, usize)]) -> Vec<((usize, usize), [u64; 3])> {
    let mut held = RANGES.write().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<((usize, usize), [u64; 3])> = held.iter().enumerate().map(|(i, r)| (*r, take(i))).collect();
    out.push(((0, 0), take(MOST)));
    *held = ranges.iter().copied().take(MOST).collect();
    ON.store(true, Relaxed);
    out
}

/// A refresh copied `bytes` into a copy of ours that begins at `at` in
/// title memory; `kind`: 0 in the card's memory, 1 a title buffer's, 2 a
/// window outside buffers.
#[inline]
pub(crate) fn copied(at: usize, bytes: usize, kind: usize) {
    if !ON.load(Relaxed) {
        return;
    }
    let held = RANGES.read().unwrap_or_else(|e| e.into_inner());
    let i = held.iter().position(|&(base, len)| at >= base && at - base < len).unwrap_or(MOST);
    COPIED[i][kind.min(2)].fetch_add(bytes as u64, Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_counted_by_the_range_they_begin_in() {
        census_ranges(&[(0x1000, 0x1000), (0x4000, 0x2000)]);
        copied(0x1800, 10, 2);
        copied(0x5fff, 7, 1);
        copied(0x6000, 3, 2);
        copied(0x0fff, 4, 0);
        let got = census_ranges(&[]);
        assert_eq!(got[0], ((0x1000, 0x1000), [0, 0, 10]));
        assert_eq!(got[1], ((0x4000, 0x2000), [0, 7, 0]));
        // What lay in no range is last (other tests' copies may be in it too).
        assert_eq!(got[2].0, (0, 0));
        assert!(got[2].1[0] >= 4 && got[2].1[2] >= 3);
        // Taken: no range is named any more.
        assert_eq!(census_ranges(&[]).len(), 1);
    }
}
