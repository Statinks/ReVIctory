//! What is recorded, and when. Every event goes into one buffer made ahead:
//! a write takes a place in it (one atomic addition) and nothing else, so it
//! can be done anywhere, the handler of write faults included.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// What an event is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// A span of ours.
    Span,
    /// A run of list calls: `a` calls, `b` ticks inside them.
    Calls,
    /// A wait on the object `a` (an address, or a handle's value); `b`: the
    /// value of the host's fence it stands for (0: none, [`COPY_QUEUE`]).
    Wait,
    /// The object `a` is signalled or released.
    Wake,
    /// A call of the kernel's that took long; `a` its bytes.
    Kernel,
    /// Lists went to the card: `a` the value signalled behind them, `b` the
    /// place of their timestamps plus one.
    Sent,
    /// A present came back: a frame ends.
    Frame,
    /// The title is told something: `b` is stored at `a` (a fence, or what
    /// a list writes when it has run).
    Told,
    /// The title asked a fence (`a`) for its value and got `b`, again and
    /// again from the beginning to the end.
    Poll,
    /// Where a thread of the title's was: `a` the instruction, the stack
    /// what on its stack may be return addresses.
    Sample,
}

/// The `b` of a wait for the card's copy queue.
pub(super) const COPY_QUEUE: u64 = u64::MAX;

#[derive(Clone, Copy, Debug)]
pub(super) struct Event {
    pub(super) t0: u64,
    pub(super) t1: u64,
    pub(super) a: u64,
    pub(super) b: u64,
    pub(super) name: &'static str,
    pub(super) thread: u32,
    /// Its place among the stacks, plus one (0: none).
    pub(super) stack: u32,
    pub(super) cpu: u16,
    pub(super) kind: Kind,
}

struct Slot {
    event: std::cell::UnsafeCell<std::mem::MaybeUninit<Event>>,
    written: AtomicBool,
}

/// Events kept, and stacks.
const EVENTS: usize = 1 << 20;
const STACKS: usize = 1 << 17;
/// Return addresses of a stack.
pub(super) const DEPTH: usize = 14;

static ON: AtomicBool = AtomicBool::new(false);
/// Events and stacks go round their buffers, the oldest written over: a
/// recording that waits for a long frame ([`Catch`]).
static RING: AtomicBool = AtomicBool::new(false);
static SLOTS: AtomicPtr<Slot> = AtomicPtr::new(std::ptr::null_mut());
static NEXT: AtomicUsize = AtomicUsize::new(0);
static STACK: AtomicPtr<[usize; DEPTH]> = AtomicPtr::new(std::ptr::null_mut());
static NEXT_STACK: AtomicUsize = AtomicUsize::new(0);

/// [`ticks`] per second.
pub(crate) fn frequency() -> u64 {
    static TICKS: OnceLock<u64> = OnceLock::new();
    *TICKS.get_or_init(|| {
        let mut ticks = 0;
        // SAFETY: a valid out pointer.
        unsafe { windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut ticks) };
        ticks.max(1) as u64
    })
}

/// The performance counter: the clock the card's is calibrated against.
pub(crate) fn ticks() -> u64 {
    let mut ticks = 0;
    // SAFETY: a valid out pointer.
    unsafe { windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut ticks) };
    ticks as u64
}

pub(super) fn micros(ticks: u64) -> u64 {
    ticks.saturating_mul(1_000_000) / frequency()
}

/// Whether the recording under way goes round its buffers.
pub(crate) fn ring() -> bool {
    RING.load(Ordering::Relaxed)
}

/// Whether events are recorded now.
#[inline(always)]
pub(crate) fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub(super) fn thread() -> u32 {
    thread_local!(static ID: Cell<u32> = const { Cell::new(0) });
    ID.with(|id| {
        if id.get() == 0 {
            // SAFETY: a plain query.
            id.set(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
        }
        id.get()
    })
}

/// Records an event of this thread.
pub(super) fn put(kind: Kind, name: &'static str, t: (u64, u64), a: u64, b: u64, stack: u32) {
    put_of(thread(), kind, name, t, a, b, stack);
}

/// Records an event of `thread`.
fn put_of(thread: u32, kind: Kind, name: &'static str, (t0, t1): (u64, u64), a: u64, b: u64, stack: u32) {
    let slots = SLOTS.load(Ordering::Acquire);
    if slots.is_null() {
        return;
    }
    let mut at = NEXT.fetch_add(1, Ordering::Relaxed);
    if at >= EVENTS {
        if !RING.load(Ordering::Relaxed) {
            return;
        }
        at %= EVENTS;
    }
    // SAFETY: a plain query.
    let cpu = unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessorNumber() } as u16;
    let event = Event { t0, t1, a, b, name, thread, stack, cpu, kind };
    // SAFETY: within the buffer, and this place was given to this call alone
    // (round the buffer, to the call a million events later).
    unsafe {
        let slot = &*slots.add(at);
        (*slot.event.get()).write(event);
        slot.written.store(true, Ordering::Release);
    }
}

