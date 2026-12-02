//! Diagnostics: a controlled benchmark that a terminal drives while the
//! title runs (`VICTORY_BENCH=1`; off otherwise, and not built without
//! diagnostics). A named pipe, `\\.\pipe\victory-bench` (default security,
//! remote clients refused, one client at a time), takes one command a line
//! and answers each with one line, `ok ...` or `err ...`:
//!
//! - `ping`
//! - `mark <label>`: a segment named `<label>` begins at the next present
//!   (the one under way, if any, ends there).
//! - `end`: the segment under way ends at the next present.
//! - `stats`: the last finished segment, one line of `key=value` (it waits up
//!   to 3 s for `mark`/`end` sent before it to be done).
//! - `set <VICTORY_X> on|off`: a live override that `crate::ab::pick` (and
//!   `toggled!`) honor first; only for the switches named in
//!   `VICTORY_LIVE=<switch,..>`, the others are refused.
//! - `cheat <text>`: through the sink the overlay side registers
//!   ([`set_cheat_sink`]).
//! - `shot <name>`: the next presented frame saved as `<name>.png`.
//! - `timeline <name>`: a timeline's recording from the next present on,
//!   beside the file of `VICTORY_TIMELINE` as `<file>.<name>.json` (only where
//!   `VICTORY_TIMELINE` was set at the start; `crate::timeline`).
//! - `run <plan file>`: runs a plan (below) on a thread of its own.
//! - `stop`: stops it (the segment it has open is dropped, not written).
//! - `status`: `idle` or the plan's step, segments written, the folder.
//!
//! Labels and shot names: 1 to 64 of `A-Z a-z 0-9 . _ -`.
//!
//! A segment is the present intervals from its mark to its end, the first
//! second left out (as `crate::ab` does). At its end it is logged as
//! "bench segment <label>: ..." and added as a row to
//! `%LOCALAPPDATA%\revictory\bench\<run>\segments.csv` (shots go to that
//! folder too), `<run>` being the log's start (the stamp of
//! `VICTORY_LOG_FILE`'s `play-<stamp>.log`; without one, the bench's start
//! in Unix seconds). Mean, median, p90 and p99 are in ms; `over50` is the
//! share of frames over 50 ms in percent; `change` the mean frame-to-frame
//! change in ms; `draws` a frame; `landing` and `asking` ms a frame of the
//! relay's landing (`VICTORY_RELAY=1`) and of the submission's write-watch
//! asking; `ab` the `VICTORY_AB` bits; `live` the overrides set.
//!
//! A plan is a text file, one step a line, `#` starting a comment:
//! `cheat <text>`, `wait <seconds>`, `settle <seconds>` (a wait whose frames
//! are not counted in the open segment), `mark <label>`, `end`,
//! `set <VICTORY_X> on|off`, `shot <name>`, and `repeat <n>` ... `done`
//! (nested up to 8 deep). Seconds are counted at presents: each present adds
//! the time since the one before, at most 1 s, so a stall (a loading screen,
//! the window hidden) does not use up a wait. For example:
//!
//! ```text
//! # Spot 1, VICTORY_LAND_SKIP_WC on and off, three times.
//! cheat spot 1
//! settle 10
//! repeat 3
//!   set VICTORY_LAND_SKIP_WC on
//!   settle 3
//!   mark skip-on
//!   wait 30
//!   end
//!   set VICTORY_LAND_SKIP_WC off
//!   settle 3
//!   mark skip-off
//!   wait 30
//!   end
//!   shot spot1
//! done
//! ```
//!
//! The pipe and plan threads never wait for the presenting thread: what a
//! present must do is handed over in a small queue that the present takes
//! only when its lock is free, and finished segments and shots are written
//! by a thread of their own. `scripts/bench.ps1` is the terminal side.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// The pipe's name.
pub(crate) const PIPE: &str = r"\\.\pipe\victory-bench";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- switches

/// The switches `set` may change (`VICTORY_LIVE`), each with its override:
/// 0 none, 1 off, 2 on.
pub(crate) struct Live {
    names: Vec<String>,
    states: Vec<AtomicU8>,
    /// Whether any override was ever set (what `pick` looks at first).
    any: AtomicBool,
}

impl Live {
    fn parse(text: &str) -> Live {
        let mut names: Vec<String> = Vec::new();
        for name in text.split(',').map(str::trim).filter(|s| switch_ok(s)) {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
        let states = names.iter().map(|_| AtomicU8::new(0)).collect();
        Live { names, states, any: AtomicBool::new(false) }
    }

    fn slot(&self, switch: &str) -> Option<usize> {
        self.names.iter().position(|n| n == switch)
    }

    fn at(&self, slot: usize) -> Option<bool> {
        match self.states.get(slot)?.load(Relaxed) {
            1 => Some(false),
            2 => Some(true),
            _ => None,
        }
    }

    fn get(&self, switch: &str) -> Option<bool> {
        if !self.any.load(Relaxed) {
            return None;
        }
        self.at(self.slot(switch)?)
    }

    /// Sets the override of `switch`, if `VICTORY_LIVE` names it.
    fn set(&self, switch: &str, on: bool) -> Result<(), String> {
        let slot = self.slot(switch).ok_or_else(|| format!("{switch} is not in VICTORY_LIVE"))?;
        self.states[slot].store(1 + u8::from(on), Relaxed);
        self.any.store(true, Relaxed);
        Ok(())
    }

    /// The overrides set: `VICTORY_A:1;VICTORY_B:0`.
    fn label(&self) -> String {
        let set = self.names.iter().enumerate().filter_map(|(i, n)| Some(format!("{n}:{}", u8::from(self.at(i)?))));
        set.collect::<Vec<_>>().join(";")
    }
}

/// The run's live switches (none unless `VICTORY_BENCH=1`).
fn live_switches() -> &'static Live {
    static LIVE: OnceLock<Live> = OnceLock::new();
    LIVE.get_or_init(|| {
        let text = if crate::switch::on("VICTORY_BENCH") { std::env::var("VICTORY_LIVE").unwrap_or_default() } else { String::new() };
        Live::parse(&text)
    })
}

