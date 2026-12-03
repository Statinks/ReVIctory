//! How long the slot locks (`descriptor::host` `Made`) and the shards of the
//! queue of textures picked by index are held, by the line of the code that
//! took them (`VICTORY_LOCK_HOLDS=1`; off unless set).
//!
//! Run 104406 (2026-11-30, RX 9070 XT, entry 1 in the densest area): the
//! translating threads waited 42.7 ms a frame (all of them) for slot locks and
//! 10.2 ms for the texture shards, 60 and 72 waits a frame, up to 12.7 ms
//! each: few waits, long ones, so whoever holds them does slow work under
//! them. The waits say who waited; this says who held, and doing what
//! ([`Part`]).

use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

/// Whether holds are timed.
#[inline]
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_LOCK_HOLDS").is_some_and(|v| v == "1"))
}

/// Which lock.
#[derive(Clone, Copy)]
pub(crate) enum Which {
    Slot = 0,
    TextureShard = 1,
}

/// The places of the code that hold a lock: the line (and which lock) as
/// key, with times, microseconds and the longest. Taken by CAS on the key;
/// a full table counts the rest as line 0.
const PLACES: usize = 64;
static KEYS: [AtomicU64; PLACES] = [const { AtomicU64::new(0) }; PLACES];
static SUMS: [[AtomicU64; 3]; PLACES] = [const { [const { AtomicU64::new(0) }; 3] }; PLACES];

fn place(key: u64) -> usize {
    let start = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58) as usize;
    for step in 0..PLACES {
        let i = (start + step) % PLACES;
        match KEYS[i].compare_exchange(0, key, Relaxed, Relaxed) {
            Ok(_) => return i,
            Err(k) if k == key => return i,
            Err(_) => {}
        }
    }
    0
}

fn add(sums: &[AtomicU64; 3], us: u64) {
    sums[0].fetch_add(1, Relaxed);
    sums[1].fetch_add(us, Relaxed);
    sums[2].fetch_max(us, Relaxed);
}

/// A lock held, timed from when it was taken until it is let go.
pub(crate) struct Held<G> {
    guard: G,
    since: Option<(u64, Instant)>,
}

impl<G> Held<G> {
    /// `guard` just taken at `line` of `which` lock.
    #[inline]
    pub(crate) fn new(guard: G, which: Which, line: u32) -> Self {
        let since = on().then(|| ((which as u64) << 32 | u64::from(line) | 1 << 40, Instant::now()));
        Held { guard, since }
    }
}

impl<G> Drop for Held<G> {
    fn drop(&mut self) {
        if let Some((key, since)) = self.since {
            add(&SUMS[place(key)], since.elapsed().as_micros() as u64);
        }
    }
}

impl<G: std::ops::Deref> std::ops::Deref for Held<G> {
    type Target = G::Target;
    fn deref(&self) -> &G::Target {
        &self.guard
    }
}

impl<G: std::ops::DerefMut> std::ops::DerefMut for Held<G> {
    fn deref_mut(&mut self) -> &mut G::Target {
        &mut self.guard
    }
}

/// Parts of the work done under a slot lock, timed on their own.
#[derive(Clone, Copy)]
pub(crate) enum Part {
    /// `keep_safely`: a moved texture's bytes read at both places.
    KeepSafely = 0,
    /// `keep_other`.
    KeepOther = 1,
    /// `known_now`: whether a buffer's or texture's memory is there.
    KnownNow = 2,
    /// `note_buffer`: the stale views of the memory a view describes.
    NoteBuffer = 3,
    /// `made_view_keep`: the host view made (and what it keeps).
    MadeView = 4,
    /// `neutral_for`: the stand-in.
    Neutral = 5,
    /// `unmake_stale` (after the lock: the stale slots, a lock at a time).
    UnmakeStale = 6,
    /// `begun_before` under the lock: asked there, or the answer asked
    /// before it taken (`VICTORY_BEGUN_AHEAD`).
    BegunBefore = 7,
}

const PART_NAMES: [&str; 8] =
    ["keep_safely", "keep_other", "known_now", "note_buffer", "made_view_keep", "neutral_for", "unmake_stale", "begun_before"];
static PARTS: [[AtomicU64; 3]; 8] = [const { [const { AtomicU64::new(0) }; 3] }; 8];

/// Times the scope it lives in as `part`, when holds are timed.
pub(crate) struct PartTimer(Option<(usize, Instant)>);

impl PartTimer {
    #[inline]
    pub(crate) fn new(part: Part) -> Self {
        PartTimer(on().then(|| (part as usize, Instant::now())))
    }
}

impl Drop for PartTimer {
    fn drop(&mut self) {
        if let Some((i, since)) = self.0 {
            add(&PARTS[i], since.elapsed().as_micros() as u64);
        }
    }
}

/// For the frame-rate line: the places that held the locks longest, and the
/// parts, per frame.
pub(crate) fn line(frames: f64) {
    if !on() || frames <= 0.0 {
        return;
    }
    let mut places: Vec<(u64, u64, u64, u64)> = Vec::new();
    for i in 0..PLACES {
        let key = KEYS[i].load(Relaxed);
        let s = &SUMS[i];
        let (n, us, most) = (s[0].swap(0, Relaxed), s[1].swap(0, Relaxed), s[2].swap(0, Relaxed));
        if n > 0 {
            places.push((key, n, us, most));
        }
    }
    places.sort_by(|a, b| b.2.cmp(&a.2));
    let name = |key: u64| if (key >> 32) & 0xff == Which::Slot as u64 { "slot" } else { "texture shard" };
    let places: Vec<String> = places
        .iter()
        .take(10)
        .map(|&(key, n, us, most)| {
            format!(
                "{} lock at line {}: {:.1} holds {:.2} ms, the longest {:.1} ms",
                name(key),
                key as u32,
                n as f64 / frames,
                us as f64 / 1000.0 / frames,
                most as f64 / 1000.0
            )
        })
        .collect();
    let parts: Vec<String> = PARTS
        .iter()
        .zip(PART_NAMES)
        .filter_map(|(s, name)| {
            let (n, us, most) = (s[0].swap(0, Relaxed), s[1].swap(0, Relaxed), s[2].swap(0, Relaxed));
            (n > 0).then(|| format!("{name} {:.1} in {:.2} ms (longest {:.1} ms)", n as f64 / frames, us as f64 / 1000.0 / frames, most as f64 / 1000.0))
        })
        .collect();
    tracing::info!(
        "lock holds per frame, all threads, by the line that took them (VICTORY_LOCK_HOLDS): {}; parts done under the slot locks: {}",
        places.join(", "),
        parts.join(", ")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_kept_apart_and_found_again() {
        let a = place(1 << 40 | 123);
        let b = place(1 << 40 | 456);
        assert_ne!(a, b);
        assert_eq!(place(1 << 40 | 123), a);
    }
}