/// The caller's stack: its place, plus one (round the buffer: how many were
/// kept before it, plus one).
fn stack() -> u32 {
    let stacks = STACK.load(Ordering::Acquire);
    if stacks.is_null() {
        return 0;
    }
    let at = NEXT_STACK.fetch_add(1, Ordering::Relaxed);
    if at >= STACKS && !RING.load(Ordering::Relaxed) {
        return 0;
    }
    let mut frames = [0usize; DEPTH];
    // SAFETY: room for `DEPTH` return addresses; the place was given to this
    // call alone.
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(
            1,
            DEPTH as u32,
            frames.as_mut_ptr().cast(),
            std::ptr::null_mut(),
        );
        stacks.add(at % STACKS).write(frames);
    }
    (at as u32).wrapping_add(1)
}

/// Shorter spans of ours are not kept (microseconds).
const SHORTEST: u64 = 5;
/// The stack of a wait or a list call this long is kept (microseconds).
const DEEP: u64 = 50;

/// A span of ours: from where it is made until it is dropped.
pub struct Span {
    name: &'static str,
    /// When it began (0: nothing is recorded).
    began: u64,
}

/// A span named `name`.
#[inline(always)]
pub fn span(name: &'static str) -> Span {
    Span {
        name,
        began: if on() { ticks() } else { 0 },
    }
}

impl Span {
    /// The span ends here and another begins.
    #[inline(always)]
    pub fn next(&mut self, name: &'static str) {
        self.close();
        (self.name, self.began) = (name, if on() { ticks() } else { 0 });
    }

    /// The span ends here.
    #[inline(always)]
    pub fn end(self) {}

    fn close(&mut self) {
        let began = std::mem::take(&mut self.began);
        if began != 0 {
            let now = ticks();
            if micros(now - began) >= SHORTEST {
                put(Kind::Span, self.name, (began, now), 0, 0, 0);
            }
        }
    }
}

impl Drop for Span {
    #[inline(always)]
    fn drop(&mut self) {
        if self.began != 0 {
            self.close();
        }
    }
}

/// List calls closer than this (microseconds) are one event.
const RUN_GAP: u64 = 10;

/// A list call of the title's that took `took` has returned.
pub(crate) fn called(took: std::time::Duration) {
    if !on() {
        return;
    }
    let inside = (took.as_nanos() as u64).saturating_mul(frequency()) / 1_000_000_000;
    let t1 = ticks();
    let t0 = t1 - inside;
    thread_local! {
        /// The run under way: from, to, calls, ticks inside them.
        static RUN: Cell<(u64, u64, u64, u64)> = const { Cell::new((0, 0, 0, 0)) };
    }
    RUN.with(|run| {
        let (from, to, calls, sum) = run.get();
        if calls > 0 && micros(t0.saturating_sub(to)) < RUN_GAP {
            run.set((from, t1, calls + 1, sum + inside));
            return;
        }
        if calls > 0 {
            put(Kind::Calls, "list calls", (from, to), calls, sum, 0);
        }
        run.set((t0, t1, 1, inside));
    });
    if micros(inside) >= DEEP {
        put(Kind::Span, "a long list call", (t0, t1), 0, 0, stack());
    }
}

thread_local! {
    /// What the wait this thread makes now stands for ([`card_wait`]).
    static CARD: Cell<u64> = const { Cell::new(0) };
}

/// While it lives, this thread's waits are for the card.
pub(crate) struct CardWait(());

/// This thread's waits are for the card to reach `fence` (`None`: for its
/// copy queue) until what comes back is dropped.
pub(crate) fn card_wait(fence: Option<u64>) -> CardWait {
    CARD.with(|c| c.set(fence.unwrap_or(COPY_QUEUE)));
    CardWait(())
}

impl Drop for CardWait {
    fn drop(&mut self) {
        CARD.with(|c| c.set(0));
    }
}