/// The override `set` gave `switch`, if any (what `crate::ab::pick` asks first).
#[inline]
pub(crate) fn live(switch: &str) -> Option<bool> {
    live_switches().get(switch)
}

/// The number of `switch` among the live ones (for `toggled!`, which keeps it).
pub(crate) fn live_slot(switch: &str) -> Option<usize> {
    live_switches().slot(switch)
}

/// The override of the live switch numbered `slot`, if any.
#[inline]
pub(crate) fn live_at(slot: usize) -> Option<bool> {
    live_switches().at(slot)
}

fn switch_ok(s: &str) -> bool {
    s.len() > 8 && s.len() <= 64 && s.starts_with("VICTORY_") && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// A label or shot name: 1 to 64 of `A-Z a-z 0-9 . _ -`, not starting with a dot.
fn name_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

// ------------------------------------------------------------------ cheats

/// What turns a cheat's text into a request (the overlay side registers it).
pub type CheatSink = fn(&str) -> Result<(), String>;

static CHEAT_SINK: Mutex<Option<CheatSink>> = Mutex::new(None);

/// Registers another sink for `cheat <text>`; without one, [`feed_cheat`]
/// (the overlay's cheats, by `overlay::feed::cheat_from_name`) takes it.
pub fn set_cheat_sink(sink: CheatSink) {
    *lock(&CHEAT_SINK) = Some(sink);
}

fn cheat(text: &str) -> Result<(), String> {
    let sink = *lock(&CHEAT_SINK);
    sink.unwrap_or(feed_cheat)(text)
}

/// The default sink: the overlay's cheats (`overlay::feed`), as the menu
/// asks for them. The game takes a request on its own update thread; what
/// came of it is in the Cheats tab and the log.
fn feed_cheat(text: &str) -> Result<(), String> {
    use crate::overlay::feed;
    let cheat = feed::cheat_from_name(text).ok_or_else(|| format!("no cheat {text:?}"))?;
    if !feed::cheats_enabled() {
        return Err("cheats are off (Switches, Overlay, Cheats tab)".to_string());
    }
    // Waiting first, so that a refusal read back below is this request's.
    feed::cheat_outcome(cheat, feed::Outcome::Waiting, "asked through the bench pipe".to_string());
    feed::request_cheat(cheat);
    match feed::last_cheat_outcome(cheat) {
        Some((feed::Outcome::Refused, why)) => Err(why),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------- commands

#[derive(Debug, PartialEq)]
enum Command {
    Ping,
    Mark(String),
    End,
    Stats,
    Set(String, bool),
    Cheat(String),
    Shot(String),
    /// A timeline's recording from the next present on (`crate::timeline::request`).
    Timeline(String),
    Run(PathBuf),
    Stop,
    Status,
}

fn on_off(word: &str) -> Result<bool, String> {
    match word {
        "on" | "1" => Ok(true),
        "off" | "0" => Ok(false),
        other => Err(format!("{other:?} is not on or off")),
    }
}

/// `set`'s argument: `<VICTORY_X> on|off`.
fn parse_set(rest: &str) -> Result<(String, bool), String> {
    let mut words = rest.split_whitespace();
    let (Some(switch), Some(state), None) = (words.next(), words.next(), words.next()) else {
        return Err("usage: set <VICTORY_X> on|off".to_string());
    };
    if !switch_ok(switch) {
        return Err(format!("{switch:?} is not a VICTORY_ switch"));
    }
    Ok((switch.to_string(), on_off(state)?))
}

fn parse_name(what: &str, rest: &str) -> Result<String, String> {
    if name_ok(rest) {
        Ok(rest.to_string())
    } else {
        Err(format!("{what} needs a name of 1 to 64 of A-Z a-z 0-9 . _ - (got {rest:?})"))
    }
}

fn parse_command(line: &str) -> Result<Command, String> {
    let line = line.trim();
    let (word, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(w, r)| (w, r.trim()));
    let bare = |c: Command| if rest.is_empty() { Ok(c) } else { Err(format!("{word} takes nothing after it")) };
    match word {
        "ping" => bare(Command::Ping),
        "end" => bare(Command::End),
        "stats" => bare(Command::Stats),
        "stop" => bare(Command::Stop),
        "status" => bare(Command::Status),
        "mark" => parse_name("mark", rest).map(Command::Mark),
        "shot" => parse_name("shot", rest).map(Command::Shot),
        "timeline" => parse_name("timeline", rest).map(Command::Timeline),
        "set" => parse_set(rest).map(|(s, on)| Command::Set(s, on)),
        "cheat" if !rest.is_empty() => Ok(Command::Cheat(rest.to_string())),
        "run" if !rest.is_empty() => Ok(Command::Run(PathBuf::from(rest.trim_matches('"')))),
        "cheat" | "run" => Err(format!("{word} needs an argument")),
        "" => Err("empty command".to_string()),
        other => Err(format!("unknown command {other:?}")),
    }
}

// ------------------------------------------------------------------- plans

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Cheat(String),
    Wait(f64),
    Settle(f64),
    Mark(String),
    End,
    Set(String, bool),
    Shot(String),
    /// A timeline's recording from the next present on; a wait after it
    /// gives it its frames.
    Timeline(String),
    Repeat(u32, Vec<Step>),
}

/// Steps a plan may have once its repeats are unrolled.
const MOST_STEPS: usize = 10_000;

fn seconds(rest: &str) -> Result<f64, String> {
    let s: f64 = rest.parse().map_err(|_| format!("{rest:?} is not a number of seconds"))?;
    if (0.0..=3600.0).contains(&s) { Ok(s) } else { Err(format!("{s} s is not 0 to 3600")) }
}

fn parse_plan(text: &str) -> Result<Vec<Step>, String> {
    // The steps of each repeat still open, outermost first.
    let mut open: Vec<(u32, usize, Vec<Step>)> = vec![(1, 0, Vec::new())];
    for (n, raw) in text.lines().enumerate() {
        let n = n + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(w, r)| (w, r.trim()));
        let at = |e: String| format!("line {n}: {e}");
        let step = match word {
            "cheat" if !rest.is_empty() => Step::Cheat(rest.to_string()),
            "wait" => Step::Wait(seconds(rest).map_err(at)?),
            "settle" => Step::Settle(seconds(rest).map_err(at)?),
            "mark" => Step::Mark(parse_name("mark", rest).map_err(at)?),
            "end" if rest.is_empty() => Step::End,
            "set" => {
                let (s, on) = parse_set(rest).map_err(at)?;
                Step::Set(s, on)
            }
            "shot" => Step::Shot(parse_name("shot", rest).map_err(at)?),
            "timeline" => Step::Timeline(parse_name("timeline", rest).map_err(at)?),
            "repeat" => {
                let times: u32 = rest.parse().ok().filter(|t| (1..=1000).contains(t)).ok_or_else(|| at(format!("repeat needs 1 to 1000 (got {rest:?})")))?;
                if open.len() > 8 {
                    return Err(at("repeats nested more than 8 deep".to_string()));
                }
                open.push((times, n, Vec::new()));
                continue;
            }
            "done" if rest.is_empty() => {
                if open.len() == 1 {
                    return Err(at("done without repeat".to_string()));
                }
                let (times, _, steps) = open.pop().expect("more than one");
                Step::Repeat(times, steps)
            }
            "cheat" => return Err(at("cheat needs its text".to_string())),
            "end" | "done" => return Err(at(format!("{word} takes nothing after it"))),
            other => return Err(at(format!("unknown step {other:?}"))),
        };
        open.last_mut().expect("never empty").2.push(step);
    }
    if open.len() > 1 {
        let line = open.last().expect("open").1;
        return Err(format!("line {line}: repeat without done"));
    }
    let steps = open.pop().expect("the plan").2;
    let mut flat = Vec::new();
    unroll(&steps, &mut flat)?;
    if flat.is_empty() {
        return Err("the plan has no steps".to_string());
    }
    Ok(steps)
}

/// The steps with their repeats written out.
fn unroll(steps: &[Step], out: &mut Vec<Step>) -> Result<(), String> {
    for step in steps {
        match step {
            Step::Repeat(times, inner) => {
                for _ in 0..*times {
                    unroll(inner, out)?;
                }
            }
            other => {
                if out.len() == MOST_STEPS {
                    return Err(format!("more than {MOST_STEPS} steps once repeated"));
                }
                out.push(other.clone());
            }
        }
    }
    Ok(())
}

/// The switches a plan sets that `live` does not have.
fn refused(steps: &[Step], live: &Live) -> Option<String> {
    steps.iter().find_map(|s| match s {
        Step::Set(switch, _) if live.slot(switch).is_none() => Some(switch.clone()),
        Step::Repeat(_, inner) => refused(inner, live),
        _ => None,
    })
}

// ---------------------------------------------------------------- segments

/// A finished segment, as the present saw it.
#[derive(Debug, Default)]
struct Raw {
    label: String,
    /// Present intervals, ms, in order.
    frames: Vec<f32>,
    /// The host's Present intervals over the same time, ms, in order (what the
    /// screen got: the host plays the title's frames on its own thread).
    shown: Vec<f32>,
    draws: u64,
    landing_us: u64,
    asking_ns: u64,
    ab_bits: u32,
    live: String,
}

#[derive(Debug, Clone, PartialEq)]
struct Summary {
    label: String,
    frames: usize,
    seconds: f64,
    mean: f64,
    median: f64,
    p90: f64,
    p99: f64,
    over50: f64,
    change: f64,
    draws: f64,
    landing: f64,
    asking: f64,
    /// Of the host's Present intervals: p90, p99, ms; percent over 50 ms;
    /// mean change from one to the next, ms.
    shown_p90: f64,
    shown_p99: f64,
    shown_over50: f64,
    shown_change: f64,
    ab_bits: u32,
    live: String,
}

fn summarize(raw: &Raw) -> Summary {
    let n = raw.frames.len();
    let per = |total: f64| if n == 0 { 0.0 } else { total / n as f64 };
    let total: f64 = raw.frames.iter().map(|&f| f64::from(f)).sum();
    let change = if n > 1 {
        raw.frames.windows(2).map(|w| f64::from((w[1] - w[0]).abs())).sum::<f64>() / (n - 1) as f64
    } else {
        0.0
    };
    let mut sorted = raw.frames.clone();
    sorted.sort_by(f32::total_cmp);
    let at = |i: usize| sorted.get(i.min(n.saturating_sub(1))).map_or(0.0, |&f| f64::from(f));
    let m = raw.shown.len();
    let mut shown = raw.shown.clone();
    shown.sort_by(f32::total_cmp);
    let shown_at = |i: usize| shown.get(i.min(m.saturating_sub(1))).map_or(0.0, |&f| f64::from(f));
    let shown_change = if m > 1 {
        raw.shown.windows(2).map(|w| f64::from((w[1] - w[0]).abs())).sum::<f64>() / (m - 1) as f64
    } else {
        0.0
    };
    let shown_over50 = if m == 0 { 0.0 } else { 100.0 * raw.shown.iter().filter(|&&f| f > 50.0).count() as f64 / m as f64 };
    Summary {
        label: raw.label.clone(),
        frames: n,
        seconds: total / 1000.0,
        mean: per(total),
        median: at(n / 2),
        p90: at(n * 9 / 10),
        p99: at(n * 99 / 100),
        over50: per(100.0 * raw.frames.iter().filter(|&&f| f > 50.0).count() as f64),
        change,
        draws: per(raw.draws as f64),
        landing: per(raw.landing_us as f64 / 1000.0),
        asking: per(raw.asking_ns as f64 / 1e6),
        shown_p90: shown_at(m * 9 / 10),
        shown_p99: shown_at(m * 99 / 100),
        shown_over50,
        shown_change,
        ab_bits: raw.ab_bits,
        live: raw.live.clone(),
    }
}

const CSV_HEADER: &str =
    "run,label,frames,seconds,mean_ms,median_ms,p90_ms,p99_ms,over50_pct,change_ms,draws,landing_ms,asking_ms,shown_p90_ms,shown_p99_ms,shown_over50_pct,shown_change_ms,ab_bits,live";

impl Summary {
    /// One line of `key=value`.
    fn line(&self) -> String {
        format!(
            "label={} frames={} seconds={:.1} mean={:.2} median={:.2} p90={:.2} p99={:.2} over50={:.2} change={:.2} draws={:.0} landing={:.2} asking={:.2} shown_p90={:.2} shown_p99={:.2} shown_over50={:.2} shown_change={:.2} ab={} live={}",
            self.label,
            self.frames,
            self.seconds,
            self.mean,
            self.median,
            self.p90,
            self.p99,
            self.over50,
            self.change,
            self.draws,
            self.landing,
            self.asking,
            self.shown_p90,
            self.shown_p99,
            self.shown_over50,
            self.shown_change,
            self.ab_bits,
            if self.live.is_empty() { "-" } else { &self.live },
        )
    }

    fn csv(&self, run: &str) -> String {
        format!(
            "{run},{},{},{:.2},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.1},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{}",
            self.label,
            self.frames,
            self.seconds,
            self.mean,
            self.median,
            self.p90,
            self.p99,
            self.over50,
            self.change,
            self.draws,
            self.landing,
            self.asking,
            self.shown_p90,
            self.shown_p99,
            self.shown_over50,
            self.shown_change,
            self.ab_bits,
            self.live,
        )
    }
}

// ----------------------------------------------------------- the bench

/// What a present is asked to do.
#[derive(Debug)]
enum Order {
    Mark(String),
    End,
    /// The open segment ended without being written (a stopped plan).
    Drop,
    /// Frames not counted (a plan's `settle`) or counted again.
    Pause(bool),
}

/// The segment under way, as the presents fill it.
struct Open {
    label: String,
    began: Instant,
    raw: Raw,
}

/// What the presenting thread keeps (only it locks this).
#[derive(Default)]
struct Presents {
    /// The last present: when, and the counters then (draws, landing, asking).
    last: Option<(Instant, [u64; 3])>,
    open: Option<Open>,
    paused: bool,
}

/// For the writing thread.
enum Job {
    Segment(Raw),
    /// The orders up to this one are done.
    Done(u64),
    Shot(String, crate::capture::Rows),
}

struct PlanState {
    running: bool,
    step: usize,
    steps: usize,
    file: String,
    error: Option<String>,
}

pub(crate) struct Bench {
    live: &'static Live,
    /// The frames of a segment's first stretch are left out.
    skip: Duration,
    run: String,
    folder: Option<PathBuf>,
    queue: Mutex<Vec<(u64, Order)>>,
    /// The number of the last order queued.
    queued: AtomicU64,
    /// The number of the last order done, and its condition.
    done: (Mutex<u64>, Condvar),
    presents: Mutex<Presents>,
    /// Microseconds presented (each present adds the time since the last, at most 1 s).
    clock_us: AtomicU64,
    writer: Mutex<mpsc::Sender<Job>>,
    last: Mutex<Option<Summary>>,
    segments: AtomicU64,
    shot: Mutex<Option<String>>,
    plan: Mutex<PlanState>,
    stop: AtomicBool,
}

impl Bench {
    fn start(live: &'static Live, skip: Duration, run: String, folder: Option<PathBuf>) -> &'static Bench {
        let (send, receive) = mpsc::channel();
        let bench: &'static Bench = Box::leak(Box::new(Bench {
            live,
            skip,
            run,
            folder,
            queue: Mutex::new(Vec::new()),
            queued: AtomicU64::new(0),
            done: (Mutex::new(0), Condvar::new()),
            presents: Mutex::new(Presents::default()),
            clock_us: AtomicU64::new(0),
            writer: Mutex::new(send),
            last: Mutex::new(None),
            segments: AtomicU64::new(0),
            shot: Mutex::new(None),
            plan: Mutex::new(PlanState { running: false, step: 0, steps: 0, file: String::new(), error: None }),
            stop: AtomicBool::new(false),
        }));
        let spawned = std::thread::Builder::new().name("victory-bench-writer".into()).spawn(move || {
            for job in receive {
                bench.write(job);
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "bench: the writing thread was not started");
        }
        bench
    }

    fn send(&self, job: Job) {
        let _ = lock(&self.writer).send(job);
    }

    /// Queues an order for the next present.
    fn order(&self, order: Order) {
        let mut queue = lock(&self.queue);
        let n = self.queued.load(Relaxed) + 1;
        self.queued.store(n, Relaxed);
        queue.push((n, order));
    }

    /// Waits (up to `timeout`) until the orders queued so far are done.
    fn settled(&self, timeout: Duration) -> bool {
        let want = self.queued.load(Relaxed);
        let (done, cv) = &self.done;
        let (_g, waited) = cv.wait_timeout_while(lock(done), timeout, |d| *d < want).unwrap_or_else(|e| e.into_inner());
        !waited.timed_out()
    }

    /// A present of the title's, `drawn` draws so far and the counters.
    fn present(&self, now: Instant, counters: [u64; 3]) {
        let mut p = lock(&self.presents);
        let Presents { last, open, paused } = &mut *p;
        if let Some((then, was)) = *last {
            let us = (now - then).as_micros().min(1_000_000) as u64;
            self.clock_us.fetch_add(us, Relaxed);
            if let Some(open) = open.as_mut()
                && !*paused
                && now - open.began > self.skip
            {
                if open.raw.frames.is_empty() {
                    // The host's intervals from here on are this segment's.
                    lock(&SHOWN).1.clear();
                }
                open.raw.frames.push((now - then).as_secs_f32() * 1000.0);
                open.raw.draws += counters[0].saturating_sub(was[0]);
                open.raw.landing_us += counters[1].saturating_sub(was[1]);
                open.raw.asking_ns += counters[2].saturating_sub(was[2]);
            }
        }
        *last = Some((now, counters));
        // Orders: only if the queue is free (the next present takes them otherwise).
        let orders = match self.queue.try_lock() {
            Ok(mut q) if !q.is_empty() => std::mem::take(&mut *q),
            _ => return,
        };
        for (n, order) in orders {
            match order {
                Order::Mark(label) => {
                    self.finish(open.take());
                    *paused = false;
                    // The switches as the segment begins: a `set` right after
                    // its `end` acts at once, before the end is taken at the
                    // next present (run 20261201-060235: every row showed the
                    // next segment's state).
                    let raw = Raw {
                        label: label.clone(),
                        ab_bits: crate::ab::bits(),
                        live: self.live.label(),
                        ..Raw::default()
                    };
                    *open = Some(Open { label, began: now, raw });
                }
                Order::End => self.finish(open.take()),
                Order::Drop => {
                    if let Some(o) = open.take() {
                        tracing::info!("bench: segment {} dropped", o.label);
                    }
                }
                Order::Pause(on) => *paused = on,
            }
            self.send(Job::Done(n));
        }
    }

    /// Ends `open`, which the writing thread then writes.
    fn finish(&self, open: Option<Open>) {
        let Some(mut open) = open else { return };
        open.raw.shown = std::mem::take(&mut lock(&SHOWN).1);
        self.send(Job::Segment(open.raw));
    }

    /// On the writing thread.
    fn write(&self, job: Job) {
        match job {
            Job::Segment(raw) => {
                let s = summarize(&raw);
                tracing::info!("bench segment {}: {}", s.label, s.line());
                if let Some(folder) = &self.folder {
                    let path = folder.join("segments.csv");
                    let written = std::fs::create_dir_all(folder).and_then(|()| {
                        let new = !path.exists();
                        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
                        let mut text = String::new();
                        if new {
                            text.push_str(CSV_HEADER);
                            text.push('\n');
                        }
                        text.push_str(&s.csv(&self.run));
                        text.push('\n');
                        f.write_all(text.as_bytes())
                    });
                    if let Err(e) = written {
                        tracing::warn!(error = %e, path = %path.display(), "bench: segment not written");
                    }
                }
                *lock(&self.last) = Some(s);
                self.segments.fetch_add(1, Relaxed);
            }
            Job::Done(n) => {
                let (done, cv) = &self.done;
                let mut d = lock(done);
                *d = (*d).max(n);
                cv.notify_all();
            }
            Job::Shot(name, rows) => {
                let Some(folder) = &self.folder else { return };
                let path = folder.join(format!("{name}.png"));
                let png = crate::capture::png(rows.width, rows.height, &rows.rgb());
                match std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, png)) {
                    Ok(()) => tracing::info!(path = %path.display(), "bench: shot saved"),
                    Err(e) => tracing::warn!(error = %e, path = %path.display(), "bench: shot not saved"),
                }
            }
        }
    }

    /// One command's answer.
    fn answer(&'static self, line: &str) -> String {
        let command = match parse_command(line) {
            Ok(c) => c,
            Err(e) => return format!("err {e}"),
        };
        let result = match command {
            Command::Ping => Ok("pong".to_string()),
            Command::Mark(label) => {
                self.order(Order::Mark(label.clone()));
                Ok(format!("mark {label}"))
            }
            Command::End => {
                self.order(Order::End);
                Ok("end".to_string())
            }
            Command::Stats => {
                let settled = self.settled(Duration::from_secs(3));
                match (lock(&self.last).clone(), settled) {
                    (Some(s), true) => Ok(s.line()),
                    (Some(s), false) => Ok(format!("{} pending=1", s.line())),
                    (None, _) => Err("no segment finished yet".to_string()),
                }
            }
            Command::Set(switch, on) => self.set(&switch, on).map(|()| format!("{switch} {}", u8::from(on))),
            Command::Cheat(text) => cheat(&text).map(|()| format!("cheat {text}")),
            Command::Shot(name) => self.want_shot(name.clone()).map(|()| format!("shot {name} at the next present")),
            Command::Timeline(name) => crate::timeline::request(&name).map(|()| format!("timeline {name} from the next present")),
            Command::Run(path) => self.run_plan(&path),
            Command::Stop => {
                if lock(&self.plan).running {
                    self.stop.store(true, Relaxed);
                    Ok("stopping".to_string())
                } else {
                    Ok("no plan running".to_string())
                }
            }
            Command::Status => Ok(self.status()),
        };
        match result {
            Ok(text) => format!("ok {text}"),
            Err(e) => format!("err {e}"),
        }
    }

    fn set(&self, switch: &str, on: bool) -> Result<(), String> {
        self.live.set(switch, on)?;
        tracing::info!("bench: {switch} = {}", u8::from(on));
        Ok(())
    }

    fn want_shot(&self, name: String) -> Result<(), String> {
        if self.folder.is_none() {
            return Err("no folder for shots (LOCALAPPDATA unset)".to_string());
        }
        let mut shot = lock(&self.shot);
        if let Some(waiting) = shot.as_ref() {
            return Err(format!("shot {waiting} not taken yet"));
        }
        *shot = Some(name);
        Ok(())
    }

    fn status(&self) -> String {
        let plan = lock(&self.plan);
        let mut s = if plan.running {
            format!("running plan={} step={}/{}", plan.file, plan.step, plan.steps)
        } else {
            "idle".to_string()
        };
        s.push_str(&format!(" segments={}", self.segments.load(Relaxed)));
        if let Some(e) = &plan.error {
            s.push_str(&format!(" last_error={e:?}"));
        }
        if let Some(folder) = &self.folder {
            s.push_str(&format!(" folder={}", folder.display()));
        }
        s
    }

    fn run_plan(&'static self, path: &Path) -> Result<String, String> {
        let mut text = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(1 << 16).read_to_string(&mut text))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let steps = parse_plan(&text)?;
        if let Some(switch) = refused(&steps, self.live) {
            return Err(format!("{switch} is not in VICTORY_LIVE"));
        }
        let mut flat = Vec::new();
        unroll(&steps, &mut flat)?;
        let file = path.file_name().map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        {
            let mut plan = lock(&self.plan);
            if plan.running {
                return Err("a plan is running (stop it first)".to_string());
            }
            *plan = PlanState { running: true, step: 0, steps: flat.len(), file: file.clone(), error: None };
        }
        self.stop.store(false, Relaxed);
        let count = flat.len();
        let spawned = std::thread::Builder::new().name("victory-bench-plan".into()).spawn(move || self.follow(&file, flat));
        if let Err(e) = spawned {
            lock(&self.plan).running = false;
            return Err(format!("no thread for the plan: {e}"));
        }
        Ok(format!("plan {} {count} steps", path.display()))
    }

    /// On the plan's thread.
    fn follow(&self, file: &str, steps: Vec<Step>) {
        tracing::info!("bench: plan {file} begins, {} steps", steps.len());
        let mut error = None;
        for (i, step) in steps.iter().enumerate() {
            if self.stop.load(Relaxed) {
                break;
            }
            lock(&self.plan).step = i + 1;
            let went = match step {
                Step::Cheat(text) => cheat(text).map_err(|e| format!("cheat {text}: {e}")),
                Step::Wait(s) => {
                    self.wait(*s);
                    Ok(())
                }
                Step::Settle(s) => {
                    self.order(Order::Pause(true));
                    self.wait(*s);
                    self.order(Order::Pause(false));
                    Ok(())
                }
                Step::Mark(label) => {
                    self.order(Order::Mark(label.clone()));
                    Ok(())
                }
                Step::End => {
                    self.order(Order::End);
                    Ok(())
                }
                Step::Set(switch, on) => self.set(switch, *on),
                Step::Shot(name) => self.want_shot(name.clone()).map(|()| self.shot_taken(Duration::from_secs(5))),
                Step::Timeline(name) => crate::timeline::request(name),
                Step::Repeat(..) => Ok(()),
            };
            if let Err(e) = went {
                error = Some(format!("step {}: {e}", i + 1));
                break;
            }
        }
        let stopped = self.stop.swap(false, Relaxed);
        if stopped || error.is_some() {
            self.order(Order::Drop);
        }
        match (&error, stopped) {
            (Some(e), _) => tracing::warn!("bench: plan {file} failed at {e}"),
            (None, true) => tracing::info!("bench: plan {file} stopped"),
            (None, false) => tracing::info!("bench: plan {file} done"),
        }
        let mut plan = lock(&self.plan);
        plan.running = false;
        plan.error = error;
    }

    /// Waits `seconds` of presented time (or until stopped).
    fn wait(&self, seconds: f64) {
        let until = self.clock_us.load(Relaxed) + (seconds * 1e6) as u64;
        while self.clock_us.load(Relaxed) < until && !self.stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    /// Waits for the shot asked for to be taken (up to `timeout`, or until stopped).
    fn shot_taken(&self, timeout: Duration) {
        let began = Instant::now();
        while lock(&self.shot).is_some() && began.elapsed() < timeout && !self.stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(4));
        }
        if let Some(name) = lock(&self.shot).take() {
            tracing::warn!("bench: shot {name} not taken in {} s", timeout.as_secs());
        }
    }
}

