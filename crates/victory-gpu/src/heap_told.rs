//! The pass over the heap's buffer views (`crate::draw`), told only
//! (`VICTORY_HEAP_TOLD_ONLY=1`, off by default; with `VICTORY_AB` or the
//! bench's `set` on and off while the title runs).
//!
//! What the pass does without it: the slots whose buffer view was written
//! since the pass before are looked at (their view found, the host slot made,
//! the copy and range it reads noted), and besides them a sixteenth of all
//! the slots that hold a buffer view, so that each is looked at again every
//! sixteen passes whatever was written. That sixteenth is most of the slots
//! looked at where little is written (15,500 of 16,400 a pass in a long
//! session), and it is not there for the title's writes: every write of a
//! slot that is made comes by `HostHeap::note_buffer`, which names the slot
//! among the changed ones. It is there for what changes with no write:
//!
//! * a view of a resource the title released reads nothing from then on, and
//!   its range should go;
//! * a slot a draw's table held is the draw's to make while it does, and the
//!   pass's once no table has read it for some frames;
//! * a slot whose memory had no host copy when it was looked at has one later.
//!
//! With the switch the pass asks each slot of its sixteenth cheap questions
//! in place of the whole look ([`pick`]): whether it has a range, whether a
//! draw's table holds it now, and whether it is still made from the record
//! the title has there, that record being live (`HostHeap::made_from`:
//! twelve bytes of title memory and two atomic loads; no view is fetched, no
//! host copy looked up). A slot with a range, in no table, made from its live
//! record is left alone; any other is looked at as before, which covers the
//! three cases above.
//!
//! What it gives up: a slot whose record and range are as they were, and
//! whose look would find another copy or range all the same. Nothing we know
//! of does that without unmaking the slot (`HostHeap::unmake_showing`, after
//! which the slot is not made from its record), but it is not proven, hence
//! the check ([`check_every`]): in diagnostics builds, one pass in so many
//! looks at all the slots of a sixteenth as a pass without the switch does
//! (another sixteenth each time, [`check_part`]), and each slot the questions
//! would have left alone whose look differs from what was kept is counted
//! and named ([`Verdict::Gone`], [`Verdict::Moved`]). A check costs what a
//! pass costs without the switch, so with the default period a slot is
//! checked every 256 passes for a sixteenth of what the switch saves;
//! `VICTORY_HEAP_TOLD_CHECK=1` checks every slot every sixteen passes, at
//! the old cost. A run with the switch on whose line says 0 slots read stale
//! is what makes it trusted.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether the pass looks only at the slots it was told of, and at those of
/// its sixteenth the questions do not vouch for.
pub(crate) fn on() -> bool {
    const NAME: &str = "VICTORY_HEAP_TOLD_ONLY";
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick(NAME) {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(NAME).is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!(
                "the pass over the heap's buffer views looks only at the slots told of (VICTORY_HEAP_TOLD_ONLY=1); every {} passes at all of a sixteenth of them, in diagnostics builds (VICTORY_HEAP_TOLD_CHECK)",
                check_every()
            );
        }
        on
    })
}

/// Passes between two checks (`VICTORY_HEAP_TOLD_CHECK`, 16; 0: none). Only
/// diagnostics builds check.
pub(crate) fn check_every() -> u64 {
    static EVERY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *EVERY.get_or_init(|| parse_every(std::env::var("VICTORY_HEAP_TOLD_CHECK").ok().as_deref()))
}

fn parse_every(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse().ok()).unwrap_or(16)
}

/// The part (of `parts`) that pass number `pass` checks, if it is a check:
/// one pass in `every`, each with the part after the last one's, whatever
/// `every` is (the pass's own part would be the same one every time where
/// `every` is a multiple of `parts`).
pub(crate) fn check_part(pass: u64, every: u64, parts: u64) -> Option<u64> {
    (cfg!(feature = "diagnostics") && every != 0 && parts != 0 && pass != 0 && pass % every == 0).then(|| pass / every % parts)
}