/// This thread waited on `object` with `name` since `t0`.
pub(super) fn waited(name: &'static str, object: u64, t0: u64) {
    let t1 = ticks();
    let us = micros(t1 - t0);
    if us >= 2 {
        let stack = if us >= DEEP { stack() } else { 0 };
        put(Kind::Wait, name, (t0, t1), object, CARD.with(Cell::get), stack);
    }
}

/// `object` is about to be signalled.
pub(super) fn woken(name: &'static str, object: u64) {
    let t = ticks();
    put(Kind::Wake, name, (t, t), object, 0, 0);
}

/// A call of the kernel's on `bytes` began at `t0`.
pub(super) fn kernel(name: &'static str, bytes: u64, t0: u64) {
    let t1 = ticks();
    if micros(t1 - t0) >= 20 {
        put(Kind::Kernel, name, (t0, t1), bytes, 0, 0);
    }
}

/// Lists went to the card between `t0` ([`ticks`]) and now, the value
/// `fence` signalled behind them, with the timestamps at `stamp`.
pub(crate) fn sent(t0: u64, fence: u64, stamp: Option<usize>) {
    if on() {
        put(Kind::Sent, "ExecuteCommandLists", (t0, ticks()), fence, stamp.map_or(0, |s| s as u64 + 1), 0);
    }
}

/// `value` is being stored at `at`, where the title looks for it.
#[inline(always)]
pub(crate) fn told(name: &'static str, at: usize, value: u64) {
    if on() {
        let t = ticks();
        put(Kind::Told, name, (t, t), at as u64, value, 0);
    }
}

/// The title asked the fence at `at` for its value, which is `value`.
#[inline(always)]
pub(crate) fn polled(at: usize, value: u64) {
    if !on() {
        return;
    }
    thread_local! {
        /// The same answer, again and again: fence, value, from, to.
        static SAME: Cell<(usize, u64, u64, u64)> = const { Cell::new((0, 0, 0, 0)) };
    }
    let t = ticks();
    SAME.with(|same| {
        let (fence, was, from, to) = same.get();
        if (fence, was) == (at, value) && micros(t.saturating_sub(to)) < 1000 {
            same.set((at, value, from, t));
            return;
        }
        if fence != 0 && micros(to.saturating_sub(from)) >= 100 {
            put(Kind::Poll, "asks a fence", (from, to), fence as u64, was, 0);
        }
        same.set((at, value, t, t));
    });
}

/// Threads of the title's that submit or present.
static TITLES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// This thread is one of the title's that submit: what it does is sampled.
#[inline(always)]
pub(crate) fn title_thread() {
    if !on() {
        return;
    }
    let id = thread();
    for place in &TITLES {
        match place.load(Ordering::Relaxed) {
            there if there == id => return,
            0 if place.compare_exchange(0, id, Ordering::Relaxed, Ordering::Relaxed).is_ok() => return,
            _ => {}
        }
    }
}

/// Threads besides the title's submitting ones that are sampled: those
/// without a name of ours (the title's own, the driver's) that ran most in
/// the recording's first 60 ms.
const MORE: usize = 10;