// ------------------------------------------------------------- the pipe

/// Serves the pipe `name` for `bench`, one client after another.
fn serve(bench: &'static Bench, name: &str) {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::*;
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    loop {
        // SAFETY: a NUL-terminated name; default security (null attributes).
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                std::ptr::null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            tracing::warn!(error = %std::io::Error::last_os_error(), "bench: the pipe {name} was not made; no more commands");
            return;
        }
        // SAFETY: our pipe's handle, owned by the file from here on.
        let pipe = unsafe { std::fs::File::from_raw_handle(handle) };
        // SAFETY: a pipe handle of ours; no overlapped I/O.
        let connected = unsafe { ConnectNamedPipe(handle, std::ptr::null_mut()) } != 0
            || std::io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32);
        if connected {
            converse(bench, &pipe);
        }
    }
}

/// Answers a client's lines until it goes.
fn converse(bench: &'static Bench, pipe: &std::fs::File) {
    let mut reader = BufReader::new(pipe);
    let mut writer = pipe;
    let mut line = String::new();
    loop {
        line.clear();
        match (&mut reader).take(4096).read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        if !line.ends_with('\n') {
            // Longer than 4 KiB (or cut off): the client is let go.
            let _ = writer.write_all(b"err line too long\n");
            return;
        }
        let mut answer = bench.answer(&line);
        answer.push('\n');
        if writer.write_all(answer.as_bytes()).and_then(|()| writer.flush()).is_err() {
            return;
        }
    }
}

