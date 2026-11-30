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
            trim::look(status.ullAvailPhys, status.ullTotalPhys);
        }
        return;
    }
    let Some(status) = memory_status() else { return };
    let (physical, commit) = (status.ullAvailPhys, status.ullAvailPageFile);
    HEADROOM.store(physical.min(commit), Ordering::Relaxed);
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
mod trim {
    use super::{GIB, MIB};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    static BUSY: AtomicBool = AtomicBool::new(false);
    /// When the last one ended (coarse ms; 0: none yet), and what it gave back, bytes.
    static LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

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

    fn working_set() -> u64 {
        use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        // SAFETY: our own process and a sized structure.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
        c.WorkingSetSize as u64
    }

    /// Asked once a second with the PC's free and whole memory.
    pub(super) fn look(physical: u64, total: u64) {
        let Some(line) = asked(total) else { return };
        if physical >= line {
            return;
        }
        let now = crate::host::coarse_ms();
        let last = LAST[0].load(Ordering::Relaxed);
        if last != 0 && now.saturating_sub(last) < rest(LAST[1].load(Ordering::Relaxed)) {
            return;
        }
        if BUSY.swap(true, Ordering::Relaxed) {
            return;
        }
        let spawned = std::thread::Builder::new().name("victory-trim".into()).spawn(move || {
            use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            let (set, began) = (working_set(), std::time::Instant::now());
            // SAFETY: our own process; the call takes pages out of its working set and changes
            // nothing they hold.
            let ok = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) } != 0;
            let took = began.elapsed().as_millis();
            let free = super::physical_free();
            let gave = free.saturating_sub(physical);
            tracing::warn!(
                target: "victory_gpu::memory",
                "the PC ran short of memory ({} MB free, under the line of {} MB): the process's memory it does not touch \
                 was handed back in {took} ms (VICTORY_TRIM=0: not done): {} -> {} MB in the working set, {} MB free now{}",
                physical / MIB,
                line / MIB,
                set / MIB,
                working_set() / MIB,
                free / MIB,
                if ok { "" } else { "; Windows refused" }
            );
            LAST[1].store(gave, Ordering::Relaxed);
            LAST[0].store(crate::host::coarse_ms().max(1), Ordering::Relaxed);
            BUSY.store(false, Ordering::Relaxed);
        });
        if spawned.is_err() {
            BUSY.store(false, Ordering::Relaxed);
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
}