/// Looks every quarter of a millisecond where the title's submitting threads
/// are, while the recording goes on: what they do outside our calls (a loop
/// on a value in memory has no event of its own). And every half of one, once
/// they are picked, where the busiest threads without a name of ours are
/// ([`MORE`]): what the title's own threads spend their time in.
fn sample() {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, CONTEXT_CONTROL_AMD64, GetThreadContext};
    use windows_sys::Win32::System::Threading::{
        OpenThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SUSPEND_RESUME,
    };
    /// `GetThreadContext` wants a 16-byte aligned context.
    #[repr(C, align(16))]
    struct Aligned(CONTEXT);
    let mut open: Vec<(u32, *mut std::ffi::c_void)> = Vec::new();
    // No thread is held while these are taken (they allocate and lock).
    let first = super::report::Threads::now();
    let pick_at = ticks() + frequency() * 60 / 1000;
    let mut more: Option<Vec<u32>> = None;
    while on() {
        if more.is_none() && ticks() >= pick_at {
            more = Some(first.busiest_unnamed(&super::report::Threads::now(), MORE));
        }
        let mut ids = [0u32; 4 + MORE];
        for (id, place) in ids.iter_mut().zip(&TITLES) {
            *id = place.load(Ordering::Relaxed);
        }
        for (i, &id) in more.iter().flatten().enumerate().take(MORE) {
            if !ids[..4].contains(&id) {
                ids[4 + i] = id;
            }
        }
        for id in ids {
            if id == 0 {
                continue;
            }
            let thread = match open.iter().find(|o| o.0 == id) {
                Some(o) => o.1,
                None => {
                    // SAFETY: a thread of our own process.
                    let handle = unsafe { OpenThread(THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT, 0, id) };
                    open.push((id, handle));
                    handle
                }
            };
            if thread.is_null() {
                continue;
            }
            let mut words = [0usize; 64];
            // SAFETY: zeroed is a valid CONTEXT; the thread is another one of
            // this process and runs on before anything here allocates or
            // locks; its stack is read from its pointer to the end of that
            // page alone.
            let at = unsafe {
                let mut context = Aligned(std::mem::zeroed());
                context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
                if SuspendThread(thread) == u32::MAX {
                    continue;
                }
                let known = GetThreadContext(thread, &mut context.0) != 0;
                if known {
                    let sp = context.0.Rsp as usize & !7;
                    let n = ((sp | 0xfff) + 1 - sp) / 8;
                    for (i, word) in words.iter_mut().enumerate().take(n) {
                        *word = (sp as *const usize).add(i).read_volatile();
                    }
                }
                ResumeThread(thread);
                if known { context.0.Rip as usize } else { 0 }
            };
            let t = ticks();
            // What lies near the instruction may be a return address; where
            // the instruction is the system's, all of it may tell something.
            let mut frames = [0usize; DEPTH];
            let near = words.iter().copied().filter(|w| *w != 0 && (at >> 40 == 0x7f || w.abs_diff(at) < 0x1000_0000));
            for (frame, word) in frames.iter_mut().zip(near) {
                *frame = word;
            }
            put_of(id, Kind::Sample, "a sample", (t, t), at as u64, 0, keep(frames));
        }
        let until = ticks() + frequency() / if more.as_ref().is_some_and(|m| !m.is_empty()) { 2000 } else { 4000 };
        while ticks() < until {
            std::hint::spin_loop();
        }
    }
    for (_, handle) in open {
        // SAFETY: opened above.
        unsafe { CloseHandle(handle) };
    }
}

/// `frames` among the stacks: its place, plus one.
fn keep(frames: [usize; DEPTH]) -> u32 {
    let stacks = STACK.load(Ordering::Acquire);
    let at = NEXT_STACK.fetch_add(1, Ordering::Relaxed);
    if stacks.is_null() || (at >= STACKS && !RING.load(Ordering::Relaxed)) {
        return 0;
    }
    // SAFETY: the place was given to this call alone.
    unsafe { stacks.add(at % STACKS).write(frames) };
    (at as u32).wrapping_add(1)
}

/// What was asked for.
struct Asked {
    file: std::path::PathBuf,
    /// Seconds after which a recording begins, for each.
    after: Vec<f64>,
    frames: u64,
    started: std::time::Instant,
    /// A long frame is waited for, from so many seconds on.
    catch: Option<Catch>,
    catch_from: f64,
}

/// A recording that waits for a long frame: `VICTORY_TIMELINE_CATCH=<ms>[,<most>]`
/// beside `VICTORY_TIMELINE`. From `VICTORY_TIMELINE_AT` seconds (60) on it
/// records round its buffers (the last five seconds or so are in them); a
/// frame of `ms` or longer is written with the [`CATCH_BEFORE`] frames
/// before it and the [`CATCH_AFTER`] after it, as
/// `<file>.catch-<n>-<its ms>ms.json/.txt`, and the next is waited for
/// [`CATCH_REST`] seconds later. While it waits the sampler runs (a core
/// of the PC's, and the title's threads held some hundred times a second).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Catch {
    ms: f64,
    /// Not more of them a run.
    most: usize,
}

const CATCH_MOST: usize = 12;
const CATCH_REST: u64 = 15;
const CATCH_BEFORE: usize = 3;
const CATCH_AFTER: u64 = 2;

/// `<ms>[,<most>]`.
fn parse_catch(text: &str) -> Option<Catch> {
    let mut parts = text.splitn(2, ',');
    let ms = parts.next()?.trim().parse::<f64>().ok().filter(|ms| *ms >= 1.0)?;
    let most = parts.next().and_then(|m| m.trim().parse().ok()).unwrap_or(CATCH_MOST);
    Some(Catch { ms, most })
}