// ------------------------------------------------------ the title's side

/// Relay landing (microseconds) and write-watch asking (nanoseconds), never reset.
static LANDING_US: AtomicU64 = AtomicU64::new(0);
static ASKING_NS: AtomicU64 = AtomicU64::new(0);

/// The relay landed for `us` microseconds.
#[inline]
pub(crate) fn landed(us: u64) {
    LANDING_US.fetch_add(us, Relaxed);
}

/// A submission asked the write watch for `ns` nanoseconds.
#[inline]
pub(crate) fn asked(ns: u64) {
    ASKING_NS.fetch_add(ns, Relaxed);
}

/// The landing (microseconds) and the asking (nanoseconds) so far, for `crate::hitch`.
pub(crate) fn landing_asking() -> [u64; 2] {
    [LANDING_US.load(Relaxed), ASKING_NS.load(Relaxed)]
}

/// The run's name: the log's stamp, or now in Unix seconds.
fn run_name() -> String {
    let stamp = std::env::var_os("VICTORY_LOG_FILE")
        .map(PathBuf::from)
        .and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .map(|stem| stem.strip_prefix("play-").map_or(stem.clone(), str::to_string))
        .filter(|s| name_ok(s));
    stamp.unwrap_or_else(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        now.as_secs().to_string()
    })
}