/// Of `part` (this pass's sixteenth of the slots that hold a buffer view),
/// the slots to look at: those `quiet` does not vouch for. With them, how
/// many it vouched for.
pub(crate) fn pick(part: Vec<u32>, quiet: impl Fn(u32) -> bool) -> (Vec<u32>, u64) {
    let all = part.len();
    let look: Vec<u32> = part.into_iter().filter(|&slot| !quiet(slot)).collect();
    let left = (all - look.len()) as u64;
    (look, left)
}

/// What a check found of a slot no write told of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// What was kept.
    Same,
    /// Another thing than was kept, in a slot the questions do not vouch
    /// for: its turn in the sixteenths would have found it.
    Late,
    /// A range kept for a slot that reads no copy any more, and the questions
    /// vouched for it: a copy is refreshed for nothing.
    Gone,
    /// Another copy or range than was kept, and the questions vouched for it:
    /// the copy the slot reads now would not have been refreshed.
    Moved,
}

/// The verdict on a slot: `kept` is what the pass had of it and `found` what
/// the look gives (a copy's identity, from, to), `quiet` whether the
/// questions vouched for it before the look.
pub(crate) fn verdict(kept: Option<(usize, u64, u64)>, found: Option<(usize, u64, u64)>, quiet: bool) -> Verdict {
    if kept == found {
        Verdict::Same
    } else if !quiet {
        Verdict::Late
    } else if found.is_none() {
        Verdict::Gone
    } else {
        Verdict::Moved
    }
}

/// Since the last line: slots the questions vouched for, slots of the
/// sixteenth looked at for want of that, checks, slots the checks looked at.
static PASSED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// Since the start: checks, and their slots found [`Verdict::Late`],
/// [`Verdict::Gone`], [`Verdict::Moved`].
static FOUND: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A pass told only: `vouched` slots left alone, `looked` of its sixteenth
/// looked at.
pub(crate) fn passed(vouched: u64, looked: u64) {
    PASSED[0].fetch_add(vouched, Relaxed);
    PASSED[1].fetch_add(looked, Relaxed);
}

/// A check over `slots` slots begins.
pub(crate) fn checking(slots: u64) {
    PASSED[2].fetch_add(1, Relaxed);
    PASSED[3].fetch_add(slots, Relaxed);
    FOUND[0].fetch_add(1, Relaxed);
}

/// A check's verdict on slot `index`; `what` describes the slot for the log
/// (asked only for the first few of the kinds that matter).
pub(crate) fn found(index: u32, verdict: Verdict, what: impl FnOnce() -> String) {
    let n = match verdict {
        Verdict::Same => return,
        Verdict::Late => 1,
        Verdict::Gone => 2,
        Verdict::Moved => 3,
    };
    let before = FOUND[n].fetch_add(1, Relaxed);
    // The ones the switch would get wrong, the first of each kind by name.
    if n >= 2 && before < 16 {
        tracing::warn!(
            index,
            "VICTORY_HEAP_TOLD_ONLY's check: a slot no write told of, which the questions vouched for, {}: {}",
            if n == 2 { "reads no copy any more (its range was kept for nothing)" } else { "reads another copy or range than was kept (it would have been read stale)" },
            what()
        );
    }
}

