//! The hitch recorder (diagnostics builds; `VICTORY_HITCH_LOG=0`: off).
//!
//! A normal run's log has frame times as means over a second only, so a
//! frame of 400 ms among thirty of 33 shows as "24 fps". At each of the
//! host's presents ([`presented`], from `crate::host`'s present, after the
//! swap chain's `Present` returned), a frame longer than [`HITCH_MS`] gets a
//! line of its own under `victory_gpu::hitch` with what went on over it:
//!
//! * a working-set trim (`crate::residency`'s `trim`) running over the frame
//!   or ended up to two seconds before it began, and what it released piece by
//!   piece (modes `slices` and `files`) over the frame;
//! * the process's page faults over the frame (`GetProcessMemoryInfo`'s
//!   `PageFaultCount`: soft and hard together; Windows has no cheap count of
//!   the hard ones of a process, so none is given) and its working set;
//! * host pipelines made over the frame and those still waiting;
//! * MB of textures uploaded, ms of the relay's landing and of asking the
//!   write watch (the bench's counters);
//! * the PC's free memory as last read (once a second) and the trim's line.
//!
//! Every [`SUMMARY_MS`] one line: the frames, those over 50/100/250/500 ms,
//! the longest, and how many of those over 100 ms had a trim near them. No
//! more than [`LINES_MOST`] frames are listed between two summaries (a
//! loading screen); the summary counts them all.
//!
//! A frame under the threshold costs two clock reads, one system call
//! (`GetProcessMemoryInfo`), a handful of relaxed loads and a lock only the
//! presenting thread takes; nothing is allocated before a line is written.
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// A frame longer than this many ms is listed.
const HITCH_MS: f32 = 100.0;
/// The steps of the summary, ms.
const STEPS: [f32; 4] = [50.0, 100.0, 250.0, 500.0];
/// A summary this many ms after the last.
const SUMMARY_MS: u64 = 60_000;
/// Frames listed between two summaries at most.
const LINES_MOST: u32 = 40;
/// A trim that ended this many ms before a frame began still counts as near it.
const TRIM_NEAR_MS: u64 = 2_000;

/// Host pipelines made and bytes of textures uploaded, never reset.
static PIPELINES: AtomicU64 = AtomicU64::new(0);
static TEXTURE_BYTES: AtomicU64 = AtomicU64::new(0);

/// A host pipeline was made (or given up).
#[inline]
pub(crate) fn pipeline_made() {
    PIPELINES.fetch_add(1, Relaxed);
}

/// `bytes` of a texture were read for its upload.
#[inline]
pub(crate) fn uploaded(bytes: u64) {
    TEXTURE_BYTES.fetch_add(bytes, Relaxed);
}

/// The frames between two summaries.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Window {
    pub frames: u32,
    /// Frames over each of [`STEPS`].
    pub over: [u32; 4],
    pub longest: f32,
    /// Of the frames over [`HITCH_MS`], those with a trim near them.
    pub with_trim: u32,
}

impl Window {
    const NEW: Self = Self { frames: 0, over: [0; 4], longest: 0.0, with_trim: 0 };

    /// A frame of `ms`, a trim near it or not. Whether it is to be listed.
    pub(crate) fn add(&mut self, ms: f32, trim: bool) -> bool {
        self.frames += 1;
        for (count, step) in self.over.iter_mut().zip(STEPS) {
            *count += u32::from(ms > step);
        }
        self.longest = self.longest.max(ms);
        let hitch = ms > HITCH_MS;
        self.with_trim += u32::from(hitch && trim);
        hitch
    }
}

/// How near a trim was to a frame that began at `frame.0` and ended at
/// `frame.1` (coarse ms): `None` if none ran over it or ended within
/// [`TRIM_NEAR_MS`] before it began, else how long before the frame began it
/// had ended (0: it ran over the frame). `trim`: when the last one began and
/// ended (began 0: none yet; ended under began: still running).
pub(crate) fn near_trim(frame: (u64, u64), trim: (u64, u64)) -> Option<u64> {
    let (began, ended) = trim;
    if began == 0 || began > frame.1 {
        return None;
    }
    if ended < began {
        return Some(0);
    }
    let before = frame.0.saturating_sub(ended);
    (before <= TRIM_NEAR_MS).then_some(before)
}

/// The counters as a present finds them: page faults, pipelines made, texture
/// bytes, landing us, asking ns, bytes the trim's slices released.
type Counters = [u64; 6];

struct State {
    /// The last present: when (and in coarse ms), and the counters then.
    last: Option<(Instant, u64, Counters)>,
    window: Window,
    /// When the window began, coarse ms (0: at the next present).
    began: u64,
    listed: u32,
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("VICTORY_HITCH_LOG").is_none_or(|v| v != "0");
        if on {
            tracing::info!(
                "hitch recorder: frames over {HITCH_MS} ms are listed, a summary every {} s (VICTORY_HITCH_LOG=0: off)",
                SUMMARY_MS / 1000
            );
        }
        on
    })
}