/// The bench, started at its first use with `VICTORY_BENCH=1`.
fn bench() -> Option<&'static Bench> {
    static BENCH: OnceLock<Option<&'static Bench>> = OnceLock::new();
    *BENCH.get_or_init(|| {
        if !crate::switch::on("VICTORY_BENCH") {
            return None;
        }
        let run = run_name();
        let folder = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("revictory").join("bench").join(&run));
        let bench = Bench::start(live_switches(), Duration::from_secs(1), run, folder.clone());
        let spawned = std::thread::Builder::new().name("victory-bench-pipe".into()).spawn(move || serve(bench, PIPE));
        match spawned {
            Ok(_) => tracing::info!(
                folder = %folder.as_deref().map_or_else(String::new, |f| f.display().to_string()),
                live = %bench.live.names.join(","),
                "bench: commands on {PIPE}"
            ),
            Err(e) => tracing::warn!(error = %e, "bench: the pipe's thread was not started"),
        }
        Some(bench)
    })
}

/// The host's last Present, and the intervals since the open segment's first
/// frame (kept short when none is open).
static SHOWN: Mutex<(Option<Instant>, Vec<f32>)> = Mutex::new((None, Vec::new()));

/// The host presented a frame (`crate::host`, its own thread): the interval
/// the screen got, which is not the title's (the host plays the title's
/// frames behind it, and may show two close together and then none).
pub(crate) fn shown() {
    if bench().is_none() {
        return;
    }
    let now = Instant::now();
    let mut s = lock(&SHOWN);
    if let Some(then) = s.0.replace(now) {
        if s.1.len() >= 1 << 20 {
            s.1.clear();
        }
        s.1.push((now - then).as_secs_f32() * 1000.0);
    }
}