/// What a recording round the buffers is written for.
struct Hit {
    /// Frames still to record.
    left: u64,
    /// What ended from here on is written (ticks).
    since: u64,
    label: String,
    /// A long frame (not one asked for by name).
    caught: bool,
}

/// `<from s>[+<from s>..],<frames>,<file>`, or a file alone.
fn parse(text: &str) -> (Option<(Vec<f64>, u64)>, &str) {
    let mut parts = text.splitn(3, ',');
    let three = (parts.next(), parts.next(), parts.next());
    if let (Some(from), Some(frames), Some(file)) = three
        && let Ok(from) = from.split('+').map(|f| f.trim().parse::<f64>()).collect::<Result<Vec<f64>, _>>()
        && let Ok(frames) = frames.trim().parse::<u64>()
    {
        return (Some((from, frames)), file);
    }
    (None, text)
}

/// The variables, read once (before the title runs: its imports are bound
/// by them).
fn asked() -> Option<&'static Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    ASKED
        .get_or_init(|| {
            let file = std::env::var_os("VICTORY_TIMELINE").filter(|v| !v.is_empty())?;
            let number = |name: &str| std::env::var(name).ok().and_then(|v| v.trim().parse::<f64>().ok());
            let text = file.to_string_lossy();
            let (when, file) = parse(&text);
            let catch = std::env::var("VICTORY_TIMELINE_CATCH").ok().and_then(|v| parse_catch(&v));
            let from = number("VICTORY_TIMELINE_AT").unwrap_or(60.0);
            // (Waiting for a long frame, no recording by the clock unless
            // its times are given.)
            let (after, frames) = when.unwrap_or_else(|| {
                (
                    if catch.is_some() { Vec::new() } else { vec![from] },
                    number("VICTORY_TIMELINE_FRAMES").map_or(3, |n| n as u64),
                )
            });
            Some(Asked {
                file: file.into(),
                after,
                frames: frames.clamp(1, 60),
                started: std::time::Instant::now(),
                catch,
                catch_from: from,
            })
        })
        .as_ref()
}

/// Whether a timeline was asked for.
pub(super) fn wanted() -> bool {
    asked().is_some()
}

/// Where the recording is.
struct Stage {
    ready: bool,
    began: bool,
    frames: u64,
    /// Recordings made, and whether one is being written.
    made: usize,
    writing: bool,
    before: Option<super::report::Threads>,
    /// A recording is under way (getting ready, recording or being written),
    /// and its name if it was asked for by name ([`request`]).
    going: bool,
    label: Option<String>,
    /// The recording under way waits for a long frame ([`Catch`]): the
    /// last presents (ticks), what it is written for once that is known,
    /// those written so far, when the last was, and when the threads'
    /// clocks were last read.
    catching: bool,
    presents: std::collections::VecDeque<u64>,
    hit: Option<Hit>,
    caught: usize,
    rested: Option<std::time::Instant>,
    snapped: u64,
}

/// A recording asked for now, by its name ([`request`]).
static REQUEST: Mutex<Option<String>> = Mutex::new(None);

/// Asks for a recording from the next present on, written beside the file
/// of `VICTORY_TIMELINE` with `name` before its ending (the bench's
/// `timeline <name>`). Only where `VICTORY_TIMELINE` was set at the start
/// (the title's imports are bound then), and one at a time.
pub(crate) fn request(name: &str) -> Result<(), String> {
    if asked().is_none() {
        return Err("no timeline: VICTORY_TIMELINE was not set at the start".to_string());
    }
    let mut request = REQUEST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(waiting) = request.as_ref() {
        return Err(format!("timeline {waiting} not begun yet"));
    }
    *request = Some(name.to_string());
    Ok(())
}