/// The process's page faults so far (a 32-bit count that wraps) and its working set, bytes.
fn process_memory() -> (u32, u64) {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: our own process and a sized structure.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    (c.PageFaultCount, c.WorkingSetSize as u64)
}

/// The host presented a frame.
pub(crate) fn presented() {
    if !on() {
        return;
    }
    static STATE: Mutex<State> = Mutex::new(State { last: None, window: Window::NEW, began: 0, listed: 0 });
    let (now, tick) = (Instant::now(), crate::host::coarse_ms().max(1));
    let (faults, set) = process_memory();
    let [landing, asking] = crate::bench::landing_asking();
    let counters: Counters = [
        u64::from(faults),
        PIPELINES.load(Relaxed),
        TEXTURE_BYTES.load(Relaxed),
        landing,
        asking,
        crate::residency::trim_released(),
    ];
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if s.began == 0 {
        s.began = tick;
    }
    if let Some((then, began, was)) = s.last.replace((now, tick, counters)) {
        let ms = (now - then).as_secs_f32() * 1e3;
        let trim = near_trim((began, tick), crate::residency::trim_span());
        if s.window.add(ms, trim.is_some()) {
            if s.listed < LINES_MOST {
                let d = |i: usize| counters[i].saturating_sub(was[i]);
                let (free, line) = crate::residency::free_and_line();
                tracing::warn!(
                    "hitch: a frame of {ms:.0} ms (frame {}): {}; {} page faults, working set {} MB; {} pipelines made ({} waiting); \
                     {:.1} MB of textures uploaded; landing {:.1} ms, asking {:.1} ms; {} MB of the PC's memory free (the trim's \
                     line {} MB, mode {}), {} MB released by its slices over the frame (or by the files trim)",
                    crate::frame::current(),
                    match trim {
                        None => "no trim near".to_string(),
                        Some(0) => "a trim ran over it".to_string(),
                        Some(before) => format!("a trim ended {before} ms before it began"),
                    },
                    (counters[0] as u32).wrapping_sub(was[0] as u32),
                    set >> 20,
                    d(1),
                    crate::pipeline::making(),
                    d(2) as f64 / 1e6,
                    d(3) as f64 / 1e3,
                    d(4) as f64 / 1e6,
                    free >> 20,
                    line >> 20,
                    crate::residency::trim_mode(),
                    d(5) >> 20,
                );
            }
            s.listed += 1;
        }
    }
    if tick.saturating_sub(s.began) >= SUMMARY_MS {
        let w = std::mem::replace(&mut s.window, Window::NEW);
        let listed = std::mem::take(&mut s.listed);
        let seconds = tick.saturating_sub(s.began) as f64 / 1e3;
        s.began = tick;
        drop(s);
        let (free, line) = crate::residency::free_and_line();
        tracing::info!(
            "hitches of the last {seconds:.0} s: {} frames, {} over 50 ms, {} over 100, {} over 250, {} over 500, the longest \
             {:.0} ms; of those over 100 ms {} had a trim running or ended within {} s before ({} listed above); {} MB of the \
             PC's memory free (the trim's line {} MB, mode {}), working set {} MB",
            w.frames,
            w.over[0],
            w.over[1],
            w.over[2],
            w.over[3],
            w.longest,
            w.with_trim,
            TRIM_NEAR_MS / 1000,
            listed.min(LINES_MOST),
            free >> 20,
            line >> 20,
            crate::residency::trim_mode(),
            set >> 20,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_counted_over_each_step_and_listed_over_a_hundred_ms() {
        let mut w = Window::default();
        assert!(!w.add(33.3, true));
        assert!(!w.add(50.0, false));
        assert!(!w.add(80.0, true));
        assert!(!w.add(100.0, true));
        assert!(w.add(100.5, false));
        assert!(w.add(260.0, true));
        assert!(w.add(1700.0, true));
        assert_eq!(w, Window { frames: 7, over: [5, 3, 2, 1], longest: 1700.0, with_trim: 2 });
    }

    #[test]
    fn a_trim_is_near_a_frame_it_ran_over_or_ended_two_seconds_before() {
        // None yet, or one that began after the frame.
        assert_eq!(near_trim((1000, 1200), (0, 0)), None);
        assert_eq!(near_trim((1000, 1200), (1300, 0)), None);
        // Running: began before the frame's end, not ended.
        assert_eq!(near_trim((1000, 1200), (900, 0)), Some(0));
        assert_eq!(near_trim((1000, 1200), (1100, 600)), Some(0));
        // Ended within the frame, and up to 2 s before it began.
        assert_eq!(near_trim((1000, 1200), (900, 1100)), Some(0));
        assert_eq!(near_trim((5000, 5200), (2000, 3000)), Some(2000));
        assert_eq!(near_trim((5001, 5200), (2000, 3000)), None);
        // A sweep that began and ended in the same tick.
        assert_eq!(near_trim((5000, 5200), (4500, 4500)), Some(500));
    }
}