/// The title's present is over (`crate::queue`'s frame end).
pub(crate) fn presented() {
    if let Some(bench) = bench() {
        let counters = [crate::draw::drawn(), LANDING_US.load(Relaxed), ASKING_NS.load(Relaxed)];
        bench.present(Instant::now(), counters);
    }
}

/// The name of the shot this present is to be, if one was asked for
/// (taken: the next present will not be one).
pub(crate) fn take_shot() -> Option<String> {
    let bench = bench()?;
    bench.shot.try_lock().ok()?.take()
}

/// Saves the read-back frame (`None`: it could not be read back) as the shot `name`.
pub(crate) fn save_shot(
    name: String,
    read: Option<(&windows::Win32::Graphics::Direct3D12::ID3D12Resource, &windows::Win32::Graphics::Direct3D12::D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
) {
    let Some(bench) = bench() else { return };
    match read.and_then(|(buffer, footprint)| crate::capture::read_rows(buffer, footprint)) {
        Some(rows) => bench.send(Job::Shot(name, rows)),
        None => tracing::warn!("bench: shot {name} not saved (not read back, or not 8-bit color)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read() {
        assert_eq!(parse_command("ping"), Ok(Command::Ping));
        assert_eq!(parse_command("  mark spot1-on \r\n"), Ok(Command::Mark("spot1-on".into())));
        assert_eq!(parse_command("end"), Ok(Command::End));
        assert_eq!(parse_command("stats"), Ok(Command::Stats));
        assert_eq!(parse_command("set VICTORY_LAND_SKIP_WC on"), Ok(Command::Set("VICTORY_LAND_SKIP_WC".into(), true)));
        assert_eq!(parse_command("set VICTORY_X off"), Ok(Command::Set("VICTORY_X".into(), false)));
        assert_eq!(parse_command("cheat spot 1"), Ok(Command::Cheat("spot 1".into())));
        assert_eq!(parse_command("shot a.b_c"), Ok(Command::Shot("a.b_c".into())));
        assert_eq!(parse_command("timeline drive-2"), Ok(Command::Timeline("drive-2".into())));
        assert!(parse_command("timeline").is_err());
        assert_eq!(parse_plan("timeline stand
wait 3
"), Ok(vec![Step::Timeline("stand".into()), Step::Wait(3.0)]));
        assert_eq!(parse_command(r#"run "C:\plans\a b.plan""#), Ok(Command::Run(PathBuf::from(r"C:\plans\a b.plan"))));
        assert_eq!(parse_command("stop"), Ok(Command::Stop));
        assert_eq!(parse_command("status"), Ok(Command::Status));
        for bad in [
            "",
            "pong",
            "mark",
            "mark a b",
            "mark ../x",
            "mark .x",
            "shot a/b",
            "end now",
            "set VICTORY_X",
            "set VICTORY_X maybe",
            "set victory_x on",
            "set VICTORY_X on extra",
            "cheat",
            "run",
        ] {
            assert!(parse_command(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn plans_are_read_with_their_repeats() {
        let plan = "# spot 1\ncheat spot 1\nsettle 10\nrepeat 3\n  set VICTORY_A on\n  mark a-on\n  wait 30\n  end\n  repeat 2\n    shot s\n  done\ndone\n\nwait 0.5\n";
        let steps = parse_plan(plan).unwrap();
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0], Step::Cheat("spot 1".into()));
        assert_eq!(steps[1], Step::Settle(10.0));
        let Step::Repeat(3, inner) = &steps[2] else { panic!("{:?}", steps[2]) };
        assert_eq!(inner.len(), 5);
        assert_eq!(inner[4], Step::Repeat(2, vec![Step::Shot("s".into())]));
        assert_eq!(steps[3], Step::Wait(0.5));
        let mut flat = Vec::new();
        unroll(&steps, &mut flat).unwrap();
        // 2 + 3 * (4 + 2) + 1
        assert_eq!(flat.len(), 21);
        assert_eq!(flat[2], Step::Set("VICTORY_A".into(), true));
        assert_eq!(flat[6], Step::Shot("s".into()));
    }

    #[test]
    fn plan_errors_say_their_line() {
        let cases = [
            ("repeat 2\nwait 1\n", "line 1: repeat without done"),
            ("wait 1\ndone\n", "line 2: done without repeat"),
            ("wait x\n", "line 1:"),
            ("wait 4000\n", "line 1:"),
            ("jump 3\n", "line 1: unknown step"),
            ("repeat 0\nwait 1\ndone\n", "line 1: repeat needs"),
            ("mark a b\n", "line 1:"),
            ("# nothing\n\n", "no steps"),
            ("repeat 1000\nrepeat 1000\nwait 1\ndone\ndone\n", "more than 10000"),
            ("set VICTORY_A sometimes\n", "line 1:"),
        ];
        for (plan, want) in cases {
            let e = parse_plan(plan).unwrap_err();
            assert!(e.contains(want), "{plan:?}: {e}");
        }
        let deep = "repeat 1\n".repeat(9) + "wait 1\n" + &"done\n".repeat(9);
        assert!(parse_plan(&deep).unwrap_err().contains("8 deep"));
        let ok = "repeat 1\n".repeat(8) + "wait 1\n" + &"done\n".repeat(8);
        assert!(parse_plan(&ok).is_ok());
    }

    #[test]
    fn segments_are_summed_up() {
        let raw = Raw {
            label: "x".into(),
            frames: vec![10.0, 20.0, 60.0, 10.0, 100.0, 20.0, 30.0, 40.0, 50.0, 10.0],
            shown: vec![10.0, 60.0, 10.0, 60.0],
            draws: 1000,
            landing_us: 20_000,
            asking_ns: 5_000_000,
            ab_bits: 1,
            live: "VICTORY_A:1".into(),
        };
        let s = summarize(&raw);
        assert_eq!(s.frames, 10);
        assert!((s.seconds - 0.35).abs() < 1e-9);
        assert!((s.mean - 35.0).abs() < 1e-9);
        // Sorted: 10 10 10 20 20 30 40 50 60 100.
        assert_eq!((s.median, s.p90, s.p99), (30.0, 100.0, 100.0));
        // 60 and 100 are over 50 ms (50 is not).
        assert!((s.over50 - 20.0).abs() < 1e-9);
        // |10|+|40|+|50|+|90|+|80|+|10|+|10|+|10|+|40| over 9.
        assert!((s.change - 340.0 / 9.0).abs() < 1e-9);
        assert!((s.draws - 100.0).abs() < 1e-9);
        assert!((s.landing - 2.0).abs() < 1e-9);
        assert!((s.asking - 0.5).abs() < 1e-9);
        // The host's: sorted 10 10 60 60; half over 50 ms; each 50 from the last.
        assert_eq!((s.shown_p90, s.shown_p99, s.shown_over50, s.shown_change), (60.0, 60.0, 50.0, 50.0));
        assert!(s.line().starts_with("label=x frames=10 seconds=0.3"), "{}", s.line());
        assert!(s.line().ends_with("ab=1 live=VICTORY_A:1"), "{}", s.line());
        assert_eq!(s.csv("r").split(',').count(), CSV_HEADER.split(',').count());
        let empty = summarize(&Raw::default());
        assert_eq!((empty.frames, empty.mean, empty.p99, empty.change), (0, 0.0, 0.0, 0.0));
        let one = summarize(&Raw { frames: vec![16.0], ..Raw::default() });
        assert_eq!((one.median, one.p90, one.p99, one.change), (16.0, 16.0, 16.0, 0.0));
    }

    fn leaked_live(text: &str) -> &'static Live {
        Box::leak(Box::new(Live::parse(text)))
    }

    #[test]
    fn only_switches_in_victory_live_are_set() {
        let live = leaked_live("VICTORY_A, VICTORY_B,,not_a_switch,VICTORY_A");
        assert_eq!(live.names, ["VICTORY_A", "VICTORY_B"]);
        assert_eq!(live.get("VICTORY_A"), None);
        assert!(live.set("VICTORY_C", true).unwrap_err().contains("not in VICTORY_LIVE"));
        assert_eq!(live.get("VICTORY_C"), None);
        live.set("VICTORY_B", false).unwrap();
        assert_eq!((live.get("VICTORY_A"), live.get("VICTORY_B")), (None, Some(false)));
        live.set("VICTORY_A", true).unwrap();
        assert_eq!(live.at(live.slot("VICTORY_A").unwrap()), Some(true));
        assert_eq!(live.label(), "VICTORY_A:1;VICTORY_B:0");

        let bench = Bench::start(live, Duration::ZERO, "t".into(), None);
        assert!(bench.answer("set VICTORY_C on").starts_with("err VICTORY_C is not in VICTORY_LIVE"));
        assert_eq!(bench.answer("set VICTORY_B on"), "ok VICTORY_B 1");
        assert_eq!(live.get("VICTORY_B"), Some(true));
        let steps = parse_plan("set VICTORY_A on\nrepeat 2\nset VICTORY_Z off\ndone\n").unwrap();
        assert_eq!(refused(&steps, live), Some("VICTORY_Z".into()));
    }

    #[test]
    fn the_pipe_answers_mark_end_and_stats() {
        let folder = tempfile::tempdir().unwrap();
        let bench = Bench::start(leaked_live(""), Duration::ZERO, "test".into(), Some(folder.path().to_path_buf()));
        let name = format!(r"\\.\pipe\victory-bench-test-{}", std::process::id());
        let served = name.clone();
        std::thread::spawn(move || serve(bench, &served));
        // A stand-in for the title's presents, every 2 ms.
        let presenting = std::sync::Arc::new(AtomicBool::new(true));
        let going = presenting.clone();
        let presenter = std::thread::spawn(move || {
            let mut draws = 0;
            while going.load(Relaxed) {
                draws += 10;
                bench.present(Instant::now(), [draws, 0, 0]);
                std::thread::sleep(Duration::from_millis(2));
            }
        });
        let mut pipe = None;
        for _ in 0..500 {
            match std::fs::OpenOptions::new().read(true).write(true).open(&name) {
                Ok(p) => {
                    pipe = Some(p);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        let pipe = pipe.expect("the pipe opens");
        let mut reader = BufReader::new(&pipe);
        let mut ask = |line: &str| {
            (&pipe).write_all(format!("{line}\n").as_bytes()).unwrap();
            let mut answer = String::new();
            reader.read_line(&mut answer).unwrap();
            answer.trim_end().to_string()
        };
        assert_eq!(ask("ping"), "ok pong");
        assert_eq!(ask("stats"), "err no segment finished yet");
        assert_eq!(ask("mark first"), "ok mark first");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(ask("end"), "ok end");
        let stats = ask("stats");
        assert!(stats.starts_with("ok label=first frames="), "{stats}");
        let frames: usize = stats.split(' ').find_map(|kv| kv.strip_prefix("frames=")).unwrap().parse().unwrap();
        assert!(frames > 5, "{stats}");
        assert!(stats.contains(" draws=10 "), "{stats}");
        assert!(ask("bogus").starts_with("err unknown command"));
        assert!(ask("status").starts_with("ok idle segments=1"));
        presenting.store(false, Relaxed);
        presenter.join().unwrap();
        let csv = std::fs::read_to_string(folder.path().join("segments.csv")).unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 2, "{csv}");
        assert_eq!(lines[0], CSV_HEADER);
        assert!(lines[1].starts_with("test,first,"), "{csv}");
    }
}