/// The line of the pass told only, with the frame's other lines.
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
pub(crate) fn line(frames: f64) {
    let p = PASSED.each_ref().map(|n| n.swap(0, Relaxed));
    let f = FOUND.each_ref().map(|n| n.load(Relaxed));
    if p == [0; 4] && f == [0; 4] {
        return;
    }
    tracing::info!(
        "the heap pass told only (VICTORY_HEAP_TOLD_ONLY) per frame: {:.0} slots of its sixteenth left alone (a range kept, in no table, made from a live \
         record still), {:.0} looked at for want of that; {} checks of a sixteenth in this line ({:.0} slots each, every {} passes, VICTORY_HEAP_TOLD_CHECK); \
         since the start {} checks: {} slots that read another copy or range with no telling (stale reads, must be 0), {} whose range was kept for nothing, \
         {} changed that their turn would have found",
        p[0] as f64 / frames,
        p[1] as f64 / frames,
        p[2],
        if p[2] == 0 { 0.0 } else { p[3] as f64 / p[2] as f64 },
        check_every(),
        f[0],
        f[3],
        f[2],
        f[1],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_is_every_so_many_passes_and_never_the_first() {
        assert_eq!(check_part(0, 16, 16), None);
        assert_eq!(check_part(1, 16, 16), None);
        assert_eq!(check_part(15, 16, 16), None);
        assert_eq!(check_part(5, 0, 16), None, "0 switches the check off");
        // Only diagnostics builds check.
        let diagnostics = cfg!(feature = "diagnostics");
        assert_eq!(check_part(16, 16, 16), diagnostics.then_some(1));
        assert_eq!(check_part(32, 16, 16), diagnostics.then_some(2));
        assert_eq!(check_part(3, 1, 16), diagnostics.then_some(3));
    }

    /// Whatever the period, every part is checked, each as often as another.
    #[cfg(feature = "diagnostics")]
    #[test]
    fn the_checks_go_round_all_the_parts() {
        for every in [1, 3, 16, 64] {
            let mut checks = [0u32; 16];
            for pass in 0..16 * every * 4 + 1 {
                if let Some(part) = check_part(pass, every, 16) {
                    checks[part as usize] += 1;
                }
            }
            assert_eq!(checks, [4; 16], "every {every}");
        }
    }

    #[test]
    fn the_checks_period_is_read_from_its_variable() {
        assert_eq!(parse_every(None), 16);
        assert_eq!(parse_every(Some(" 64 ")), 64);
        assert_eq!(parse_every(Some("0")), 0);
        assert_eq!(parse_every(Some("often")), 16);
    }

    #[test]
    fn only_the_slots_not_vouched_for_are_looked_at() {
        let part: Vec<u32> = (0..160).step_by(16).collect();
        let (look, left) = pick(part.clone(), |slot| slot % 32 == 0);
        assert_eq!(look, vec![16, 48, 80, 112, 144]);
        assert_eq!(left, 5);
        let (look, left) = pick(part.clone(), |_| false);
        assert_eq!((look, left), (part.clone(), 0));
        let (look, left) = pick(part, |_| true);
        assert_eq!((look.len(), left), (0, 10));
        assert_eq!(pick(Vec::new(), |_| true), (Vec::new(), 0));
    }

    #[test]
    fn a_check_names_what_the_switch_would_get_wrong() {
        let a = Some((1, 100, 200));
        // As kept: nothing to say, vouched for or not.
        assert_eq!(verdict(a, a, true), Verdict::Same);
        assert_eq!(verdict(None, None, false), Verdict::Same);
        // Not vouched for: the slot's turn looks at it.
        assert_eq!(verdict(None, a, false), Verdict::Late);
        assert_eq!(verdict(a, None, false), Verdict::Late);
        assert_eq!(verdict(a, Some((2, 100, 200)), false), Verdict::Late);
        // Vouched for, and not as kept.
        assert_eq!(verdict(a, None, true), Verdict::Gone);
        assert_eq!(verdict(a, Some((2, 100, 200)), true), Verdict::Moved);
        assert_eq!(verdict(a, Some((1, 100, 264)), true), Verdict::Moved);
        assert_eq!(verdict(a, Some((1, 96, 200)), true), Verdict::Moved);
    }

    #[test]
    fn verdicts_are_counted_by_kind() {
        let before = FOUND.each_ref().map(|n| n.load(Relaxed));
        found(1, Verdict::Same, || unreachable!());
        found(2, Verdict::Late, || unreachable!());
        found(3, Verdict::Gone, || "a slot".into());
        found(4, Verdict::Moved, || "a slot".into());
        found(5, Verdict::Moved, || "a slot".into());
        let after = FOUND.each_ref().map(|n| n.load(Relaxed));
        assert_eq!([after[1] - before[1], after[2] - before[2], after[3] - before[3]], [1, 1, 2]);
    }
}
