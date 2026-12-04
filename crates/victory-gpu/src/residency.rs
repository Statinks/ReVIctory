//! Host-memory admission for speculative texture work and reusable upload storage.
//!
//! From codec-d/cool_fox (641835a4, fabb872a, c64fc9b4, 08e4574d, e94d277a; the
//! values of the last). Only with `VICTORY_RESIDENCY=1` ([`on`]): the memory
//! of the system is then asked once a second; below 3 GiB of free RAM or 4 GiB
//! of commit (out again above 5 / 6) texture prefetch is limited to 64 MiB a
//! frame and idle scratch and staging blocks are let go; below 1.5 GiB of
//! commit to 16 MiB; the texture pass stops below 512 MiB of commit, new
//! staging blocks for textures picked by index below 1 GiB. With 32 GiB of RAM
//! or less (or `VICTORY_RESIDENCY_LIMITED=1`) the budgets of a smaller PC.
//! Off, nothing here changes anything, except that for 500 ms after the card
//! refused memory (E_OUTOFMEMORY) the texture pass stops ([`upload_refused`]).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const MIB: u64 = 1 << 20;

/// `VICTORY_RESIDENCY=1`: the memory budgets of this module (off by default).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_RESIDENCY").is_some_and(|v| v == "1"))
}
const GIB: u64 = 1 << 30;
static PRESSURED: AtomicBool = AtomicBool::new(false);
static HEADROOM: AtomicU64 = AtomicU64::new(u64::MAX);
/// The PC's free physical memory as [`refresh`] last read it, bytes (0: not yet).
static FREE: AtomicU64 = AtomicU64::new(0);
/// `VICTORY_TRIM_MODE=last` (the default): the PC's free memory is under the trim's line, or
/// was and is not yet back over one and a half times it ([`trim`]).
static SHORT: AtomicBool = AtomicBool::new(false);

/// Whether the PC's memory is short ([`trim`], mode `last`): the layer then keeps fewer spare
/// things that lie in the PC's memory. Never with `VICTORY_TRIM=0` or another mode. Unlike
/// [`pressured`] it holds nothing back: texture prefetch and uploads go on as usual (a 32 GB
/// PC is short for most of a drive).
pub(crate) fn short() -> bool {
    SHORT.load(Ordering::Relaxed)
}

/// For `crate::hitch`: when the last trim (or sweep of slices that released something) began
/// and ended, coarse ms (began 0: none yet; ended under began: running).
#[cfg(feature = "diagnostics")]
pub(crate) fn trim_span() -> (u64, u64) {
    (trim::SPAN[0].load(Ordering::Relaxed), trim::SPAN[1].load(Ordering::Relaxed))
}

/// For `crate::hitch`: bytes the trim's slices (or the files trim) released so far.
#[cfg(feature = "diagnostics")]
pub(crate) fn trim_released() -> u64 {
    trim::RELEASED.load(Ordering::Relaxed)
}

/// For `crate::hitch`: the PC's free memory as last read and the trim's line, bytes.
#[cfg(feature = "diagnostics")]
pub(crate) fn free_and_line() -> (u64, u64) {
    (FREE.load(Ordering::Relaxed), trim::LINE.load(Ordering::Relaxed))
}

/// For `crate::hitch`: `VICTORY_TRIM_MODE` as taken (", whole off": `VICTORY_TRIM_WHOLE=0`).
#[cfg(feature = "diagnostics")]
pub(crate) fn trim_mode() -> &'static str {
    trim::mode().label(trim::whole_on())
}

/// The PC's free physical memory now, bytes (0 if it cannot be read).
fn physical_free() -> u64 {
    memory_status().map_or(0, |s| s.ullAvailPhys)
}

fn memory_status() -> Option<MEMORYSTATUSEX> {
    // SAFETY: the API initializes the fields of a correctly sized structure.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status)
}

// The texture sweep may run for seconds inside a single submitted frame.
static NEXT_COMMIT_SAMPLE: AtomicU64 = AtomicU64::new(0);
static AVAILABLE_COMMIT: AtomicU64 = AtomicU64::new(u64::MAX);
static RETRY_UPLOAD_AT: AtomicU64 = AtomicU64::new(0);

pub(crate) fn allocation_error(error: &windows::core::Error) {
    if error.code() == windows::Win32::Foundation::E_OUTOFMEMORY {
        RETRY_UPLOAD_AT.fetch_max(crate::host::coarse_ms().saturating_add(500), Ordering::Relaxed);
    }
}

thread_local! {
    static STAGING_DEFERRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn note_staging_deferred() {
    STAGING_DEFERRED.set(true);
}

pub(crate) fn take_staging_deferred() -> bool {
    STAGING_DEFERRED.replace(false)
}

pub(crate) fn upload_refused() -> bool {
    crate::host::coarse_ms() < RETRY_UPLOAD_AT.load(Ordering::Relaxed)
}

fn sample_commit(now: u64) -> u64 {
    let next = NEXT_COMMIT_SAMPLE.load(Ordering::Relaxed);
    if now >= next
        && NEXT_COMMIT_SAMPLE
            .compare_exchange(next, now.saturating_add(32), Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        && let Some(status) = memory_status()
    {
        AVAILABLE_COMMIT.store(status.ullAvailPageFile, Ordering::Relaxed);
    }
    AVAILABLE_COMMIT.load(Ordering::Relaxed)
}

fn has_upload_reserve(commit: u64, bake: bool) -> bool {
    // Keep a protective floor against Rust/game OOM aborts without starving
    // bindless world textures or one-shot ped decoration bakes when steady-state
    // commit headroom sits in the 1-4 GiB range on 32 GiB hosts.
    commit >= if bake { 256 * MIB } else { 512 * MIB }
}

fn has_growth_reserve(commit: u64, bake: bool) -> bool {
    // Growing a fresh 64 MiB upload block for speculative bindless prefetch
    // requires more headroom than reusing slices already committed inside the
    // staging pool.
    commit >= if bake { 256 * MIB } else { 1024 * MIB }
}

/// Leave commit for game allocations and submissions already in flight while
/// still letting bindless textures and one-shot material bakes upload.
pub(crate) fn admit_texture_pass(bake: bool) -> bool {
    let now = crate::host::coarse_ms();
    if now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) {
        return false;
    }
    if !on() {
        return true;
    }
    has_upload_reserve(sample_commit(now), bake)
}

/// Whether the staging allocator may commit a brand-new OS upload buffer
/// (reusing existing free ranges in already-committed pool blocks stays open
/// whenever `admit_texture_pass` is true).
pub(crate) fn allow_staging_growth(bake: bool) -> bool {
    if !on() {
        return true;
    }
    let now = crate::host::coarse_ms();
    if now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) {
        return false;
    }
    has_growth_reserve(sample_commit(now), bake)
}

pub(crate) fn limited_host_ram() -> bool {
    static LIMITED: OnceLock<bool> = OnceLock::new();
    *LIMITED.get_or_init(|| {
        on() && (std::env::var_os("VICTORY_RESIDENCY_LIMITED").is_some_and(|v| v == "1")
            || memory_status().is_some_and(|s| s.ullTotalPhys <= 32 * GIB))
    })
}

fn next_pressure(was: bool, physical: u64, commit: u64) -> bool {
    if was {
        physical < 5 * GIB || commit < 6 * GIB
    } else {
        physical <= 3 * GIB || commit <= 4 * GIB
    }
}

/// Called by the once-per-second submission sweep. A failed sample keeps the last good state.
pub(crate) fn refresh() {
    // The working-set trim (`trim`, VICTORY_TRIM) runs whether or not the
    // budgets of this module are on: ported from KyleS98/VIctory-Neo 87f89c5,
    // whose sweep calls it unconditionally (revictory-mega's runs leave
    // VICTORY_RESIDENCY off; run 031948 fell to 791 MB free).
    if !on() {
        if let Some(status) = memory_status() {
            FREE.store(status.ullAvailPhys, Ordering::Relaxed);
            trim::look(status.ullAvailPhys, status.ullTotalPhys);
        }
        return;
    }
    let Some(status) = memory_status() else { return };
    let (physical, commit) = (status.ullAvailPhys, status.ullAvailPageFile);
    HEADROOM.store(physical.min(commit), Ordering::Relaxed);
    FREE.store(physical, Ordering::Relaxed);
    trim::look(physical, status.ullTotalPhys);
    let was = pressured();
    let pressure = next_pressure(was, physical, commit);
    if pressure != was {
        PRESSURED.store(pressure, Ordering::Relaxed);
        if pressure {
            tracing::warn!(
                pid = std::process::id(),
                frame = crate::frame::current(),
                physical_free_mib = physical >> 20,
                available_commit_mib = commit >> 20,
                buffer_mirror_span_mib = crate::shadow::live_span_bytes() >> 20,
                texture_staging_mib = crate::texture::live_staging_bytes() >> 20,
                spare_scratch_mib = crate::host::ALIVE[4].load(Ordering::Relaxed) >> 20,
                game_filled_gpu_texture_mib = crate::resource::KINDS[1].load(Ordering::Relaxed) >> 20,
                "host memory pressure: limiting texture prefetch and idle upload storage"
            );
        } else {
            tracing::info!(physical_free_mib = physical >> 20, available_commit_mib = commit >> 20, "host memory pressure cleared");
        }
    }
}

pub(crate) fn headroom() -> Option<u64> {
    let bytes = HEADROOM.load(Ordering::Relaxed);
    (bytes != u64::MAX).then_some(bytes)
}

pub(crate) fn pressured() -> bool {
    PRESSURED.load(Ordering::Relaxed)
}

/// True when OS commit headroom is critically low (< 1.5 GiB) or an allocation
/// just failed with `E_OUTOFMEMORY`, requiring emergency throttling.
pub(crate) fn critical_commit() -> bool {
    if !on() {
        return false;
    }
    let now = crate::host::coarse_ms();
    now < RETRY_UPLOAD_AT.load(Ordering::Relaxed) || sample_commit(now) < 1536 * MIB
}

/// A soft per-frame admission limit. A single texture can cross it. The
/// queue retains unserved slots so they can be retried on later frames.
pub(crate) fn prefetch_limit(bytes: u64, pressure: bool, critical: bool, limited: bool, staging: u64) -> u64 {
    if critical {
        bytes.min(16 << 20)
    } else if pressure || (limited && staging >= GIB) {
        bytes.min(64 << 20)
    } else {
        bytes
    }
}