/// The title's present came back.
pub(crate) fn presented() {
    let Some(asked) = asked() else {
        return;
    };
    static STAGE: Mutex<Stage> = Mutex::new(Stage {
        ready: false,
        began: false,
        frames: 0,
        made: 0,
        writing: false,
        before: None,
        going: false,
        label: None,
        catching: false,
        presents: std::collections::VecDeque::new(),
        hit: None,
        caught: 0,
        rested: None,
        snapped: 0,
    });
    let mut stage = STAGE.lock().unwrap_or_else(|e| e.into_inner());
    if stage.writing {
        return;
    }
    let after = asked.after.get(stage.made).copied();
    if !stage.going {
        // The next of the times asked for has come, or one was asked for
        // now ([`request`]).
        let passed = asked.started.elapsed().as_secs_f64();
        let timed = after.is_some_and(|a| passed >= a);
        if !timed {
            if let Some(name) = REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take() {
                stage.label = Some(name);
            } else {
                // Or a long frame is waited for.
                let rested = stage.rested.is_none_or(|r| r.elapsed().as_secs() >= CATCH_REST);
                let more = asked.catch.is_some_and(|c| stage.caught < c.most);
                if !(more && rested && passed >= asked.catch_from) {
                    return;
                }
                stage.catching = true;
            }
        }
        stage.going = true;
    }
    if !stage.ready {
        // The buffers, the card's lists and the threads' clocks take a
        // while: the recording begins two frames later.
        stage.ready = true;
        make_room();
        crate::host::timeline_ready();
        return;
    }
    if !stage.began {
        stage.began = true;
        stage.before = Some(super::report::Threads::now());
        if stage.catching {
            let ms = asked.catch.map_or(0.0, |c| c.ms);
            tracing::info!(file = %asked.file.display(), ms, "the timeline waits for a long frame (VICTORY_TIMELINE_CATCH)");
        } else {
            tracing::info!(file = %asked.file.display(), frames = asked.frames, "the timeline begins (VICTORY_TIMELINE)");
        }
        begin(stage.catching);
        if std::thread::Builder::new().name("victory-sample".into()).spawn(sample).is_err() {
            tracing::warn!("the timeline is without samples of the title's threads");
        }
        let now = ticks();
        frame();
        stage.snapped = now;
        stage.presents.clear();
        stage.presents.push_back(now);
        return;
    }
    let now = ticks();
    frame();
    if stage.catching {
        let last = stage.presents.back().copied();
        stage.presents.push_back(now);
        while stage.presents.len() > CATCH_BEFORE + 2 {
            stage.presents.pop_front();
        }
        if stage.hit.is_none() {
            let took = last.map_or(0.0, |l| micros(now.saturating_sub(l)) as f64 / 1000.0);
            if let Some(name) = REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take() {
                // One asked for by name: the frames from here on.
                stage.before = Some(super::report::Threads::now());
                stage.hit = Some(Hit {
                    left: asked.frames,
                    since: now,
                    label: name,
                    caught: false,
                });
            } else if asked.catch.is_some_and(|c| took >= c.ms) {
                let since = stage.presents.front().copied().unwrap_or(now);
                let label = format!("catch-{}-{took:.0}ms", stage.caught + 1);
                tracing::warn!(ms = took, name = %label, "the timeline caught a long frame (VICTORY_TIMELINE_CATCH)");
                stage.hit = Some(Hit {
                    left: CATCH_AFTER,
                    since,
                    label,
                    caught: true,
                });
            } else {
                // The threads' clocks, for what is written, are not older
                // than two seconds.
                if micros(now.saturating_sub(stage.snapped)) >= 2_000_000 {
                    stage.snapped = now;
                    stage.before = Some(super::report::Threads::now());
                }
                return;
            }
        }
        if let Some(hit) = stage.hit.as_mut()
            && hit.left > 0
        {
            hit.left -= 1;
            return;
        }
    } else {
        stage.frames += 1;
        if stage.frames < asked.frames {
            return;
        }
    }
    stage.writing = true;
    let before = stage.before.take().unwrap_or_default();
    let hit = stage.hit.take();
    let since = hit.as_ref().map(|h| h.since);
    let caught = hit.as_ref().is_some_and(|h| h.caught);
    // Several recordings: a file each; one asked for by name: its name.
    let ending = asked.file.extension().map_or("json".into(), |e| e.to_string_lossy().into_owned());
    let label = stage.label.take().or(hit.map(|h| h.label));
    let file = match (&label, asked.after.len()) {
        (Some(name), _) => asked.file.with_extension(format!("{name}.{ending}")),
        (None, 1) => asked.file.clone(),
        (None, _) => asked.file.with_extension(format!("{:.0}.{ending}", after.unwrap_or(0.0))),
    };
    let timed = label.is_none();
    drop(stage);
    let write = move || {
        let after = super::report::Threads::now();
        // The spans under way at the last present end first.
        std::thread::sleep(std::time::Duration::from_millis(250));
        let data = end(since);
        super::report::write(&file, data, &before, &after, crate::host::timeline_stamps());
        crate::host::timeline_restart();
        let mut stage = STAGE.lock().unwrap_or_else(|e| e.into_inner());
        (stage.began, stage.frames, stage.writing, stage.going) = (false, 0, false, false);
        if std::mem::take(&mut stage.catching) {
            stage.presents.clear();
            stage.rested = Some(std::time::Instant::now());
            stage.caught += usize::from(caught);
        }
        if timed {
            stage.made += 1;
        }
        tracing::info!(file = %file.display(), "the timeline is written (VICTORY_TIMELINE)");
    };
    if std::thread::Builder::new().name("victory-timeline".into()).spawn(write).is_err() {
        tracing::warn!("no thread to write the timeline");
    }
}