/// The process's cold memory is handed back to Windows when the PC runs short of memory
/// (`VICTORY_TRIM=0`: never; `VICTORY_TRIM_MB=<n>`: below that many MB free, in place of a
/// tenth of the PC's memory, 3 GiB at least and 8 GiB at most).
///
/// Most of what the process holds in memory it does not touch. Measured on 2026-11-29 (RTX 3090
/// Ti, 64 GB, the prologue at 2560x1440 with frame generation): a working set of 40.0 GB with
/// 5.0 GB of the PC's memory left; emptied once from outside, 2.3 GB, and 3.8 GB half a minute
/// later with the game running on, the PC's available memory at 24.5 GB and no frame of the
/// seconds after over 62 ms (as before it). What lay there: 13.1 GB of the display driver's own
/// shader cache files, mapped by it and read at the start; the title's heaps and pages as it
/// left them; our own heaps; windows of title memory nothing reads again.
///
/// Windows takes such pages itself when memory runs out, but late, and then from every program
/// at once: on that PC a play session with more held by other programs ran down to 2.6 GB free
/// and stood still for 16.8 s. So the layer does it for its own process first, on a thread of
/// its own: what is taken stays valid (a page touched again comes back without the disk while
/// it is still in memory), pages locked for the card are not taken, and nothing the title or
/// the layer reads changes.
///
/// It is done again no sooner than half a minute later, and two minutes later when the last
/// one gave back less than 512 MB (the memory is then held by others, or in use).
///
/// # How (`VICTORY_TRIM_MODE`)
///
/// On an RX 9070 XT with 32 GB (two sessions of 2 h 47 and 1 h 47 on 2026-12-01, 47 and 25
/// trims) the whole-process trim took 1.4-2.1 s each time and the working set from about
/// 15.3 GB to 3.2 GB, yet the PC's free memory rose by a median of 516 and 685 MB only (under
/// 512 MB in 23 of 47 and 8 of 25), and the working set was back at 15 GB by the next one, 56
/// to 122 s later: most of what is taken there is in use and comes straight back. Of the worst
/// ten-second windows (under 15 fps) a third had a trim within 12 s. Hence the modes:
///
/// * `last` (the default since 2026-12-03): the whole process is emptied as a last resort
///   only. Under the line the layer first keeps fewer of its own spare things in the PC's
///   memory ([`short`]: one empty block of staging buffers instead of 8, spare scratch chunks
///   up to [`crate::host`]'s lower limit, 16 spare batch buffers), until free memory is back
///   over one and a half times the line. `K32EmptyWorkingSet` runs only with less than half
///   the line free (1,581 MB on a PC of 31.6 GB), from a thread below normal priority, and
///   each one undone within ten seconds doubles the wait for the next (8 minutes at most;
///   the plain rest with less than a quarter of the line free). Why: a 32 GB PC sits near the
///   line for the whole of a drive (447-2,770 MB free in play-20261203-013050), so `whole`
///   emptied 15-19 GB seven times in five minutes, 1.4-1.9 s each, with frames of 2.9 s and
///   1.2 s and the audio running dry, for a median of 516-685 MB given back. TrustNo1/Darner
///   leaves its whole-process trim off and lets go of its caches under pressure instead
///   (its `ramtrim.rs` and `residency.rs`, read on 2026-12-03; the design, not the code).
///   Not measured yet.
/// * `whole` (the default until 2026-12-03): as above, `K32EmptyWorkingSet` on the process
///   under the line. Ten seconds after each, a line says how much of what was taken was back.
/// * `gated`: the same call from a thread at `THREAD_PRIORITY_BELOW_NORMAL`, and when more than
///   half of what the last one took was back in the working set ten seconds later, the next
///   waits twice as long, and twice again (30 s, 1, 2, 4, 8 min at most) until one is not
///   undone; with free memory under half the line, the plain rest again.
/// * `slices`: a thread releases private committed pages a few at a time, from one and a half
///   times the line down (64 MB a second there, 512 MB at the line, 1 GiB below it). It walks
///   the address space with `VirtualQuery`, 4 MB of addresses at a time, asks
///   `K32QueryWorkingSetEx` which of those pages are in the working set, and calls
///   `VirtualUnlock` on each run of them that is private, not locked and not a large page; a
///   millisecond's sleep after every 16 MB. Ten seconds after a piece was released it is asked
///   again: with more than a quarter of the pages back, that 4 MB is hot and is left alone for
///   2 minutes, then 4, 8, 16 when it is found hot again. A pass over the address space begins
///   no sooner than a minute after the last began. Mapped files and sections and images are
///   never touched: the driver's shader cache and the card's mapped memory are among them and
///   cannot be told from ours with `VirtualQuery`. For what that leaves, the whole process is
///   still emptied when free memory falls under half the line (every 2 minutes at most).
/// * `files` (an experiment, 2026-12-03): `last`, except that where it would empty the whole
///   process it first takes out of the working set only the pages of views of files and of
///   images, which are clean and go to the standby list (free at once), and leaves private
///   memory and views of sections the page file backs, which go to the modified list and are
///   not free until written to the page file. A whole trim took 11.6-15.8 GB out and free
///   memory rose 0.5-1.2 GB; if the gain is the clean file pages, this gets it without the
///   refaults of the title's own memory (62k page faults and a frame of 336 ms after one).
///   Same walk and `VirtualUnlock` as `slices`, by page ([`file_page`]): taken when shareable,
///   read-only or copy-on-write and not executable; left: code (the modules' and the
///   title's, run every frame), pages written in a copy-on-write view (private copies,
///   backed by the page file) and views that can be written (perhaps dirty). Pages other
///   processes hold too (system DLLs) are taken and free nothing: which they are cannot be
///   asked (ShareCount reads 7 for every shareable page). Pieces of 4 MB with more than a
///   quarter back ten seconds later are left alone 2-16 minutes as in `slices`.
///   `VICTORY_TRIM_FILES_IMAGES=0`: file views only. With free memory still under half the
///   line after it, the whole process is emptied as in `last`. One line per trim: "the trim
///   of file views and images (VICTORY_TRIM_MODE=files) ...". Measured on 2026-12-04 (RX 9070
///   XT, 31.6 GB, play-20261204-061408): the first walk took 372 MB of file views and 44 MB of
///   images out in 1,522 ms; the next four 0 MB of file views and 7 MB of images each in
///   1,942-2,587 ms (some 500 calls), and the whole process was emptied after each anyway. So a
///   walk that takes out under 64 MB of both together ([`FILES_LITTLE`]: far over the 7
///   MB of a walk that finds nothing, far under the 416 MB of one that finds the files, and what
///   a sweep of `slices` takes at its lightest) holds back the walks that would follow: they
///   are skipped for 2 minutes, then 4, 8, 16 at most after each further one that takes out as
///   little, and over again after one that takes out more ([`files_back_off`]); while
///   they are skipped a trim is as in `last` (the whole process).
///   One line when a back-off begins: "the trim of file views and images took out ... its
///   walks are skipped for the next ... s"; a whole trim in its place says "the trim of file
///   views and images was skipped".
///
/// `VICTORY_TRIM_WHOLE=0` (off unless set; 2026-12-04): in `last`, `gated`, `slices` and `files`
/// `K32EmptyWorkingSet` is never called. Why: in play-20261204-070415 (76 minutes, `files`) the
/// whole process was emptied 17 times, 1.5-3.7 s each, 22,454 -> 2,249 MB in the working set,
/// leaving 1.2-2.8 GB free and the working set back at 12-20 GB within 40 s to 20 minutes, and
/// the audio crackled: while `EmptyWorkingSet` runs it holds the working set's lock, every
/// thread's page faults wait, and the title's audio thread runs dry. What stays: [`short`]'s
/// smaller caches under the line (`last`, `files`), the walk of `files` (judged and rested after
/// as a whole trim would be, also when free memory is still under half the line after it; its
/// back-off then leaves nothing done in its place) and the slices; `gated` does nothing at all.
/// No thread starts and no census is taken where only a whole trim would have run, so
/// `crate::hitch` sees no trim there. One line at the start: "the whole-process trim: off
/// (VICTORY_TRIM_WHOLE=0) ..." (or "on"); where a whole trim would have run, a warning (one a
/// minute at most): "the whole-process trim would have run (... MB free, under ... MB) but is
/// off ...", with the working set and how many of the looks (one a second) since the last such
/// line found free memory under that mark. `VICTORY_TRIM_MODE=whole` is that trim and nothing
/// else: it wins over `VICTORY_TRIM_WHOLE=0`, and says so (`VICTORY_TRIM=0` turns every trim off).
/// TrustNo1/Darner leaves its whole-process trim off by default in the same way.
///
/// # What Microsoft's reference says, and what it does not
///
/// Read on learn.microsoft.com on 2026-12-02:
///
/// * `EmptyWorkingSet` "removes as many pages as possible from the working set"; the same as
///   `SetProcessWorkingSetSize(Ex)` with both sizes -1. Neither takes a range or an amount.
/// * `VirtualUnlock`: "Calling VirtualUnlock on a range of memory that is not locked releases
///   the pages from the process's working set"; if any page of the range is not locked it
///   "removes such pages from the working set, sets last error to ERROR_NOT_LOCKED, and returns
///   FALSE". So FALSE is the expected answer here, and TRUE means the range was locked with
///   `VirtualLock` and is no longer (counted in the minute's line; nothing in this workspace
///   locks pages, and pages `QueryWorkingSetEx` shows as locked are passed over).
/// * `PSAPI_WORKING_SET_EX_BLOCK` has Valid, ShareCount, Win32Protection, Shared, Node, Locked,
///   LargePage and Bad. Nothing in it tells a page's age or whether it was read lately, and no
///   other documented call does: which pages the title touched in the last seconds cannot be
///   asked. The hot pieces above are found by releasing and looking again instead.
/// * `SetProcessWorkingSetSizeEx` with a maximum: by default "the system might allow an
///   application to exceed its maximum" when memory is abundant, and
///   `QUOTA_LIMITS_HARDWS_MAX_ENABLE` makes it a limit never exceeded. Not used: a hard limit
///   makes Windows choose the pages, at the moment of the fault, and a soft one is this trim
///   left to Windows.
/// * `PROCESS_MEMORY_COUNTERS::PageFaultCount` is "the number of page faults", a DWORD, soft
///   and hard together.
///
/// Not in the reference, tried here (the tests at the end of this file, Windows 11 26300):
/// released pages keep their bytes and read back the same; `QueryWorkingSetEx` shows them as
/// not valid right after and valid again once read; asking it about addresses that are not
/// allocated succeeds and shows them as not valid.
///
/// Assumed, not verified: that a released private page is treated like one `EmptyWorkingSet`
/// took (onto the modified list, back with a soft fault until it is written out and reused);
/// that page protections, guard pages and write watches are as untouched by `VirtualUnlock` as
/// they are by `EmptyWorkingSet`, which has run here since 2026-11-30; that many short calls
/// hold up other threads' page faults less than one call of 1.7 s (the reason for slices; the
/// minute's line gives the longest call); that below-normal priority helps `gated` at all.
mod trim {
    use super::{GIB, MIB};
    use std::collections::{HashMap, VecDeque};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    static BUSY: AtomicBool = AtomicBool::new(false);
    /// When the last one ended (coarse ms; 0: none yet), and what it gave back, bytes.
    static LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    /// When the last release (a whole trim, or a sweep of slices that released something)
    /// began and ended, coarse ms (began 0: none yet; ended under began: running).
    pub(super) static SPAN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    /// Bytes the slices (or the files trim) released so far.
    pub(super) static RELEASED: AtomicU64 = AtomicU64::new(0);
    /// The line in use, bytes (0: off or not asked yet).
    pub(super) static LINE: AtomicU64 = AtomicU64::new(0);
    /// `gated`: whole trims in a row that were undone within ten seconds.
    static STRIKES: AtomicU64 = AtomicU64::new(0);