/// A frame ends now.
pub(super) fn frame() {
    let t = ticks();
    put(Kind::Frame, "present", (t, t), 0, 0, 0);
}

/// Makes the buffers (kept for good: a thread may be about to write).
pub(super) fn make_room() {
    if !SLOTS.load(Ordering::Acquire).is_null() {
        return;
    }
    fn zeroed<T>(n: usize) -> *mut T {
        let layout = std::alloc::Layout::array::<T>(n).expect("a small number");
        // SAFETY: not of no size.
        unsafe { std::alloc::alloc_zeroed(layout) }.cast()
    }
    STACK.store(zeroed(STACKS), Ordering::Release);
    SLOTS.store(zeroed(EVENTS), Ordering::Release);
}

/// Recording starts; `ring`: round the buffers until it ends.
pub(super) fn begin(ring: bool) {
    RING.store(ring, Ordering::SeqCst);
    ON.store(true, Ordering::SeqCst);
}

/// What was recorded, in no order.
pub(super) struct Data {
    pub(super) events: Vec<Event>,
    pub(super) stacks: Vec<[usize; DEPTH]>,
    /// Events there was no room for.
    pub(super) lost: usize,
}

/// Recording ends. `since`: of a recording round the buffers, only what
/// ended at or after that many ticks is given.
pub(super) fn end(since: Option<u64>) -> Data {
    ON.store(false, Ordering::SeqCst);
    // Those about to write do.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let taken = NEXT.load(Ordering::SeqCst);
    TITLES.iter().for_each(|t| t.store(0, Ordering::SeqCst));
    let slots = SLOTS.load(Ordering::Acquire);
    let mut events = Vec::with_capacity(if since.is_some() { 1 << 16 } else { taken.min(EVENTS) });
    // The oldest event still in the buffer.
    let mut oldest = u64::MAX;
    for at in 0..taken.min(EVENTS) {
        // SAFETY: within the buffer; nothing writes now.
        unsafe {
            let slot = &*slots.add(at);
            if slot.written.load(Ordering::Acquire) {
                let event = (*slot.event.get()).assume_init();
                slot.written.store(false, Ordering::Release);
                oldest = oldest.min(event.t1);
                if since.is_none_or(|s| event.t1 >= s) {
                    events.push(event);
                }
            }
        }
    }
    NEXT.store(0, Ordering::SeqCst);
    let given = NEXT_STACK.swap(0, Ordering::SeqCst);
    RING.store(false, Ordering::SeqCst);
    let kept = STACK.load(Ordering::Acquire);
    let Some(since) = since else {
        // SAFETY: that many were given out; each was written before the
        // event that names it.
        let stacks = unsafe { std::slice::from_raw_parts(kept, given.min(STACKS)) }.to_vec();
        return Data {
            events,
            stacks,
            lost: taken.saturating_sub(EVENTS),
        };
    };
    // Round the buffers: the stacks of the events given alone, those not
    // written over since.
    let mut stacks = Vec::new();
    for event in &mut events {
        let Some(count) = (event.stack as usize).checked_sub(1) else {
            continue;
        };
        event.stack = 0;
        if count < given && given - count <= STACKS {
            // SAFETY: within the buffer; written before the event that names it.
            stacks.push(unsafe { kept.add(count % STACKS).read() });
            event.stack = stacks.len() as u32;
        }
    }
    // The card's times of the last submissions alone are still there
    // (`crate::host`'s stamps go round as well).
    let mut sent: Vec<usize> = (0..events.len()).filter(|&i| events[i].kind == Kind::Sent).collect();
    sent.sort_unstable_by_key(|&i| std::cmp::Reverse(events[i].t0));
    for &i in sent.iter().skip(STAMPS_KEPT) {
        events[i].b = 0;
    }
    Data {
        events,
        stacks,
        // Events from `since` on were written over if the buffer does not
        // reach back that far.
        lost: if taken > EVENTS && oldest > since { taken - EVENTS } else { 0 },
    }
}

/// Submissions whose times on the card are kept round the buffer (`MOST` of
/// `crate::host`'s stamps).
pub(crate) const STAMPS_KEPT: usize = 1024;

/// Objects threads stand at now, by a hash of theirs: releases of a lock
/// nobody waits for are not recorded.
static STOOD_AT: [AtomicU32; 4096] = [const { AtomicU32::new(0) }; 4096];

fn place(object: u64) -> &'static AtomicU32 {
    &STOOD_AT[(object.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize]
}

/// This thread is about to wait for `object`, until what comes back is
/// dropped.
pub(super) fn standing(object: u64) -> Standing {
    place(object).fetch_add(1, Ordering::SeqCst);
    Standing(object)
}

/// See [`standing`].
pub(super) struct Standing(u64);

impl Drop for Standing {
    fn drop(&mut self) {
        place(self.0).fetch_sub(1, Ordering::SeqCst);
    }
}

/// Whether a thread may wait for `object`.
pub(super) fn stood_at(object: u64) -> bool {
    place(object).load(Ordering::SeqCst) != 0
}

/// The tests that record take turns: there is one recorder.
#[cfg(test)]
pub(super) static TEST: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::parse;

    /// Round the buffer the newest events are there, with their stacks, and
    /// only those from the asked moment on are given.
    #[test]
    fn round_the_buffer_the_last_events_are_kept() {
        use super::{DEPTH, EVENTS, Kind, STACKS, begin, end, keep, make_room, put, ring};
        let _one = super::TEST.lock().unwrap_or_else(|e| e.into_inner());
        make_room();
        begin(true);
        assert!(ring());
        let n = EVENTS as u64 + 1000;
        // (Stacks go round too: more than there is room for.)
        for i in 0..STACKS + 10 {
            keep([i; DEPTH]);
        }
        for i in 1..=n {
            let stack = if i == n { keep([7; DEPTH]) } else { 0 };
            put(Kind::Told, "a test's", (i, i), 0, i, stack);
        }
        let data = end(Some(n - 499));
        assert!(!ring());
        let mine: Vec<_> = data.events.iter().filter(|e| e.name == "a test's").collect();
        assert_eq!(mine.len(), 500);
        assert!(mine.iter().all(|e| e.b >= n - 499));
        assert_eq!(data.lost, 0, "the buffer reaches back further than was asked");
        let last = mine.iter().find(|e| e.b == n).unwrap();
        assert_eq!(data.stacks[last.stack as usize - 1], [7; DEPTH]);
        // Asked for more than the buffer holds: said lost.
        begin(true);
        for i in 1..=n {
            put(Kind::Told, "a test's", (i + 10, i + 10), 0, i, 0);
        }
        let data = end(Some(1));
        assert!(data.lost >= 1000, "{}", data.lost);
        // Not round the buffer, what has no room is left out as before.
        begin(false);
        for i in 1..=n {
            put(Kind::Told, "a test's", (i, i), 0, i, 0);
        }
        let data = end(None);
        assert!(data.lost >= 1000);
        assert!(data.events.iter().filter(|e| e.name == "a test's").all(|e| e.b <= EVENTS as u64));
    }

    #[test]
    fn a_timeline_is_asked_for_by_seconds_frames_and_a_file() {
        assert_eq!(parse("120,20,D:/a.json"), (Some((vec![120.0], 20)), "D:/a.json"));
        assert_eq!(parse("120+130.5,20,D:/a,b.json"), (Some((vec![120.0, 130.5], 20)), "D:/a,b.json"));
        assert_eq!(parse("D:/a,1,2.json"), (None, "D:/a,1,2.json"));
        assert_eq!(parse("D:/a.json"), (None, "D:/a.json"));
    }

    #[test]
    fn a_long_frame_is_asked_for_by_its_ms() {
        use super::{CATCH_MOST, Catch, parse_catch};
        assert_eq!(parse_catch("100"), Some(Catch { ms: 100.0, most: CATCH_MOST }));
        assert_eq!(parse_catch(" 80.5, 3"), Some(Catch { ms: 80.5, most: 3 }));
        assert_eq!(parse_catch("0"), None);
        assert_eq!(parse_catch("on"), None);
    }
}