    /// `VICTORY_TRIM_MODE`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Mode {
        Last,
        Whole,
        Gated,
        Slices,
        Files,
    }

    impl Mode {
        pub(super) fn name(self) -> &'static str {
            match self {
                Mode::Last => "last",
                Mode::Whole => "whole",
                Mode::Gated => "gated",
                Mode::Slices => "slices",
                Mode::Files => "files",
            }
        }

        /// For `crate::hitch`: the name, and whether the whole-process trim is off (`whole`:
        /// it is that trim, never off).
        #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
        pub(super) fn label(self, whole: bool) -> &'static str {
            match (self, whole) {
                (Mode::Last, false) => "last, whole off",
                (Mode::Gated, false) => "gated, whole off",
                (Mode::Slices, false) => "slices, whole off",
                (Mode::Files, false) => "files, whole off",
                _ => self.name(),
            }
        }
    }

    /// The mode `asked` for; anything else than `whole`, `gated`, `slices` and `files` is `last`.
    pub(super) fn mode_of(asked: Option<&str>) -> Mode {
        match asked.map(str::trim) {
            Some("files") => Mode::Files,
            Some("slices") => Mode::Slices,
            Some("gated") => Mode::Gated,
            Some("whole") => Mode::Whole,
            _ => Mode::Last,
        }
    }

    /// Whether `K32EmptyWorkingSet` may be called in `mode` with `VICTORY_TRIM_WHOLE` as
    /// `asked`: not with `0`, except in `whole`, which is that call and nothing else and so wins
    /// over it (`VICTORY_TRIM=0` turns every trim off).
    pub(super) fn whole_of(mode: Mode, asked: Option<&str>) -> bool {
        mode == Mode::Whole || asked.map(str::trim) != Some("0")
    }

    /// [`whole_of`] for this run.
    pub(super) fn whole_on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| whole_of(mode(), std::env::var("VICTORY_TRIM_WHOLE").ok().as_deref()))
    }

    /// One line, at the first look, saying whether the whole-process trim may run.
    fn say_whole(mode: Mode) {
        static SAID: AtomicBool = AtomicBool::new(false);
        if SAID.swap(true, Ordering::Relaxed) {
            return;
        }
        if whole_on() {
            let asked_off = std::env::var("VICTORY_TRIM_WHOLE").is_ok_and(|v| v.trim() == "0");
            tracing::info!(
                target: "victory_gpu::memory",
                "the whole-process trim: on (VICTORY_TRIM_WHOLE=0: off), VICTORY_TRIM_MODE={}{}",
                mode.name(),
                if asked_off {
                    ": VICTORY_TRIM_MODE=whole wins over VICTORY_TRIM_WHOLE=0, being that trim and nothing else \
                     (VICTORY_TRIM=0: no trim at all)"
                } else {
                    ""
                }
            );
            return;
        }
        tracing::info!(
            target: "victory_gpu::memory",
            "the whole-process trim: off (VICTORY_TRIM_WHOLE=0): K32EmptyWorkingSet is never called; VICTORY_TRIM_MODE={}: {}; \
             where it would have run a line says so (one a minute at most)",
            mode.name(),
            match mode {
                Mode::Last => "under the line fewer spare staging blocks, scratch chunks and batch buffers are kept, nothing more",
                Mode::Files => {
                    "under the line fewer spare staging blocks, scratch chunks and batch buffers are kept, and under half \
                     of it file views and images are taken out of the working set"
                }
                Mode::Slices => "the slices only",
                Mode::Gated | Mode::Whole => "nothing is done",
            }
        );
    }

    /// `VICTORY_TRIM_WHOLE=0`: looks (one a second) that found free memory under where the
    /// whole process would be emptied, since the last line of [`would_have`]; and when that
    /// line was written (coarse ms; 0: none yet).
    static WOULD: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

    /// `VICTORY_TRIM_WHOLE=0`: whether a line saying a whole trim would have run is due at
    /// `now`, the last written at `last` (0: none yet): one a minute at most.
    pub(super) fn would_due(now: u64, last: u64) -> bool {
        last == 0 || now.saturating_sub(last) >= 60_000
    }

    /// `VICTORY_TRIM_WHOLE=0`: the whole process would have been emptied now, with `physical`
    /// bytes free, under `under`; `skipped`: `files`, its walk skipped (that many ms more).
    fn would_have(physical: u64, under: u64, mode: Mode, skipped: Option<u64>) {
        let now = crate::host::coarse_ms().max(1);
        let last = WOULD[1].load(Ordering::Relaxed);
        if !would_due(now, last) || WOULD[1].compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
            return;
        }
        let looks = WOULD[0].swap(0, Ordering::Relaxed);
        tracing::warn!(
            target: "victory_gpu::memory",
            "the whole-process trim would have run ({} MB free, under {} MB) but is off (VICTORY_TRIM_WHOLE=0): working set \
             {} MB; free memory under {} MB at {looks} looks (one a second) {}; VICTORY_TRIM_MODE={}{}; one such line a \
             minute at most",
            physical / MIB,
            under / MIB,
            working_set() / MIB,
            under / MIB,
            if last == 0 { "since the start".to_string() } else { format!("in the {} s since the last line of this kind", (now - last) / 1000) },
            mode.name(),
            match skipped {
                Some(left) => format!(
                    "; the trim of file views and images skipped ({} s of its back-off of {} s left)",
                    left.div_ceil(1000),
                    FILES_BACK[1].load(Ordering::Relaxed) / 1000
                ),
                None if mode == Mode::Files => "; after the trim of file views and images".to_string(),
                None => String::new(),
            }
        );
    }

    /// `last`: whether the PC's memory counts as short with `physical` bytes free and the line
    /// at `line`, when it `was` or was not a second ago: short under the line, and until one
    /// and a half times the line is free again.
    pub(super) fn next_short(was: bool, physical: u64, line: u64) -> bool {
        if was { physical < line + line / 2 } else { physical < line }
    }

    /// `last`: the rest after a whole trim that gave back `gave` bytes, the last `strikes` of
    /// them undone: doubled for each (8 minutes at most), but the plain rest with less than a
    /// quarter of the line free.
    pub(super) fn rest_last(gave: u64, strikes: u64, physical: u64, line: u64) -> u64 {
        let rest = rest(gave);
        if physical < line / 4 { rest } else { (rest << strikes.min(4)).min(480_000) }
    }

    /// `files`: a walk that took less than this out of the working set (file views and images
    /// together) took out little, and the next walks are skipped for a while ([`files_back_off`]).
    pub(super) const FILES_LITTLE: u64 = 64 * MIB;
    /// `files`: the first back-off after a walk that took out little, and the longest, ms.
    const FILES_BACK_FIRST: u64 = 120_000;
    const FILES_BACK_MOST: u64 = 960_000;

    /// `files`: how long the walks of file views and images are skipped after one that took
    /// `taken` bytes out of the working set, when the back-off before it was `was` ms (0: none):
    /// none after one that took out [`FILES_LITTLE`] or more; else 2 minutes, then twice the
    /// last each time (4, 8, 16 minutes at most).
    pub(super) fn files_back_off(taken: u64, was: u64) -> u64 {
        if taken >= FILES_LITTLE {
            0
        } else if was == 0 {
            FILES_BACK_FIRST
        } else {
            was.saturating_mul(2).clamp(FILES_BACK_FIRST, FILES_BACK_MOST)
        }
    }

    /// `files`: at `now`, with the last walk ended at `ended` and a back-off of `back_off` ms
    /// after it: `None`: a walk may run; `Some(ms)`: it is skipped, for that many ms more.
    pub(super) fn files_skip(now: u64, ended: u64, back_off: u64) -> Option<u64> {
        let left = ended.saturating_add(back_off).saturating_sub(now);
        (back_off != 0 && left != 0).then_some(left)
    }

    /// `files`: when the last walk ended (coarse ms) and the back-off after it (ms; 0: none).
    /// Written by the trim's thread only (one at a time, [`BUSY`]).
    static FILES_BACK: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

    pub(super) fn mode() -> Mode {
        static MODE: OnceLock<Mode> = OnceLock::new();
        *MODE.get_or_init(|| {
            let mode = mode_of(std::env::var("VICTORY_TRIM_MODE").ok().as_deref());
            if mode != Mode::Last {
                tracing::info!(target: "victory_gpu::memory", "the working-set trim: VICTORY_TRIM_MODE={}", mode.name());
            }
            mode
        })
    }

    /// The line in bytes under which memory is short on a PC of `total` bytes; `None`: off.
    pub(super) fn line(total: u64, off: bool, mb: Option<u64>) -> Option<u64> {
        if off {
            return None;
        }
        Some(mb.map_or((total / 10).clamp(3 * GIB, 8 * GIB), |mb| mb * MIB))
    }

    fn asked(total: u64) -> Option<u64> {
        static ASKED: OnceLock<(bool, Option<u64>)> = OnceLock::new();
        let (off, mb) = *ASKED.get_or_init(|| {
            (
                std::env::var_os("VICTORY_TRIM").is_some_and(|v| v == "0"),
                std::env::var("VICTORY_TRIM_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()),
            )
        });
        line(total, off, mb)
    }

    /// How long after a trim that gave back `gave` bytes the next may come, ms.
    pub(super) fn rest(gave: u64) -> u64 {
        if gave < 512 * MIB { 120_000 } else { 30_000 }
    }

    /// Whether a whole trim that took `taken` bytes out of the working set was undone: more
    /// than half of them were `back` ten seconds later.
    pub(super) fn undone(taken: u64, back: u64) -> bool {
        taken != 0 && back > taken / 2
    }

    /// `gated`: the rest after a trim that gave back `gave` bytes, the last `strikes` of them
    /// undone, with `physical` bytes free and the line at `line`: doubled for each undone one
    /// (8 minutes at most), but the plain rest with less than half the line free.
    pub(super) fn rest_gated(gave: u64, strikes: u64, physical: u64, line: u64) -> u64 {
        let rest = rest(gave);
        if physical < line / 2 { rest } else { (rest << strikes.min(4)).min(480_000) }
    }

    /// `slices`: how many bytes a sweep (one a second) is to release with `free` bytes of the
    /// PC's memory free and the line at `line`: nothing from one and a half times the line up,
    /// 64 MiB just under that, rising to 512 MiB at the line, and 1 GiB under it.
    pub(super) fn slice_bytes(free: u64, line: u64) -> u64 {
        let start = line + line / 2;
        if free >= start {
            0
        } else if free <= line {
            GIB
        } else {
            64 * MIB + (u128::from(448 * MIB) * u128::from(start - free) / u128::from(start - line)) as u64
        }
    }

    pub(super) const PAGE: usize = 4096;
    /// Pages are asked about, released and judged in pieces of this many bytes of addresses.
    pub(super) const CHUNK: usize = 4 << 20;
    /// A sweep looks at this many bytes of committed private addresses at most.
    const SCAN_MOST: u64 = 4 * GIB;
    /// A millisecond's sleep after this many bytes released.
    const PAUSE_EVERY: u64 = 16 * MIB;
    /// A released piece is looked at again this many ms later.
    const JUDGE_MS: u64 = 10_000;
    /// A pass over the address space begins no sooner than this many ms after the last began.
    const PASS_MS: u64 = 60_000;
    /// Where a pass begins (nothing is mapped under 64 KiB).
    const LOWEST: usize = 0x1_0000;

    /// Whether a region with this state and type (`MEMORY_BASIC_INFORMATION`) is swept:
    /// committed and private. Mapped views and images are not (see the module's comment).
    pub(super) fn wanted(state: u32, kind: u32) -> bool {
        const MEM_COMMIT: u32 = 0x1000;
        const MEM_PRIVATE: u32 = 0x2_0000;
        state == MEM_COMMIT && kind == MEM_PRIVATE
    }

    /// A `PSAPI_WORKING_SET_EX_INFORMATION`: an address and what `QueryWorkingSetEx` says of it.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Page {
        pub at: usize,
        pub flags: usize,
    }

    /// The bits of `PSAPI_WORKING_SET_EX_BLOCK`: Valid, Shared, Locked, LargePage, Bad.
    pub(super) const VALID: usize = 1;
    pub(super) const SHARED: usize = 1 << 15;
    pub(super) const LOCKED: usize = 1 << 22;
    pub(super) const LARGE: usize = 1 << 23;
    pub(super) const BAD: usize = 1 << 31;

    /// Whether a page with these flags is released: in the working set, and neither shared,
    /// locked, a large page nor bad.
    pub(super) fn releasable(flags: usize) -> bool {
        flags & VALID != 0 && flags & (SHARED | LOCKED | LARGE | BAD) == 0
    }

    /// The next run of releasable pages at or after `from`: where it starts and how many.
    pub(super) fn next_run(pages: &[Page], from: usize) -> Option<(usize, usize)> {
        run_where(pages, from, releasable)
    }

    /// The next run of pages whose flags are `ok` at or after `from`: where it starts and how
    /// many.
    pub(super) fn run_where(pages: &[Page], from: usize, ok: fn(usize) -> bool) -> Option<(usize, usize)> {
        let start = from + pages.get(from..)?.iter().position(|p| ok(p.flags))?;
        let len = pages[start..].iter().take_while(|p| ok(p.flags)).count();
        Some((start, len))
    }

    /// The pieces found hot: until when each is left alone (coarse ms), and how often in a row
    /// it was found hot.
    #[derive(Default)]
    pub(super) struct Hot(HashMap<usize, (u64, u8)>);

    impl Hot {
        /// Whether piece `chunk` is left alone at `now`.
        pub(super) fn skip(&self, chunk: usize, now: u64) -> bool {
            self.0.get(&chunk).is_some_and(|&(until, _)| now < until)
        }

        /// Of `released` pages of piece `chunk`, `back` were in the working set again at `now`,
        /// ten seconds later. With more than a quarter back it is hot (true): left alone for 2
        /// minutes, and 4, 8, 16 the next times in a row. Under 16 pages say nothing.
        pub(super) fn judge(&mut self, chunk: usize, released: u32, back: u32, now: u64) -> bool {
            if released < 16 {
                return false;
            }
            if u64::from(back) * 4 > u64::from(released) {
                let level = self.0.get(&chunk).map_or(1, |&(_, level)| (level + 1).min(4));
                self.0.insert(chunk, (now + (120_000 << (level - 1)), level));
                true
            } else {
                self.0.remove(&chunk);
                false
            }
        }

        /// The pieces left alone at `now`.
        pub(super) fn held(&self, now: u64) -> usize {
            self.0.values().filter(|&&(until, _)| now < until).count()
        }
    }

    fn working_set() -> u64 {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        // SAFETY: our own process and a sized structure.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        c.WorkingSetSize as u64
    }

    /// A release begins (for [`SPAN`]).
    fn begins() {
        SPAN[1].store(0, Ordering::Relaxed);
        SPAN[0].store(crate::host::coarse_ms().max(1), Ordering::Relaxed);
    }

    fn ends() {
        SPAN[1].store(crate::host::coarse_ms().max(SPAN[0].load(Ordering::Relaxed)), Ordering::Relaxed);
    }

    /// Asked once a second with the PC's free and whole memory.
    pub(super) fn look(physical: u64, total: u64) {
        let Some(line) = asked(total) else { return };
        LINE.store(line, Ordering::Relaxed);
        let mode = mode();
        say_whole(mode);
        let whole = whole_on();
        let gave = LAST[1].load(Ordering::Relaxed);
        // Under what the whole process is emptied, and how long after the last time.
        let (under, rest) = match mode {
            Mode::Last | Mode::Files => {
                let was = super::SHORT.load(Ordering::Relaxed);
                let short = next_short(was, physical, line);
                if short != was {
                    super::SHORT.store(short, Ordering::Relaxed);
                    tracing::info!(
                        target: "victory_gpu::memory",
                        "the PC's memory is {} ({} MB free, the line at {} MB): {} (VICTORY_TRIM_MODE=whole: as before)",
                        if short { "short" } else { "no longer short" },
                        physical / MIB,
                        line / MIB,
                        if !short {
                            "the spare things are kept as usual again"
                        } else if mode == Mode::Files && !whole {
                            "fewer spare staging blocks, scratch chunks and batch buffers are kept; under half the line file views \
                             and images are taken out of the working set (VICTORY_TRIM_MODE=files), never the whole process \
                             (VICTORY_TRIM_WHOLE=0)"
                        } else if mode == Mode::Files {
                            "fewer spare staging blocks, scratch chunks and batch buffers are kept; under half the line file views \
                             and images are taken out of the working set (VICTORY_TRIM_MODE=files), the whole process only if that \
                             is not enough"
                        } else if !whole {
                            "fewer spare staging blocks, scratch chunks and batch buffers are kept; the whole process is never emptied \
                             (VICTORY_TRIM_WHOLE=0)"
                        } else {
                            "fewer spare staging blocks, scratch chunks and batch buffers are kept; the whole process is emptied only under half the line"
                        }
                    );
                }
                (line / 2, rest_last(gave, STRIKES.load(Ordering::Relaxed), physical, line))
            }
            Mode::Whole => (line, rest(gave)),
            Mode::Gated => (line, rest_gated(gave, STRIKES.load(Ordering::Relaxed), physical, line)),
            Mode::Slices => {
                start_slices(line);
                (line / 2, 120_000)
            }
        };
        if physical >= under {
            return;
        }
        if !whole {
            WOULD[0].fetch_add(1, Ordering::Relaxed);
        }
        let now = crate::host::coarse_ms();
        let last = LAST[0].load(Ordering::Relaxed);
        if last != 0 && now.saturating_sub(last) < rest {
            return;
        }
        // `files`: the walk, unless one lately took out little (then as `last`).
        let skipped = if mode == Mode::Files {
            files_skip(now, FILES_BACK[0].load(Ordering::Relaxed), FILES_BACK[1].load(Ordering::Relaxed))
        } else {
            None
        };
        // `VICTORY_TRIM_WHOLE=0`: nothing but the walk of `files` is done here (no thread, no
        // census, nothing for `crate::hitch` to see), and a line says a whole trim would have run.
        if !whole && (mode != Mode::Files || skipped.is_some()) {
            would_have(physical, under, mode, skipped);
            return;
        }
        if BUSY.swap(true, Ordering::Relaxed) {
            return;
        }
        let spawned =
            std::thread::Builder::new().name("victory-trim".into()).spawn(move || empty(physical, under, mode, skipped));
        if spawned.is_err() {
            BUSY.store(false, Ordering::Relaxed);
        }
    }

    /// `VICTORY_TRIM_CENSUS=0`: no census at a whole trim ([`census`]).
    fn census_on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VICTORY_TRIM_CENSUS").is_none_or(|v| v != "0"))
    }

    /// The kinds a census tells apart: private memory, views of sections the page file backs
    /// (the title's physical pages among them), views of files, images.
    pub(super) const KINDS: [&str; 4] = ["private", "sections", "files", "images"];

    /// Which of [`KINDS`] a committed region of this type (`MEMORY_BASIC_INFORMATION`) is;
    /// `file`: a file's name was found for it.
    pub(super) fn kind_of(kind: u32, file: bool) -> Option<usize> {
        match kind {
            0x2_0000 => Some(0),
            0x4_0000 => Some(if file { 2 } else { 1 }),
            0x100_0000 => Some(3),
            _ => None,
        }
    }

    /// What of the process's committed addresses lies in its working set.
    #[derive(Default, Clone, Copy, Debug)]
    pub(super) struct Census {
        /// By kind: bytes committed, and bytes of them in the working set.
        pub(super) kinds: [[u64; 2]; 4],
        pub(super) took_ms: u64,
    }

    /// The file a view at `at` shows, by its last name; `None`: none (a section of the page
    /// file's).
    fn mapped_file(at: usize) -> Option<String> {
        use windows_sys::Win32::System::ProcessStatus::K32GetMappedFileNameW;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut name = [0u16; 512];
        // SAFETY: our own process and a buffer of that many characters.
        let n = unsafe { K32GetMappedFileNameW(GetCurrentProcess(), at as *const _, name.as_mut_ptr(), name.len() as u32) };
        if n == 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&name[..n as usize]);
        Some(name.rsplit('\\').next().unwrap_or(&name).to_string())
    }

    /// Walks the address space and asks `QueryWorkingSetEx` about every committed page: a
    /// second or so for some 36 GB of them, on the trim's own thread. Nothing is changed.
    /// `files`: bytes in the working set by file shown.
    pub(super) fn census(mut files: Option<&mut HashMap<String, u64>>) -> Census {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
        let began = std::time::Instant::now();
        let mut census = Census::default();
        let mut pages = vec![Page::default(); CHUNK / PAGE];
        let mut at = LOWEST;
        loop {
            // SAFETY: plain data the call fills in, for an address of our own process.
            let (info, got) = unsafe {
                let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                let got = VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>());
                (info, got)
            };
            let end = (info.BaseAddress as usize).saturating_add(info.RegionSize);
            if got == 0 || end <= at {
                break;
            }
            let from = std::mem::replace(&mut at, end);
            if info.State != MEM_COMMIT {
                continue;
            }
            let name = if info.Type == 0x4_0000 { mapped_file(from) } else { None };
            let Some(kind) = kind_of(info.Type, name.is_some()) else {
                continue;
            };
            let (mut a, mut within) = (from, 0u64);
            while a < end {
                let n = ((end - a) / PAGE).min(pages.len());
                if n == 0 {
                    break;
                }
                for (i, page) in pages[..n].iter_mut().enumerate() {
                    *page = Page { at: a + i * PAGE, flags: 0 };
                }
                if query(&mut pages[..n]) {
                    within += pages[..n].iter().filter(|p| p.flags & VALID != 0).count() as u64 * PAGE as u64;
                }
                a += n * PAGE;
            }
            census.kinds[kind][0] += (end - from) as u64;
            census.kinds[kind][1] += within;
            if let (Some(files), Some(name)) = (files.as_deref_mut(), name)
                && within != 0
            {
                *files.entry(name).or_default() += within;
            }
        }
        census.took_ms = began.elapsed().as_millis() as u64;
        census
    }

    /// The PC's own counters (the system's performance counters, asked by their English
    /// names): MB on the modified list (pages taken from working sets that must be written
    /// to the page file before their memory is free), MB of standby pages, the page file's
    /// use in percent, and pages read back from disk a second since the last asking (hard
    /// faults of every program; 0 at the first asking). `None`: the counters are not there.
    fn pc() -> Option<(u64, u64, f64, f64)> {
        use windows_sys::Win32::System::Performance::{
            PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PdhAddEnglishCounterW, PdhCollectQueryData, PdhGetFormattedCounterValue,
            PdhOpenQueryW,
        };
        const NAMES: [&str; 5] = [
            "\\Memory\\Modified Page List Bytes",
            "\\Memory\\Standby Cache Normal Priority Bytes",
            "\\Memory\\Standby Cache Reserve Bytes",
            "\\Paging File(_Total)\\% Usage",
            "\\Memory\\Pages Input/sec",
        ];
        /// The query and its counters (handles, kept for the run).
        static QUERY: OnceLock<Option<(usize, [usize; 5])>> = OnceLock::new();
        let (query, counters) = (*QUERY.get_or_init(|| {
            // SAFETY: plain calls with valid out pointers and terminated names.
            unsafe {
                let mut query = std::ptr::null_mut();
                if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                    return None;
                }
                let mut counters = [0usize; 5];
                for (name, counter) in NAMES.iter().zip(&mut counters) {
                    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
                    let mut handle = std::ptr::null_mut();
                    if PdhAddEnglishCounterW(query, wide.as_ptr(), 0, &mut handle) != 0 {
                        return None;
                    }
                    *counter = handle as usize;
                }
                Some((query as usize, counters))
            }
        }))?;
        let mut values = [0f64; 5];
        // SAFETY: the query and counters made above; a valid out pointer.
        unsafe {
            if PdhCollectQueryData(query as _) != 0 {
                return None;
            }
            for (value, counter) in values.iter_mut().zip(counters) {
                let mut got = PDH_FMT_COUNTERVALUE::default();
                // (A rate has no value at the first asking: left at 0.)
                if PdhGetFormattedCounterValue(counter as _, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut got) == 0 {
                    *value = got.Anonymous.doubleValue;
                }
            }
        }
        Some(((values[0] / MIB as f64) as u64, ((values[1] + values[2]) / MIB as f64) as u64, values[3], values[4]))
    }

    /// `pc`'s values as text.
    fn pc_text() -> String {
        match pc() {
            Some((modified, standby, file, read)) => format!(
                "the PC: {modified} MB on the modified list, {standby} MB standby, the page file {file:.1}% used, \
                 {read:.0} pages a second read back from disk since the last line of this kind"
            ),
            None => "the PC's counters are not there".to_string(),
        }
    }

    /// A census's kinds as text; `before`: against what was there then.
    pub(super) fn kinds_text(census: &Census, before: Option<&Census>) -> String {
        let mut text = String::new();
        for (i, name) in KINDS.iter().enumerate() {
            let [committed, within] = census.kinds[i];
            if i != 0 {
                text.push_str(", ");
            }
            match before {
                None => text.push_str(&format!("{name} {} of {} MB committed", within / MIB, committed / MIB)),
                Some(b) => text.push_str(&format!("{name} {} MB (of {} before)", within / MIB, b.kinds[i][1] / MIB)),
            }
        }
        text
    }

    /// The census before a trim, logged (a second or so).
    fn census_before() -> Census {
        let mut files = HashMap::new();
        let census = census(Some(&mut files));
        let mut files: Vec<(String, u64)> = files.into_iter().collect();
        files.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let largest: Vec<String> = files.iter().take(6).map(|(name, bytes)| format!("{name} {} MB", bytes / MIB)).collect();
        tracing::info!(
            target: "victory_gpu::memory",
            "before the trim, in the working set by kind (looked at in {} ms; VICTORY_TRIM_CENSUS=0: not): {}; the files \
             with most in it: {}; {}",
            census.took_ms,
            kinds_text(&census, None),
            if largest.is_empty() { "none".to_string() } else { largest.join(", ") },
            pc_text()
        );
        census
    }

    /// The census ten seconds after a trim, logged against the one `before` it.
    fn census_after(before: &Census) {
        let after = census(None);
        tracing::info!(
            target: "victory_gpu::memory",
            "ten seconds after that trim, in the working set again by kind (looked at in {} ms): {}; {}",
            after.took_ms,
            kinds_text(&after, Some(before)),
            pc_text()
        );
    }

    /// A trim, on a thread of its own: with `physical` bytes free, under `line` (`last` and
    /// `files`: half the trim's line). `skipped`: `files`, the walk of file views and images is
    /// skipped (backing off for that many ms more).
    fn empty(physical: u64, line: u64, mode: Mode, skipped: Option<u64>) {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        if matches!(mode, Mode::Gated | Mode::Last | Mode::Files) {
            // SAFETY: this thread's own priority.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        }
        // What is there to take (a second or so; `VICTORY_TRIM_CENSUS=0`: not looked at).
        let before = census_on().then(census_before);
        if mode == Mode::Files && skipped.is_none() && files(physical, line, before.as_ref()) {
            return;
        }
        if !whole_on() {
            // Not reached: `look` and `files` see to it. Never left busy all the same.
            BUSY.store(false, Ordering::Relaxed);
            return;
        }
        whole(physical, line, mode, before, skipped);
    }

    /// The whole process's working set is emptied, and ten seconds later it is seen how much
    /// of it was back. `skipped`: `files`, its walk was skipped (backing off that many ms more).
    fn whole(physical: u64, line: u64, mode: Mode, before: Option<Census>, skipped: Option<u64>) {
        use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let (set, began) = (working_set(), std::time::Instant::now());
        begins();
        // SAFETY: our own process; the call takes pages out of its working set and changes
        // nothing they hold.
        let ok = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) } != 0;
        ends();
        let took = began.elapsed().as_millis();
        let (free, after) = (super::physical_free(), working_set());
        let gave = free.saturating_sub(physical);
        tracing::warn!(
            target: "victory_gpu::memory",
            "the PC ran short of memory ({} MB free, under the line of {} MB): the process's memory it does not touch \
             was handed back in {took} ms (VICTORY_TRIM=0: not done): {} -> {} MB in the working set, {} MB free now{}{}",
            physical / MIB,
            line / MIB,
            set / MIB,
            after / MIB,
            free / MIB,
            if ok { "" } else { "; Windows refused" },
            match skipped {
                Some(left) => format!(
                    "; the trim of file views and images was skipped (a walk lately took out under {} MB; {} s of its back-off of {} s left)",
                    FILES_LITTLE / MIB,
                    left.div_ceil(1000),
                    FILES_BACK[1].load(Ordering::Relaxed) / 1000
                ),
                None => String::new(),
            }
        );
        LAST[1].store(gave, Ordering::Relaxed);
        LAST[0].store(crate::host::coarse_ms().max(1), Ordering::Relaxed);
        BUSY.store(false, Ordering::Relaxed);
        // No trim follows within these ten seconds: the shortest rest is thirty.
        std::thread::sleep(std::time::Duration::from_millis(JUDGE_MS));
        let (taken, back) = (set.saturating_sub(after), working_set().saturating_sub(after));
        let strikes = if undone(taken, back) { STRIKES.load(Ordering::Relaxed) + 1 } else { 0 };
        STRIKES.store(strikes, Ordering::Relaxed);
        let free = super::physical_free();
        tracing::info!(
            target: "victory_gpu::memory",
            "ten seconds after that trim {} of the {} MB it took were back in the working set ({}%); {} MB free now; \
             VICTORY_TRIM_MODE={}{}",
            back / MIB,
            taken / MIB,
            back * 100 / taken.max(1),
            free / MIB,
            mode.name(),
            if mode == Mode::Gated {
                format!(": {strikes} undone in a row, the next no sooner than {} s after it", rest_gated(gave, strikes, free, line) / 1000)
            } else if matches!(mode, Mode::Last | Mode::Files) {
                format!(": {strikes} undone in a row, the next no sooner than {} s after it", rest_last(gave, strikes, free, line * 2) / 1000)
            } else {
                String::new()
            }
        );
        if let Some(before) = before {
            census_after(&before);
        }
    }

    /// `files`: `VICTORY_TRIM_FILES_IMAGES=0`: images are left alone, file views only.
    fn images_on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VICTORY_TRIM_FILES_IMAGES").is_none_or(|v| v != "0"))
    }

    /// `files`: the pieces found hot, kept from one trim to the next (only the trim's thread,
    /// one at a time, takes it).
    static FILES_HOT: std::sync::Mutex<Option<Hot>> = std::sync::Mutex::new(None);

    /// `files`: file views and images are taken out of the working set with `physical` bytes
    /// free, under `under` (half the line). False: free memory is still under it, and the whole
    /// process is to be emptied after all (logged here).
    fn files(physical: u64, under: u64, before: Option<&Census>) -> bool {
        let images = images_on();
        let mut hot = FILES_HOT.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let (was, now) = (pc(), crate::host::coarse_ms());
        begins();
        let trim = take_files(images, &hot, now);
        ends();
        let (free, is) = (super::physical_free(), pc());
        let taken = trim.taken[0] + trim.taken[1];
        RELEASED.fetch_add(taken, Ordering::Relaxed);
        // Little taken out: the next walks are skipped for a while (see `files_back_off`).
        let back_off = files_back_off(taken, FILES_BACK[1].load(Ordering::Relaxed));
        FILES_BACK[0].store(crate::host::coarse_ms().max(1), Ordering::Relaxed);
        FILES_BACK[1].store(back_off, Ordering::Relaxed);
        if back_off != 0 {
            tracing::info!(
                target: "victory_gpu::memory",
                "the trim of file views and images took out {} MB (under {} MB) in {} ms: its walks are skipped for the next \
                 {} s (twice as long after each walk that takes out as little, {} s at most; over again after one that takes \
                 out more); meanwhile, under half the line, {}",
                taken / MIB,
                FILES_LITTLE / MIB,
                trim.took_ms,
                back_off / 1000,
                FILES_BACK_MOST / 1000,
                if whole_on() {
                    "the whole process is emptied as in VICTORY_TRIM_MODE=last"
                } else {
                    "nothing more is done (VICTORY_TRIM_WHOLE=0: the whole process is never emptied)"
                }
            );
        }
        let gave = free.saturating_sub(physical);
        let mb = |bytes: u64| bytes / MIB;
        let lists = match (was, is) {
            (Some((m0, s0, ..)), Some((m1, s1, ..))) => {
                format!("the modified list {m0} -> {m1} MB, standby {s0} -> {s1} MB over it")
            }
            _ => "the PC's counters are not there".to_string(),
        };
        let what = format!(
            "the trim of file views and images (VICTORY_TRIM_MODE=files) with {} MB free (under half the line, {} MB): \
             {} MB of file views and {} taken out of the working set in {} ms ({} calls, the longest {:.2} ms; left in it: \
             {} MB of code, {} MB written or in views that can be written, {} MB locked or other, {} MB in pieces of \
             4 MB left alone as hot ({} held)); {} -> {} MB free at once; {lists}; {}",
            mb(physical),
            mb(under),
            mb(trim.taken[0]),
            if images { format!("{} MB of images", mb(trim.taken[1])) } else { "no images (VICTORY_TRIM_FILES_IMAGES=0)".to_string() },
            trim.took_ms,
            trim.calls,
            trim.longest_us as f64 / 1e3,
            mb(trim.left[0]),
            mb(trim.left[1]),
            mb(trim.left[2]),
            mb(trim.left[HELD]),
            hot.held(now),
            mb(physical),
            mb(free),
            if back_off == 0 { "the next walk not held back".to_string() } else { format!("the next walks skipped for {} s", back_off / 1000) },
        );
        let still = free < under;
        if still && whole_on() {
            *FILES_HOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(hot);
            tracing::info!(
                target: "victory_gpu::memory",
                "{what}; still under half the line: the whole process is emptied after all (what came back is not judged)"
            );
            return false;
        }
        if still {
            // `VICTORY_TRIM_WHOLE=0`: this walk stands for the trim, judged and rested after as one.
            would_have(free, under, Mode::Files, None);
        }
        LAST[1].store(gave, Ordering::Relaxed);
        LAST[0].store(crate::host::coarse_ms().max(1), Ordering::Relaxed);
        BUSY.store(false, Ordering::Relaxed);
        // No trim follows within these ten seconds: the shortest rest is thirty.
        std::thread::sleep(std::time::Duration::from_millis(JUDGE_MS));
        let (back, newly) = trim.judge(&mut hot, crate::host::coarse_ms());
        let strikes = if undone(taken, back[0] + back[1]) { STRIKES.load(Ordering::Relaxed) + 1 } else { 0 };
        STRIKES.store(strikes, Ordering::Relaxed);
        let later = super::physical_free();
        tracing::info!(
            target: "victory_gpu::memory",
            "{what}; ten seconds later {} MB free, back in the working set {} MB of the file views ({}%) and {} MB of the \
             images ({}%), {newly} pieces of 4 MB newly hot; {strikes} undone in a row, the next no sooner than {} s after it{}",
            mb(later),
            mb(back[0]),
            back[0] * 100 / trim.taken[0].max(1),
            mb(back[1]),
            back[1] * 100 / trim.taken[1].max(1),
            rest_last(gave, strikes, later, under * 2) / 1000,
            if still { "; still under half the line after it, and the whole process is not emptied (VICTORY_TRIM_WHOLE=0)" } else { "" }
        );
        *FILES_HOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(hot);
        if let Some(before) = before {
            census_after(before);
        }
        true
    }

    /// `files`: what becomes of a page of a file view or an image, by its flags from
    /// `QueryWorkingSetEx`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum FilePage {
        /// Not in the working set.
        Out = 5,
        /// Taken out: shareable, its view read-only or copy-on-write and not executable. Clean
        /// unless the file was written elsewhere, it goes to the standby list and counts as
        /// free at once once no other process's working set holds it. (Which pages others hold
        /// too cannot be asked: ShareCount reads 7 for every shareable page here, a fresh file
        /// of ours included; Windows 11 26300.)
        Take = 6,
        /// Left (index into [`FileTrim::left`]): executable (the code of the modules and of
        /// the title, run every frame).
        Code = 0,
        /// A private copy of a page written (copy-on-write: backed by the page file now, so it
        /// would go to the modified list like private memory), or a page of a view that can be
        /// written (perhaps dirty: then on the modified list until written to its file).
        Written = 1,
        /// Locked, a large page, bad, or a protection with caching modifiers.
        Kept = 2,
    }

    /// The page protection `QueryWorkingSetEx` gives (Win32Protection: a `PAGE_*` value).
    pub(super) fn protection(flags: usize) -> usize {
        (flags >> 4) & 0x7ff
    }

    pub(super) fn file_page(flags: usize) -> FilePage {
        const READONLY: usize = 0x02;
        const WRITECOPY: usize = 0x08;
        const EXECUTE_ANY: usize = 0xf0;
        const WRITABLE: usize = 0x04 | 0x40;
        if flags & VALID == 0 {
            return FilePage::Out;
        }
        if flags & (LOCKED | LARGE | BAD) != 0 {
            return FilePage::Kept;
        }
        let protection = protection(flags);
        if protection & EXECUTE_ANY != 0 {
            return FilePage::Code;
        }
        if flags & SHARED == 0 || protection & WRITABLE != 0 {
            return FilePage::Written;
        }
        if protection != READONLY && protection != WRITECOPY {
            return FilePage::Kept;
        }
        FilePage::Take
    }

    fn take_page(flags: usize) -> bool {
        file_page(flags) == FilePage::Take
    }

    /// Pages of one piece of 4 MB taken out, of one kind (0 file views, 1 images): bit `i`
    /// for the page at `chunk * CHUNK + i * PAGE`.
    pub(super) struct Taken {
        pub chunk: usize,
        pub kind: usize,
        pub bits: [u64; CHUNK / PAGE / 64],
        pub pages: u32,
    }

    /// What a trim of file views and images did.
    #[derive(Default)]
    pub(super) struct FileTrim {
        /// Bytes taken out of the working set: file views, images.
        pub taken: [u64; 2],
        /// Bytes of those kinds left in it: code, written, locked or other ([`FilePage`]), in
        /// pieces left alone as hot.
        pub left: [u64; 4],
        /// Calls of `VirtualUnlock`, the longest in microseconds, the whole in ms.
        pub calls: u32,
        pub longest_us: u64,
        pub took_ms: u64,
        pub released: Vec<Taken>,
    }

    impl FileTrim {
        /// Notes `pages` taken out, of `kind`.
        fn note(&mut self, kind: usize, pages: &[Page]) {
            for page in pages {
                let chunk = page.at / CHUNK;
                let i = (page.at % CHUNK) / PAGE;
                match self.released.last_mut() {
                    Some(t) if t.chunk == chunk && t.kind == kind => {
                        t.bits[i / 64] |= 1 << (i % 64);
                        t.pages += 1;
                    }
                    _ => {
                        let mut bits = [0u64; CHUNK / PAGE / 64];
                        bits[i / 64] |= 1 << (i % 64);
                        self.released.push(Taken { chunk, kind, bits, pages: 1 });
                    }
                }
            }
        }

        /// Ten seconds later: bytes of each kind back in the working set, and how many pieces
        /// `hot` newly holds as hot (judged by piece, both kinds together).
        pub(super) fn judge(&self, hot: &mut Hot, now: u64) -> ([u64; 2], u32) {
            let (mut back, mut newly) = ([0u64; 2], 0);
            let mut pages = vec![Page::default(); CHUNK / PAGE];
            // The piece being judged: which, pages released, pages back.
            let mut piece: Option<(usize, u32, u32)> = None;
            for t in &self.released {
                for (i, page) in pages.iter_mut().enumerate() {
                    *page = Page { at: t.chunk * CHUNK + i * PAGE, flags: 0 };
                }
                if !query(&mut pages) {
                    continue;
                }
                let n = pages
                    .iter()
                    .enumerate()
                    .filter(|(i, p)| t.bits[i / 64] & (1 << (i % 64)) != 0 && p.flags & VALID != 0)
                    .count() as u32;
                back[t.kind] += u64::from(n) * PAGE as u64;
                match &mut piece {
                    Some((chunk, released, came)) if *chunk == t.chunk => (*released, *came) = (*released + t.pages, *came + n),
                    _ => {
                        if let Some((chunk, released, came)) = piece.replace((t.chunk, t.pages, n)) {
                            newly += u32::from(hot.judge(chunk, released, came, now));
                        }
                    }
                }
            }
            if let Some((chunk, released, came)) = piece {
                newly += u32::from(hot.judge(chunk, released, came, now));
            }
            (back, newly)
        }
    }

    /// [`FileTrim::left`]: pages taken but in pieces left alone as hot.
    const HELD: usize = 3;

    /// `files`: walks the address space and takes out of the working set the pages of views
    /// of files and (`images`) of images that [`file_page`] takes, a run of them in one piece
    /// of 4 MB at a time with `VirtualUnlock`, a millisecond's sleep after every 16 MB; pieces
    /// `hot` holds at `now` are left alone. Private memory and views of sections the page file
    /// backs are not looked at.
    pub(super) fn take_files(images: bool, hot: &Hot, now: u64) -> FileTrim {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
        let began = std::time::Instant::now();
        let mut trim = FileTrim::default();
        let mut pages = vec![Page::default(); CHUNK / PAGE];
        let (mut at, mut since_pause) = (LOWEST, 0u64);
        loop {
            // SAFETY: plain data the call fills in, for an address of our own process.
            let (info, got) = unsafe {
                let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                let got = VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>());
                (info, got)
            };
            let end = (info.BaseAddress as usize).saturating_add(info.RegionSize);
            if got == 0 || end <= at {
                break;
            }
            let from = std::mem::replace(&mut at, end);
            if info.State != MEM_COMMIT {
                continue;
            }
            let kind = match kind_of(info.Type, info.Type == 0x4_0000 && mapped_file(from).is_some()) {
                Some(2) => 0,
                Some(3) if images => 1,
                _ => continue,
            };
            let mut a = from;
            while a < end {
                let piece_end = end.min((a | (CHUNK - 1)) + 1);
                let n = (piece_end - a) / PAGE;
                let piece = &mut pages[..n];
                for (i, page) in piece.iter_mut().enumerate() {
                    *page = Page { at: a + i * PAGE, flags: 0 };
                }
                a = piece_end;
                if !query(piece) {
                    continue;
                }
                let held = hot.skip(piece[0].at / CHUNK, now);
                for p in piece.iter() {
                    match file_page(p.flags) {
                        FilePage::Out => {}
                        FilePage::Take if held => trim.left[HELD] += PAGE as u64,
                        FilePage::Take => {}
                        left => trim.left[left as usize] += PAGE as u64,
                    }
                }
                if held {
                    continue;
                }
                let (mut stats, mut from, mut bytes) = (Stats::default(), 0, 0u64);
                while let Some((start, len)) = run_where(piece, from, take_page) {
                    unlock(&piece[start..start + len], &mut stats);
                    trim.note(kind, &piece[start..start + len]);
                    bytes += (len * PAGE) as u64;
                    from = start + len;
                }
                trim.taken[kind] += bytes;
                trim.calls += stats.calls;
                trim.longest_us = trim.longest_us.max(stats.longest_us);
                since_pause += bytes;
                if since_pause >= PAUSE_EVERY {
                    since_pause = 0;
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
        trim.took_ms = began.elapsed().as_millis() as u64;
        trim
    }

    /// What `QueryWorkingSetEx` says of `pages` (their `at` set); false: it failed.
    fn query(pages: &mut [Page]) -> bool {
        use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: our own process; `Page` is laid out as PSAPI_WORKING_SET_EX_INFORMATION (an
        // address, then a word of flags), and the size is that of the slice.
        unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), size_of_val(pages) as u32) != 0 }
    }

    /// What the slices did since the last line of theirs.
    #[derive(Default)]
    struct Stats {
        /// Bytes released, sweeps that released something, calls of `VirtualUnlock`, the
        /// longest of them in microseconds, and those that found locked pages.
        released: u64,
        sweeps: u32,
        calls: u32,
        longest_us: u64,
        unlocked: u32,
        /// Pages judged ten seconds after their release, those of them back, pieces found hot.
        judged: u64,
        back: u64,
        hot: u32,
    }

    /// Takes the releasable pages of `pages` (consecutive, queried) out of the working set.
    /// How many.
    fn release(pages: &[Page], stats: &mut Stats) -> u32 {
        let (mut from, mut released) = (0, 0);
        while let Some((start, len)) = next_run(pages, from) {
            unlock(&pages[start..start + len], stats);
            released += len as u32;
            from = start + len;
        }
        released
    }

    /// Takes `run` (consecutive pages, queried) out of the working set with one call.
    fn unlock(run: &[Page], stats: &mut Stats) {
        use windows_sys::Win32::System::Memory::VirtualUnlock;
        let began = std::time::Instant::now();
        // SAFETY: pages of our own process that `QueryWorkingSetEx` just showed as not
        // locked: the call takes them out of the working set and changes nothing they
        // hold (it fails with ERROR_NOT_LOCKED, as documented for such pages).
        let unlocked = unsafe { VirtualUnlock(run[0].at as *const _, run.len() * PAGE) } != 0;
        stats.longest_us = stats.longest_us.max(began.elapsed().as_micros() as u64);
        stats.calls += 1;
        stats.unlocked += u32::from(unlocked);
    }

    /// The slices' walk over the address space.
    struct Sweeper {
        cursor: usize,
        /// When the pass under way began, and before when the next does not (coarse ms).
        pass_began: u64,
        not_before: u64,
        passes: u32,
        hot: Hot,
        /// Released ranges waiting to be judged, each within one piece: from, to, pages
        /// released, when.
        judging: VecDeque<(usize, usize, u32, u64)>,
        pages: Vec<Page>,
        stats: Stats,
    }

    impl Sweeper {
        fn new() -> Self {
            Self {
                cursor: LOWEST,
                pass_began: 0,
                not_before: 0,
                passes: 0,
                hot: Hot::default(),
                judging: VecDeque::new(),
                pages: vec![Page::default(); CHUNK / PAGE],
                stats: Stats::default(),
            }
        }

        /// Releases up to about `want` bytes from where the last sweep stopped. How many.
        fn sweep(&mut self, want: u64, now: u64) -> u64 {
            use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
            if now < self.not_before {
                return 0;
            }
            if self.cursor == LOWEST {
                self.pass_began = now;
            }
            let (mut released, mut scanned, mut since_pause, mut marked) = (0u64, 0u64, 0u64, false);
            while released < want && scanned < SCAN_MOST {
                // SAFETY: plain data the call fills in, for an address of our own process.
                let (info, got) = unsafe {
                    let mut info: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
                    let got = VirtualQuery(self.cursor as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>());
                    (info, got)
                };
                let end = (info.BaseAddress as usize).saturating_add(info.RegionSize);
                if got == 0 || end <= self.cursor {
                    // Past the last region: the pass is over.
                    self.cursor = LOWEST;
                    self.passes += 1;
                    self.not_before = self.pass_began + PASS_MS;
                    break;
                }
                if !wanted(info.State, info.Type) {
                    self.cursor = end;
                    continue;
                }
                while self.cursor < end && released < want && scanned < SCAN_MOST {
                    let piece_end = end.min((self.cursor | (CHUNK - 1)) + 1);
                    let (chunk, n) = (self.cursor / CHUNK, (piece_end - self.cursor) / PAGE);
                    if !self.hot.skip(chunk, now) {
                        for (i, page) in self.pages[..n].iter_mut().enumerate() {
                            *page = Page { at: self.cursor + i * PAGE, flags: 0 };
                        }
                        if query(&mut self.pages[..n]) && next_run(&self.pages[..n], 0).is_some() {
                            if !marked {
                                marked = true;
                                begins();
                            }
                            let pages = release(&self.pages[..n], &mut self.stats);
                            match self.judging.back_mut() {
                                Some(last) if last.0 / CHUNK == chunk && last.1 <= self.cursor => {
                                    (last.1, last.2) = (piece_end, last.2 + pages);
                                }
                                _ => self.judging.push_back((self.cursor, piece_end, pages, now)),
                            }
                            let bytes = u64::from(pages) * PAGE as u64;
                            released += bytes;
                            since_pause += bytes;
                            RELEASED.fetch_add(bytes, Ordering::Relaxed);
                            if since_pause >= PAUSE_EVERY {
                                since_pause = 0;
                                std::thread::sleep(std::time::Duration::from_millis(1));
                            }
                        }
                    }
                    scanned += (piece_end - self.cursor) as u64;
                    self.cursor = piece_end;
                }
            }
            if marked {
                ends();
                self.stats.sweeps += 1;
                self.stats.released += released;
            }
            // Never more waiting than a pass can leave.
            while self.judging.len() > 16_384 {
                self.judging.pop_front();
            }
            released
        }

        /// Looks again at the pieces released ten seconds ago and more.
        fn judge(&mut self, now: u64) {
            while let Some(&(from, to, released, at)) = self.judging.front() {
                if now.saturating_sub(at) < JUDGE_MS {
                    break;
                }
                self.judging.pop_front();
                let (chunk, pages) = (from / CHUNK, &mut self.pages[..(to - from) / PAGE]);
                for (i, page) in pages.iter_mut().enumerate() {
                    *page = Page { at: from + i * PAGE, flags: 0 };
                }
                if !query(pages) {
                    continue;
                }
                let back = pages.iter().filter(|p| releasable(p.flags)).count() as u32;
                self.stats.judged += u64::from(released);
                self.stats.back += u64::from(back.min(released));
                self.stats.hot += u32::from(self.hot.judge(chunk, released, back, now));
            }
        }
    }

    /// `slices`: the thread is started, once.
    fn start_slices(line: u64) {
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::Relaxed) {
            return;
        }
        let spawned = std::thread::Builder::new().name("victory-trim".into()).spawn(move || {
            let mut sweeper = Sweeper::new();
            let mut logged = crate::host::coarse_ms();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let now = crate::host::coarse_ms();
                sweeper.judge(now);
                let free = super::physical_free();
                let want = if free == 0 { 0 } else { slice_bytes(free, line) };
                // Not beside a trim of the whole process.
                if want != 0 && !BUSY.load(Ordering::Relaxed) {
                    sweeper.sweep(want, now);
                }
                if now.saturating_sub(logged) < 60_000 {
                    continue;
                }
                logged = now;
                let s = std::mem::take(&mut sweeper.stats);
                if s.released == 0 && s.judged == 0 {
                    continue;
                }
                let mb = |pages: u64| pages * PAGE as u64 / MIB;
                tracing::info!(
                    target: "victory_gpu::memory",
                    "the trim in slices (VICTORY_TRIM_MODE=slices), the last minute: {} MB taken out of the working set by {} \
                     sweeps in {} calls, the longest {:.2} ms; of {} MB looked at again ten seconds after their release {} MB \
                     were back ({}%), {} pieces of 4 MB newly left alone as hot, {} left alone now; {} passes over the address \
                     space so far; {} MB of the PC's memory free (slices under {} MB, the whole process under {} MB), working \
                     set {} MB{}",
                    s.released / MIB,
                    s.sweeps,
                    s.calls,
                    s.longest_us as f64 / 1e3,
                    mb(s.judged),
                    mb(s.back),
                    s.back * 100 / s.judged.max(1),
                    s.hot,
                    sweeper.hot.held(now),
                    sweeper.passes,
                    free / MIB,
                    (line + line / 2) / MIB,
                    line / 2 / MIB,
                    working_set() / MIB,
                    if s.unlocked == 0 { String::new() } else { format!("; {} calls found locked pages and unlocked them", s.unlocked) }
                );
            }
        });
        if spawned.is_err() {
            STARTED.store(false, Ordering::Relaxed);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };

        /// A census finds private memory just written in the working set, and this test's
        /// own image; the kinds are told apart by the region's type and a file's name.
        #[test]
        fn a_census_counts_what_lies_in_the_working_set_by_kind() {
            assert_eq!(kind_of(0x2_0000, false), Some(0));
            assert_eq!(kind_of(0x4_0000, false), Some(1));
            assert_eq!(kind_of(0x4_0000, true), Some(2));
            assert_eq!(kind_of(0x100_0000, false), Some(3));
            assert_eq!(kind_of(0, false), None);
            let len = 64 << 20;
            let before = census(None);
            let at = touched(len);
            let mut files = HashMap::new();
            let with = census(Some(&mut files));
            // SAFETY: the allocation made above.
            unsafe { VirtualFree(at.cast(), 0, MEM_RELEASE) };
            // (Other tests allocate and free meanwhile: half of it is proof enough.)
            assert!(with.kinds[0][1] >= before.kinds[0][1] / 2 + len as u64 / 2, "{before:?} {with:?}");
            assert!(with.kinds[0][0] >= with.kinds[0][1]);
            assert!(with.kinds[3][1] > 0, "the test's own image is in memory: {with:?}");
            let text = kinds_text(&with, Some(&before));
            assert!(KINDS.iter().all(|k| text.contains(k)), "{text}");
            // The PC's counters, where they are there, say something of the standby pages.
            if let Some((_, standby, file, _)) = pc() {
                assert!(standby > 0 && (0.0..=100.0).contains(&file));
            }
        }

        /// The two tests of the files trim (it takes every file page of the process).
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

        /// A view of a fresh file of `len` bytes (zeros) mapped with `protection` and `access`,
        /// each page read; the file goes when the view is dropped.
        struct View {
            at: *mut u8,
            len: usize,
            path: std::path::PathBuf,
        }

        impl View {
            fn new(len: usize, protection: u32, access: u32) -> Self {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::Foundation::CloseHandle;
                use windows_sys::Win32::System::Memory::{CreateFileMappingW, MapViewOfFile};
                static N: AtomicU64 = AtomicU64::new(0);
                let path = std::env::temp_dir().join(format!(
                    "victory-trim-test-{}-{}.bin",
                    std::process::id(),
                    N.fetch_add(1, Ordering::Relaxed)
                ));
                let file = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&path).unwrap();
                file.set_len(len as u64).unwrap();
                // SAFETY: a file of ours open for reading and writing; the view holds the
                // section once mapped, so its handle is closed, and the file's too (on drop).
                let at = unsafe {
                    let section = CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), protection, 0, 0, std::ptr::null());
                    assert!(!section.is_null());
                    let at = MapViewOfFile(section, access, 0, 0, len).Value.cast::<u8>();
                    CloseHandle(section);
                    at
                };
                assert!(!at.is_null());
                drop(file);
                for page in 0..len / PAGE {
                    // SAFETY: within the view.
                    assert_eq!(unsafe { at.add(page * PAGE).read_volatile() }, 0);
                }
                Self { at, len, path }
            }

            fn pages(&self) -> Vec<Page> {
                asked(self.at as usize, self.len / PAGE)
            }
        }

        impl Drop for View {
            fn drop(&mut self) {
                use windows_sys::Win32::System::Memory::{MEMORY_MAPPED_VIEW_ADDRESS, UnmapViewOfFile};
                // SAFETY: the view mapped in `new`.
                unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at.cast() }) };
                let _ = std::fs::remove_file(&self.path);
            }
        }

        /// The files trim takes the pages of a mapped file out of the working set and leaves
        /// private memory written beforehand; ten seconds later (here: at once) the pages read
        /// again are found back, their pieces hot, and the next trim leaves those alone.
        #[test]
        fn a_files_trim_takes_file_views_out_of_the_working_set_and_leaves_private_memory() {
            let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
            use windows_sys::Win32::System::Memory::{FILE_MAP_READ, PAGE_READONLY};
            let private_len = 16 << 20;
            let private = touched(private_len);
            let len = 3 * CHUNK;
            let view = View::new(len, PAGE_READONLY, FILE_MAP_READ);
            let pages = view.pages();
            // Read-only and shareable.
            for p in &pages {
                assert_eq!((file_page(p.flags), protection(p.flags)), (FilePage::Take, 0x02), "{:#x}", p.flags);
            }
            let with = census(None);
            assert!(with.kinds[2][1] >= len as u64, "{with:?}");
            let trim = take_files(true, &Hot::default(), 1_000);
            assert!(view.pages().iter().all(|p| p.flags & VALID == 0), "the file's pages left the working set");
            assert!(asked(private as usize, private_len / PAGE).iter().all(|p| releasable(p.flags)), "private memory stayed");
            let after = census(None);
            assert!(after.kinds[2][1] + len as u64 / 2 <= with.kinds[2][1], "{with:?} {after:?}");
            assert!(trim.taken[0] >= len as u64 && trim.calls > 0, "{:?}", trim.taken);
            assert_eq!(trim.released.iter().map(|t| u64::from(t.pages)).sum::<u64>() * PAGE as u64, trim.taken[0] + trim.taken[1]);
            // Read again, they are back: at least the view's two whole pieces of 4 MB are hot.
            for page in 0..len / PAGE {
                // SAFETY: within the view.
                assert_eq!(unsafe { view.at.add(page * PAGE).read_volatile() }, 0);
            }
            let mut hot = Hot::default();
            let (back, newly) = trim.judge(&mut hot, 1_000 + JUDGE_MS);
            assert!(back[0] >= len as u64 && newly >= 2, "{back:?} {newly}");
            let held: Vec<usize> = (0..len / PAGE)
                .map(|i| view.at as usize + i * PAGE)
                .filter(|&at| hot.skip(at / CHUNK, 1_000 + JUDGE_MS + 1))
                .collect();
            assert!(held.len() >= 2 * CHUNK / PAGE, "{}", held.len());
            let again = take_files(true, &hot, 1_000 + JUDGE_MS + 1);
            let mut asked_again: Vec<Page> = held.iter().map(|&at| Page { at, flags: 0 }).collect();
            assert!(query(&mut asked_again));
            assert!(asked_again.iter().all(|p| p.flags & VALID != 0), "pieces held as hot are left alone");
            assert!(again.left[HELD] >= (held.len() * PAGE) as u64, "{:?}", again.left);
            // SAFETY: the allocation made above.
            unsafe { VirtualFree(private.cast(), 0, MEM_RELEASE) };
        }

        /// Pages written in a copy-on-write view (private copies now), pages of a view that
        /// can be written, and code are left; a read-only page of this test's own image is
        /// taken out like a file's.
        #[test]
        fn written_pages_and_code_are_left_and_an_images_read_only_pages_taken() {
            let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            use windows_sys::Win32::System::Memory::{FILE_MAP_COPY, FILE_MAP_WRITE, PAGE_READWRITE, PAGE_WRITECOPY};
            const SHARE_1: usize = 1 << 1;
            let ro = |protection: usize| VALID | SHARED | SHARE_1 | protection << 4;
            assert_eq!(file_page(0), FilePage::Out);
            assert_eq!(file_page(ro(0x02)), FilePage::Take);
            assert_eq!(file_page(ro(0x08)), FilePage::Take);
            // ShareCount says nothing (7 for every shareable page here).
            assert_eq!(file_page(ro(0x02) | 7 << 1), FilePage::Take);
            assert_eq!(file_page(ro(0x20)), FilePage::Code);
            assert_eq!(file_page(ro(0x80)), FilePage::Code);
            assert_eq!(file_page(ro(0x04)), FilePage::Written);
            assert_eq!(file_page(ro(0x02) & !SHARED), FilePage::Written);
            assert_eq!(file_page(ro(0x202)), FilePage::Kept);
            assert_eq!(file_page(ro(0x02) | LOCKED), FilePage::Kept);
            // Copy-on-write: a page written is a private copy, the others still the file's.
            let copy = View::new(4 * PAGE, PAGE_WRITECOPY, FILE_MAP_COPY);
            // SAFETY: within the view.
            unsafe { copy.at.write_volatile(1) };
            let pages = copy.pages();
            assert_eq!(file_page(pages[0].flags), FilePage::Written, "{:#x}", pages[0].flags);
            assert_eq!((file_page(pages[1].flags), protection(pages[1].flags)), (FilePage::Take, 0x08), "{:#x}", pages[1].flags);
            // A view that can be written may hold dirty pages: left.
            let written = View::new(4 * PAGE, PAGE_READWRITE, FILE_MAP_WRITE);
            assert!(written.pages().iter().all(|p| file_page(p.flags) == FilePage::Written));
            // This test's code.
            let code = asked(a_census_counts_what_lies_in_the_working_set_by_kind as fn() as usize & !(PAGE - 1), 1);
            assert_eq!(file_page(code[0].flags), FilePage::Code, "{:#x}", code[0].flags);
            // The image's headers (read-only): taken out by `VirtualUnlock` too.
            // SAFETY: this process's own image, mapped for its whole life; its headers are read.
            let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
            assert_eq!(unsafe { (base as *const u16).read_volatile() }, 0x5a4d);
            let header = asked(base, 1);
            assert_eq!(file_page(header[0].flags), FilePage::Take, "{:#x}", header[0].flags);
            let mut stats = Stats::default();
            unlock(&header, &mut stats);
            assert_eq!((stats.calls, stats.unlocked), (1, 0));
            assert_eq!(asked(base, 1)[0].flags & VALID, 0, "the image's page left the working set");
        }

        /// `len` bytes of fresh private memory, each page written.
        fn touched(len: usize) -> *mut u8 {
            // SAFETY: a fresh allocation of our own, written within its length.
            unsafe {
                let at = VirtualAlloc(std::ptr::null(), len, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
                assert!(!at.is_null());
                for page in 0..len / PAGE {
                    at.add(page * PAGE).cast::<u64>().write(0xfeed_0000 + page as u64);
                }
                at
            }
        }

        fn asked(at: usize, n: usize) -> Vec<Page> {
            let mut pages: Vec<Page> = (0..n).map(|i| Page { at: at + i * PAGE, flags: 0 }).collect();
            assert!(query(&mut pages));
            pages
        }

        #[test]
        fn released_pages_leave_the_working_set_keep_their_bytes_and_come_back_when_read() {
            const N: usize = 64;
            let at = touched(N * PAGE);
            let pages = asked(at as usize, N);
            assert!(pages.iter().all(|p| releasable(p.flags)), "written private pages are in the working set");
            let mut stats = Stats::default();
            assert_eq!(release(&pages, &mut stats), N as u32);
            // One run, one call, and it found nothing locked (ERROR_NOT_LOCKED, as documented).
            assert_eq!((stats.calls, stats.unlocked), (1, 0));
            assert!(asked(at as usize, N).iter().all(|p| p.flags & VALID == 0), "released pages are not in the working set");
            for page in 0..N {
                // SAFETY: within the allocation.
                assert_eq!(unsafe { at.add(page * PAGE).cast::<u64>().read() }, 0xfeed_0000 + page as u64);
            }
            assert!(asked(at as usize, N).iter().all(|p| releasable(p.flags)), "read again, they are back");
            // SAFETY: our allocation; asking about its addresses afterwards reads nothing there.
            unsafe { VirtualFree(at.cast(), 0, MEM_RELEASE) };
            assert!(asked(at as usize, N).iter().all(|p| !releasable(p.flags)), "addresses not allocated are not valid");
        }

        #[test]
        fn a_sweep_releases_about_what_was_asked_from_its_cursor_on_and_notes_it_for_judging() {
            let len = 2 * CHUNK;
            let at = touched(len);
            let mut sweeper = Sweeper::new();
            sweeper.cursor = at as usize;
            let released = sweeper.sweep(MIB, 5_000);
            // It stops at the end of the piece (4 MB of addresses at most) in which it had enough.
            assert!((MIB..MIB + CHUNK as u64).contains(&released), "{released}");
            assert_eq!(sweeper.cursor, at as usize + released as usize);
            assert_eq!(sweeper.stats.released, released);
            assert_eq!(sweeper.judging.iter().map(|j| u64::from(j.2)).sum::<u64>() * PAGE as u64, released);
            // Ten seconds later nothing of it was read again: no piece is hot.
            sweeper.judge(5_000 + JUDGE_MS);
            assert!(sweeper.judging.is_empty());
            assert_eq!((sweeper.stats.judged * PAGE as u64, sweeper.stats.back, sweeper.stats.hot), (released, 0, 0));
            // SAFETY: our allocation.
            unsafe { VirtualFree(at.cast(), 0, MEM_RELEASE) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bake_and_lookahead_leave_room_for_live_game_allocations() {
        for (commit, bake, lookahead, growth) in [
            (128 * MIB, false, false, false),
            (256 * MIB, true, false, false),
            (512 * MIB, true, true, false),
            (768 * MIB, true, true, false),
            (1024 * MIB, true, true, true),
        ] {
            assert_eq!(has_upload_reserve(commit, true), bake);
            assert_eq!(has_upload_reserve(commit, false), lookahead);
            assert_eq!(has_growth_reserve(commit, false), growth);
        }
    }

    #[test]
    fn either_constraint_enters_pressure_and_both_must_recover() {
        assert!(next_pressure(false, 12 * GIB, 4 * GIB));
        assert!(next_pressure(false, 3 * GIB, 16 * GIB));
        assert!(next_pressure(true, 4 * GIB, 7 * GIB));
        assert!(next_pressure(true, 6 * GIB, 5 * GIB));
        assert!(!next_pressure(true, 5 * GIB, 6 * GIB));
        assert!(!next_pressure(false, 4 * GIB, 5 * GIB));
    }

    #[test]
    fn prefetch_respects_existing_budgets_and_resumes_after_recovery() {
        assert_eq!(prefetch_limit(512 << 20, false, false, true, GIB), 64 << 20);
        assert_eq!(prefetch_limit(512 << 20, false, false, true, GIB - 1), 512 << 20);
        assert_eq!(prefetch_limit(512 << 20, false, false, false, 2 * GIB), 512 << 20);
        assert_eq!(prefetch_limit(0, true, true, false, 0), 0);
        assert_eq!(prefetch_limit(8 << 20, true, true, false, 0), 8 << 20);
        assert_eq!(prefetch_limit(512 << 20, true, false, false, 0), 64 << 20);
        assert_eq!(prefetch_limit(512 << 20, true, true, false, 0), 16 << 20);
        assert_eq!(prefetch_limit(192 << 20, false, false, false, 0), 192 << 20);
    }

    #[test]
    fn memory_is_short_below_a_tenth_of_the_pc_within_three_and_eight_gib() {
        use super::trim::{line, rest};
        assert_eq!(line(64 * GIB, false, None), Some(64 * GIB / 10));
        assert_eq!(line(16 * GIB, false, None), Some(3 * GIB));
        assert_eq!(line(32 * GIB, false, None), Some(32 * GIB / 10));
        assert_eq!(line(128 * GIB, false, None), Some(8 * GIB));
        assert_eq!(line(64 * GIB, false, Some(12_000)), Some(12_000 * MIB));
        assert_eq!(line(64 * GIB, true, Some(12_000)), None);
        // A trim that gave back little is not repeated for two minutes.
        assert_eq!(rest(100 * MIB), 120_000);
        assert_eq!(rest(4 * GIB), 30_000);
    }

    #[test]
    fn the_trim_mode_is_last_unless_whole_gated_slices_or_files_is_asked_for() {
        use super::trim::{Mode, mode_of};
        assert_eq!(mode_of(None), Mode::Last);
        assert_eq!(mode_of(Some("last")), Mode::Last);
        assert_eq!(mode_of(Some("1")), Mode::Last);
        assert_eq!(mode_of(Some("whole")), Mode::Whole);
        assert_eq!(mode_of(Some(" slices ")), Mode::Slices);
        assert_eq!(mode_of(Some("gated")), Mode::Gated);
        assert_eq!(mode_of(Some("files")), Mode::Files);
        assert_eq!(
            [Mode::Last, Mode::Whole, Mode::Gated, Mode::Slices, Mode::Files].map(Mode::name),
            ["last", "whole", "gated", "slices", "files"]
        );
    }

    #[test]
    fn memory_is_short_under_the_line_and_until_half_as_much_again_is_free() {
        use super::trim::{line, next_short, rest_last};
        // A PC of 31.6 GB: the line at a tenth of it.
        let line = line(31_600 * MIB, false, None).unwrap();
        assert_eq!(line / MIB, 3160);
        assert!(!next_short(false, 3160 * MIB, line));
        assert!(next_short(false, 3159 * MIB, line));
        // Short until 4,740 MB are free again.
        assert!(next_short(true, 4739 * MIB, line));
        assert!(!next_short(true, 4740 * MIB, line));
        // The whole process is emptied under half the line only, and each trim undone
        // doubles the wait, except with under a quarter of the line free.
        assert_eq!(rest_last(GIB, 0, 1500 * MIB, line), 30_000);
        assert_eq!(rest_last(GIB, 2, 1500 * MIB, line), 120_000);
        assert_eq!(rest_last(GIB, 9, 1500 * MIB, line), 480_000);
        assert_eq!(rest_last(100 * MIB, 1, 1500 * MIB, line), 240_000);
        assert_eq!(rest_last(GIB, 4, 700 * MIB, line), 30_000);
    }

    #[test]
    fn a_files_walk_that_took_out_little_holds_back_the_next_twice_as_long_each_time() {
        use super::trim::{FILES_LITTLE, files_back_off, files_skip};
        // play-20261204-061408: 372 MB of file views and 44 of images, then 0 and 7 four times.
        assert_eq!(files_back_off(416 * MIB, 0), 0);
        let mut back = 0;
        for minutes in [2, 4, 8, 16, 16] {
            back = files_back_off(7 * MIB, back);
            assert_eq!(back, minutes * 60_000);
        }
        // One that takes out enough ends it; the next little one begins at 2 minutes again.
        assert_eq!(files_back_off(416 * MIB, back), 0);
        assert_eq!(files_back_off(0, 0), 120_000);
        // The line itself counts as a lot; just under it as little.
        assert_eq!(files_back_off(FILES_LITTLE, 480_000), 0);
        assert_eq!(files_back_off(FILES_LITTLE - 1, 480_000), 960_000);
        // No back-off: always due; a back-off: skipped until it is over, with how long is left.
        assert_eq!(files_skip(5_000, 1_000, 0), None);
        assert_eq!(files_skip(1_000, 1_000, 120_000), Some(120_000));
        assert_eq!(files_skip(100_000, 1_000, 120_000), Some(21_000));
        assert_eq!(files_skip(120_999, 1_000, 120_000), Some(1));
        assert_eq!(files_skip(121_000, 1_000, 120_000), None);
        assert_eq!(files_skip(u64::MAX, u64::MAX, 960_000), None);
    }

    #[test]
    fn trim_whole_0_turns_the_whole_process_trim_off_except_in_whole_mode() {
        use super::trim::{Mode, whole_of, would_due};
        for mode in [Mode::Last, Mode::Gated, Mode::Slices, Mode::Files] {
            assert!(whole_of(mode, None));
            assert!(whole_of(mode, Some("1")));
            assert!(whole_of(mode, Some("")));
            assert!(!whole_of(mode, Some("0")));
            assert!(!whole_of(mode, Some(" 0 ")));
            assert_eq!(mode.label(true), mode.name());
            assert_eq!(mode.label(false), format!("{}, whole off", mode.name()));
        }
        // `whole` is that trim and nothing else: it wins.
        assert!(whole_of(Mode::Whole, Some("0")));
        assert_eq!(Mode::Whole.label(false), "whole");
        // Where it would have run: a line at the first time, then one a minute at most.
        assert!(would_due(5_000, 0));
        assert!(!would_due(64_999, 5_000));
        assert!(would_due(65_000, 5_000));
        assert!(!would_due(1_000, 5_000));
    }

    #[test]
    fn a_gated_trim_rests_twice_as_long_after_each_one_that_was_undone() {
        use super::trim::{rest_gated, undone};
        // Session 225807: 15148 -> 3500 MB; back at 15 GB within a minute.
        assert!(undone(11_648 * MIB, 6_000 * MIB));
        assert!(!undone(11_648 * MIB, 5_824 * MIB));
        assert!(!undone(0, 0));
        let line = 3162 * MIB;
        assert_eq!(rest_gated(GIB, 0, 3000 * MIB, line), 30_000);
        assert_eq!(rest_gated(GIB, 1, 3000 * MIB, line), 60_000);
        assert_eq!(rest_gated(GIB, 3, 3000 * MIB, line), 240_000);
        assert_eq!(rest_gated(GIB, 4, 3000 * MIB, line), 480_000);
        assert_eq!(rest_gated(GIB, 9, 3000 * MIB, line), 480_000);
        // One that gave back little rests two minutes already; eight at most.
        assert_eq!(rest_gated(100 * MIB, 1, 3000 * MIB, line), 240_000);
        assert_eq!(rest_gated(100 * MIB, 3, 3000 * MIB, line), 480_000);
        // With less than half the line free, undone or not.
        assert_eq!(rest_gated(GIB, 4, 1500 * MIB, line), 30_000);
    }

    #[test]
    fn slices_begin_at_one_and_a_half_times_the_line_and_grow_toward_it() {
        use super::trim::slice_bytes;
        let line = 3200 * MIB;
        assert_eq!(slice_bytes(8 * GIB, line), 0);
        assert_eq!(slice_bytes(4800 * MIB, line), 0);
        assert_eq!(slice_bytes(4800 * MIB - 1, line), 64 * MIB);
        assert_eq!(slice_bytes(4000 * MIB, line), 288 * MIB);
        assert_eq!(slice_bytes(3200 * MIB + 1, line), 512 * MIB - 1);
        assert_eq!(slice_bytes(3200 * MIB, line), GIB);
        assert_eq!(slice_bytes(0, line), GIB);
        // No overflow with a line of many GiB.
        assert_eq!(slice_bytes(100_000 * MIB, 80_000 * MIB), 64 * MIB + 448 * MIB * 2 / 4);
    }

    #[test]
    fn only_committed_private_regions_and_unshared_unlocked_pages_are_released() {
        use super::trim::{BAD, LARGE, LOCKED, Page, SHARED, VALID, next_run, releasable, wanted};
        const COMMIT: u32 = 0x1000;
        const PRIVATE: u32 = 0x2_0000;
        let (reserve, free, mapped, image) = (0x2000, 0x1_0000, 0x4_0000, 0x100_0000);
        assert!(wanted(COMMIT, PRIVATE));
        assert!(!wanted(reserve, PRIVATE));
        assert!(!wanted(free, 0));
        // The driver's shader cache files and the card's mapped memory; the modules.
        assert!(!wanted(COMMIT, mapped));
        assert!(!wanted(COMMIT, image));
        // A protection (bits 4-14) and a share count (1-3) say nothing.
        assert!(releasable(VALID | 4 << 4 | 1 << 1));
        for not in [0, SHARED, VALID | SHARED, VALID | LOCKED, VALID | LARGE, VALID | BAD] {
            assert!(!releasable(not), "{not:#x}");
        }
        let pages: Vec<Page> = [0, VALID, VALID, VALID | LOCKED, VALID, 0, 0, VALID | SHARED, VALID]
            .iter()
            .enumerate()
            .map(|(i, &flags)| Page { at: i << 12, flags })
            .collect();
        assert_eq!(next_run(&pages, 0), Some((1, 2)));
        assert_eq!(next_run(&pages, 2), Some((2, 1)));
        assert_eq!(next_run(&pages, 3), Some((4, 1)));
        assert_eq!(next_run(&pages, 5), Some((8, 1)));
        assert_eq!(next_run(&pages, 9), None);
        assert_eq!(next_run(&pages, 20), None);
        assert_eq!(next_run(&pages[5..8], 0), None);
    }

    #[test]
    fn a_piece_whose_pages_come_back_is_left_alone_longer_each_time() {
        use super::trim::Hot;
        let mut hot = Hot::default();
        assert!(!hot.skip(7, 0));
        // A quarter back is not hot; more is.
        assert!(!hot.judge(7, 1024, 256, 10_000));
        assert!(!hot.skip(7, 10_000));
        assert!(hot.judge(7, 1024, 257, 10_000));
        assert!(hot.skip(7, 10_000) && hot.skip(7, 129_999) && !hot.skip(7, 130_000));
        assert!(!hot.skip(8, 10_000));
        assert_eq!((hot.held(10_000), hot.held(130_000)), (1, 0));
        // Hot again once released again: 4, 8, then 16 minutes and no more.
        for (time, minutes) in [(200_000, 4), (500_000, 8), (1_000_000, 16), (2_000_000, 16)] {
            assert!(hot.judge(7, 1024, 1024, time));
            assert!(hot.skip(7, time + minutes * 60_000 - 1) && !hot.skip(7, time + minutes * 60_000));
        }
        // Cold once: forgotten, and two minutes again the next time.
        assert!(!hot.judge(7, 1024, 0, 3_000_000));
        assert!(hot.judge(7, 1024, 600, 3_100_000));
        assert!(!hot.skip(7, 3_220_000));
        // A handful of pages says nothing either way.
        assert!(!hot.judge(9, 15, 15, 0));
        assert!(!hot.skip(9, 1));
    }
}

