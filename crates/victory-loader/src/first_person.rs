//! First person as a fourth View step (`VICTORY_FIRST_PERSON=1`; off by
//! default, and then nothing of the title is touched).
//!
//! What the title does (image b99f876b74d4a77f, image offsets): its view
//! context (vtable +0x65b7d70) is updated once a frame by +0x42240e0 (the
//! vtable's slot 5, its only reference), on the title's own thread, with the
//! context in `rsi` from its fourth instruction on. That update asks
//! +0x14c9a0 (`count`, `events`, `action`: the action among this update's
//! pressed actions, a plain scan) for the first-person toggle (0x5596a781,
//! the call at +0x42242de) and for View (0xbd4a4d8d, else 0xb36375c2). With
//! either, and the context's latch `+0xe9` clear, it notes the press
//! (`+0xdf`, `+0xf4`), then:
//! - toggle, state `+0x98` 0: unless `+0xd3`, `+0xde` or a phone request
//!   (`+0xd6` without `+0xa8`), its setter +0x5711080 to 2, first person;
//! - toggle, state not 0: the setter to 0, then (the setting `+0xe8`, from
//!   the global +0xa945103, 1 from the title's start and seen 1 in every row
//!   of the 2026-11-30 watcher run) +0x5710fc0 with the view saved for the
//!   kind of vehicle (+0x6de5d0: `+0xbc` + 4 x kind; 1 to 3 the distances
//!   0 to 2, 0 first person) puts that view back;
//! - View, state 0 (checked after the toggle) and nothing forcing a view:
//!   the next distance (+0x42245c0 with +0x4224870), which runs over four:
//!   the three (`+0xac` 0 to 2, each while its setting allows) and a fourth,
//!   `+0xac` 3 with `+0xd9` 1, only while +0xae2840 allows it (a flag of
//!   the player's, `+0x131` bit 1); else back to the first.
//!
//! In first person View does nothing but note the press. The toggle is
//! bound to no input tried (run 2026-11-30 09:31).
//!
//! The call at +0x42242de goes to a function of ours (`r9` = `rsi`, the
//! context): the title's answer first, always; when that is no, View is
//! pressed in the same update, no phone is up (`+0xd7`, `+0xed`, `+0xd6`)
//! and no view is forced (`+0xd0`), the answer is yes
//! - in first person (state 2): the title leaves it its own way, and the
//!   same press then takes its next distance from the view put back;
//! - in the normal state at the end of the distances: when the title's own
//!   next step (+0x4224870 from `+0xac`, `+0xd9` clear) would be 3 or more,
//!   that is the fourth distance or back to the first. The title then goes
//!   into first person its own way (or does not, for its own reasons, and
//!   steps as before); in first person its cycle does not step.
//!
//! So: 0, 1, 2, first person, then (the fourth distance where the title
//! allows it,) 0. Nothing of the context is written by us; the title's
//! conditions and bookkeeping are all its own.
//!
//! Before anything is written: the update's bytes from its start to the end
//! of the call (a hash, and the call's window as bytes; the context is in
//! `rsi` only so), the call's target, and the first bytes of the two
//! functions of the title the hook calls. Other bytes: left alone, said so.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::Relaxed;

use crate::descriptor_sites::Hooked;

/// The view context's update (image offset), and its bytes from there to
/// the end of the hooked call: their length and FNV-1a 64 hash.
const UPDATE: usize = 0x422_40e0;
const UPDATE_LEN: usize = 0x203;
const UPDATE_HASH: u64 = 0xb5b1_3a60_09fe_439d;

/// The window around the call, from `mov rcx, rsi` of the call before it
/// to the call itself (image offset, bytes), and the call's offset in it.
const WINDOW: usize = 0x422_42b4;
const CALL: usize = 0x2a;
const WINDOW_BYTES: [u8; 0x2f] = [
    0x48, 0x89, 0xf1, // mov rcx, rsi
    0x48, 0x89, 0xfa, // mov rdx, rdi
    0xe8, 0x81, 0x53, 0xe9, 0xfd, // call +0x20b9640
    0x48, 0x8b, 0x05, 0x52, 0xfb, 0x78, 0x06, // mov rax, [+0xa9b3e18]: the actions
    0x41, 0xb8, 0x81, 0xa7, 0x96, 0x55, // mov r8d, 0x5596a781: the toggle
    0x8b, 0xb8, 0x94, 0x0e, 0x00, 0x00, // mov edi, [rax+0xe94]: count
    0x48, 0x8b, 0x98, 0x98, 0x0e, 0x00, 0x00, // mov rbx, [rax+0xe98]: events
    0x89, 0xf9, // mov ecx, edi
    0x48, 0x89, 0xda, // mov rdx, rbx
    0xe8, 0xbd, 0x86, 0xf2, 0xfb, // call +0x14c9a0
];

/// The title's "pressed this update" (the call's target) and its first bytes.
const PRESSED: usize = 0x14_c9a0;
const PRESSED_HEAD: [u8; 8] = [0x85, 0xc9, 0x74, 0x27, 0x89, 0xc8, 0x45, 0x31];
/// The title's next camera distance (context, from) and its first bytes.
const NEXT: usize = 0x422_4870;
const NEXT_HEAD: [u8; 8] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83];

/// The title's actions (a pointer at this image offset, the one the window
/// reads), and the update's first list of them (count `+0xbf4`, actions
/// `+0xbf8`), which it asks about View at +0x422417b through its own
/// function (+0xbc3240: the same scan of `+0x24` hashes, then the action's
/// own +0x4a8 asked). In first person the title leaves View out of the
/// window's list (`+0xe94`; its prompt "CAMERA" greyed, and no press of it
/// in play-20261205-023006 / -030626 after the way in); this list is the
/// way out's other place to find it.
const ACTIONS: usize = 0xa9b_3e18;
const EARLY: usize = 0xbc_3240;
const EARLY_HEAD: [u8; 8] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x85, 0xc9];
const EARLY_COUNT: usize = 0xbf4;
const EARLY_LIST: usize = 0xbf8;

/// The actions: the first-person toggle and View's two.
const TOGGLE: u32 = 0x5596_a781;
const VIEW: [u32; 2] = [0xbd4a_4d8d, 0xb363_75c2];

/// The context's fields read: state (i32), distance (i32), fourth distance
/// on (u8), forced view (u8), phone request (u8), phone up (u8 each).
const STATE: usize = 0x98;
const DISTANCE: usize = 0xac;
const FOURTH: usize = 0xd9;
const FORCED: usize = 0xd0;
const REQUEST: usize = 0xd6;
const PHONE: [usize; 2] = [0xd7, 0xed];

const NORMAL: i32 = 0;
const FIRST_PERSON: i32 = 2;
/// The fourth distance's `+0xac`: a step to it or past it ends the three.
const PAST_THREE: i32 = 3;

/// Whether `VICTORY_FIRST_PERSON` asks for it (`1`, `true`, `yes`, `on`).
fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

/// FNV-1a, 64 bits.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Why the title's bytes are not the ones expected, if not: the call's
/// window (whose call must go to `PRESSED`) and the heads of the two
/// functions called.
fn check_window(window: &[u8], pressed: &[u8], next: &[u8]) -> Result<(), &'static str> {
    if window != WINDOW_BYTES {
        return Err("the call's window");
    }
    let rel = i32::from_le_bytes([window[CALL + 1], window[CALL + 2], window[CALL + 3], window[CALL + 4]]);
    if (WINDOW + CALL + 5) as i64 + i64::from(rel) != PRESSED as i64 {
        return Err("the call's target");
    }
    if pressed != PRESSED_HEAD {
        return Err("the pressed-action function");
    }
    if next != NEXT_HEAD {
        return Err("the next-distance function");
    }
    Ok(())
}

/// The code the call goes to: the context to the fourth argument, then on
/// to `hook`.
fn stub(hook: usize) -> [u8; 15] {
    let mut code = [0u8; 15];
    code[..3].copy_from_slice(&[0x49, 0x89, 0xf1]); // mov r9, rsi
    code[3..5].copy_from_slice(&[0x48, 0xb8]); // mov rax, hook
    code[5..13].copy_from_slice(&(hook as u64).to_le_bytes());
    code[13..].copy_from_slice(&[0xff, 0xe0]); // jmp rax
    code
}

/// What the hook asks of the title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Its toggle: into first person.
    Enter,
    /// Its toggle: out of it.
    Leave,
}

/// The view context as a View press finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Seen {
    state: i32,
    distance: i32,
    fourth: bool,
    forced: bool,
    phone: bool,
}

/// What a View press asks of the toggle; `next`, the title's next distance
/// from `seen.distance`, only asked in the normal state at a distance.
///
/// Leaving is not held back by the phone or a forced view: the title's own
/// toggle out of first person asks neither (only its way in does), and with
/// them the user's drive of 2026-12-05 went into first person by View and
/// never out of it (no `Leave` in play-20261205-020617 / -021351).
fn step(seen: Seen, next: impl FnOnce() -> i32) -> Option<Step> {
    if seen.state == FIRST_PERSON {
        return Some(Step::Leave);
    }
    if seen.phone || seen.forced {
        return None;
    }
    match seen.state {
        NORMAL if !seen.fourth && (0..PAST_THREE).contains(&seen.distance) && next() >= PAST_THREE => Some(Step::Enter),
        _ => None,
    }
}

/// The toggle's answer: the title's own (`pressed`, always asked first),
/// else whether View asks for it; `seen` and `next` are only asked then.
///
/// `early`: View newly pressed in the update's first list; it asks only for
/// the way out (in first person the window's list has no View at all).
fn answer(
    action: u32,
    pressed: impl Fn(u32) -> bool,
    early: bool,
    seen: impl FnOnce() -> Seen,
    next: impl FnOnce(i32) -> i32,
) -> (bool, Option<(Seen, Step)>) {
    if pressed(action) {
        return (true, None);
    }
    if action != TOGGLE {
        return (false, None);
    }
    let view = VIEW.iter().any(|&v| pressed(v));
    if !view && !early {
        return (false, None);
    }
    let seen = seen();
    if !view {
        // (Not with the phone up: the title's phone camera is state 2 too,
        // phone bytes set, in every such row of tonight's logs.)
        return if seen.state == FIRST_PERSON && !seen.phone { (true, Some((seen, Step::Leave))) } else { (false, None) };
    }
    match step(seen, || next(seen.distance)) {
        Some(s) => (true, Some((seen, s))),
        None => (false, None),
    }
}

/// The title's functions, set before the call is patched (`TITLE_EARLY`
/// and `TITLE_ACTIONS` 0 when its bytes differ: no first list then).
static TITLE_PRESSED: AtomicUsize = AtomicUsize::new(0);
static TITLE_NEXT: AtomicUsize = AtomicUsize::new(0);
static TITLE_EARLY: AtomicUsize = AtomicUsize::new(0);
static TITLE_ACTIONS: AtomicUsize = AtomicUsize::new(0);
/// View held in the first list at the last update (a press is its edge).
static EARLY_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The update's first list of actions: count and actions, if known.
fn early_list() -> Option<(u32, *const usize)> {
    let at = TITLE_ACTIONS.load(Relaxed);
    if at == 0 || TITLE_EARLY.load(Relaxed) == 0 {
        return None;
    }
    // SAFETY: the title's pointer to its actions, in its image; read on its
    // thread inside the update that reads it the same way (+0x422416e).
    let actions = unsafe { std::ptr::read_unaligned(at as *const usize) };
    if actions == 0 {
        return None;
    }
    // SAFETY: as above, the title's own fields of its actions.
    unsafe {
        Some((
            std::ptr::read_unaligned((actions + EARLY_COUNT) as *const u32),
            std::ptr::read_unaligned((actions + EARLY_LIST) as *const usize) as *const usize,
        ))
    }
}

/// The hashes (`+0x24` of each action) of a list, at most 24.
fn hashes(count: u32, list: *const usize) -> Vec<u32> {
    if list.is_null() {
        return Vec::new();
    }
    (0..count.min(24) as usize)
        // SAFETY: the title's list of `count` actions, read as its own scan
        // reads it, in the update that scans it.
        .filter_map(|i| unsafe {
            let action = std::ptr::read_unaligned(list.add(i));
            (action != 0).then(|| std::ptr::read_unaligned((action + 0x24) as *const u32))
        })
        .collect()
}

type Pressed = unsafe extern "system" fn(u32, *const usize, u32) -> u8;
type Next = unsafe extern "system" fn(usize, i32) -> i32;

/// Where the patched call goes, on the title's thread inside its update of
/// `context`; its arguments are the title's (`r9` the stub's).
unsafe extern "system" fn toggle_pressed(count: u32, events: *const usize, action: u32, context: usize) -> u8 {
    // SAFETY: set to the title's function before the call was patched.
    let title: Pressed = unsafe { std::mem::transmute::<usize, Pressed>(TITLE_PRESSED.load(Relaxed)) };
    // SAFETY: the title's own call, with its own arguments.
    let pressed = |a: u32| unsafe { title(count, events, a) } != 0;
    let seen = || {
        // SAFETY: the context the title is updating on this thread.
        let read_i32 = |at: usize| unsafe { std::ptr::read_unaligned((context + at) as *const i32) };
        let read_u8 = |at: usize| unsafe { std::ptr::read((context + at) as *const u8) } != 0;
        Seen {
            state: read_i32(STATE),
            distance: read_i32(DISTANCE),
            fourth: read_u8(FOURTH),
            forced: read_u8(FORCED),
            phone: read_u8(REQUEST) || PHONE.iter().any(|&at| read_u8(at)),
        }
    };
    let next = |from: i32| {
        // SAFETY: set to the title's function before the call was patched;
        // the title calls it with this context in this same update.
        let next: Next = unsafe { std::mem::transmute::<usize, Next>(TITLE_NEXT.load(Relaxed)) };
        unsafe { next(context, from) }
    };
    let mut early = false;
    if action == TOGGLE {
        let list = early_list();
        let early_pressed = |a: u32| {
            list.is_some_and(|(n, at)| {
                // SAFETY: set with the list (bytes checked); the title's own
                // function, called as its update calls it.
                let f: Pressed = unsafe { std::mem::transmute::<usize, Pressed>(TITLE_EARLY.load(Relaxed)) };
                let down = unsafe { f(n, at, a) };
                down != 0
            })
        };
        let held = VIEW.iter().any(|&v| early_pressed(v));
        early = held && !EARLY_HELD.swap(held, Relaxed);
        if !held {
            EARLY_HELD.store(false, Relaxed);
        }
        note_update(context, &seen, &pressed, early, || {
            let (n, at) = list.unwrap_or((0, std::ptr::null()));
            (hashes(count, events), hashes(n, at))
        });
    }
    let (yes, asked) = answer(action, pressed, early, seen, next);
    if let Some((seen, step)) = asked {
        // SAFETY: no arguments; the calling thread's id.
        let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        tracing::info!(?step, ?seen, thread, context = format_args!("{context:#x}"), "first person: View asks for the title's toggle");
    }
    u8::from(yes)
}

/// The view state last seen at the toggle's call, and how many lines
/// [`note_update`] has written.
static LAST_STATE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(i32::MIN);
static NOTED: AtomicUsize = AtomicUsize::new(0);

/// For the log (at most 200 lines): the view state each time it changes,
/// and a View press the hook does not act on, with the bytes it reads and
/// the title's latch (`+0xe9`) and its two holds on the way in (`+0xd3`,
/// `+0xde`). Says whether the title still asks for its toggle in first
/// person, and what holds a press back.
///
/// In first person also, at most 80 lines: the update going on there (after
/// 90 updates in it), and the actions of both lists whenever they change
/// and are not empty (`lists`: the window's, the first), with whether View
/// was newly pressed in the first (`early`). Says what a View press is
/// there if neither list has it.
fn note_update(
    context: usize,
    seen: &impl Fn() -> Seen,
    pressed: &impl Fn(u32) -> bool,
    early: bool,
    lists: impl FnOnce() -> (Vec<u32>, Vec<u32>),
) {
    let now = seen();
    if now.state == FIRST_PERSON && !now.phone {
        note_first_person(early, lists);
    } else {
        FP_UPDATES.store(0, Relaxed);
    }
    if NOTED.load(Relaxed) >= 200 {
        return;
    }
    let view = VIEW.iter().any(|&v| pressed(v));
    let changed = LAST_STATE.swap(now.state, Relaxed) != now.state;
    let idle = view && now.state != NORMAL && step(now, || PAST_THREE - 1).is_none();
    if !changed && !idle {
        return;
    }
    NOTED.fetch_add(1, Relaxed);
    // SAFETY: the context the title is updating on this thread.
    let byte = |at: usize| unsafe { std::ptr::read((context + at) as *const u8) };
    let (latch, hold_d3, hold_de) = (byte(0xe9), byte(0xd3), byte(0xde));
    let raw = [byte(REQUEST), byte(PHONE[0]), byte(PHONE[1]), byte(FORCED)];
    if changed {
        tracing::info!(seen = ?now, latch, hold_d3, hold_de, ?raw, context = format_args!("{context:#x}"), "first person: view state changed");
    } else {
        tracing::info!(seen = ?now, latch, hold_d3, hold_de, ?raw, context = format_args!("{context:#x}"), "first person: View pressed, the hook does not act");
    }
}

/// Updates in first person in a row, lines [`note_first_person`] wrote,
/// and the lists it last wrote.
static FP_UPDATES: AtomicUsize = AtomicUsize::new(0);
static FP_NOTED: AtomicUsize = AtomicUsize::new(0);
static FP_LAST: std::sync::Mutex<(Vec<u32>, Vec<u32>)> = std::sync::Mutex::new((Vec::new(), Vec::new()));

fn note_first_person(early: bool, lists: impl FnOnce() -> (Vec<u32>, Vec<u32>)) {
    if FP_NOTED.load(Relaxed) >= 80 {
        return;
    }
    if FP_UPDATES.fetch_add(1, Relaxed) == 90 {
        FP_NOTED.fetch_add(1, Relaxed);
        tracing::info!("first person: the view update goes on in first person (90 updates)");
    }
    let now = lists();
    let mut last = FP_LAST.lock().unwrap_or_else(|e| e.into_inner());
    if (now.0.is_empty() && now.1.is_empty()) || *last == now {
        return;
    }
    FP_NOTED.fetch_add(1, Relaxed);
    let hex = |v: &[u32]| v.iter().map(|h| format!("{h:#010x}")).collect::<Vec<_>>().join(" ");
    tracing::info!(window = %hex(&now.0), first = %hex(&now.1), early, "first person: actions in this update");
    *last = now;
}

/// Patches the call when `VICTORY_FIRST_PERSON` asks for it (`None`: not
/// asked, nothing touched); a line in the log and on standard output.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
pub unsafe fn apply_asked(base: usize, size: usize) -> Option<Hooked> {
    if !asked(std::env::var("VICTORY_FIRST_PERSON").ok().as_deref()) {
        return None;
    }
    // SAFETY: the caller's promise.
    let done = unsafe { apply(base, size) };
    let site = format_args!("{:#x}", WINDOW + CALL);
    match done {
        Hooked::Done => {
            tracing::info!(site = %site, "first person (VICTORY_FIRST_PERSON): View's fourth step, by the title's own toggle");
            println!("first person: the title's toggle answers View after the farthest camera");
        }
        Hooked::Differs => {
            tracing::warn!(site = %site, "first person (VICTORY_FIRST_PERSON): not patched, the title's bytes are not the ones expected (another build?)");
            println!("first person: not patched (the title's bytes differ)");
        }
        Hooked::Failed(why) => {
            tracing::warn!(site = %site, why, "first person (VICTORY_FIRST_PERSON): not patched");
            println!("first person: not patched ({why})");
        }
    }
    Some(done)
}

/// # Safety
/// As [`apply_asked`].
unsafe fn apply(base: usize, size: usize) -> Hooked {
    let ends = [UPDATE + UPDATE_LEN, WINDOW + WINDOW_BYTES.len(), PRESSED + PRESSED_HEAD.len(), NEXT + NEXT_HEAD.len()];
    if ends.iter().any(|&end| end > size) {
        return Hooked::Failed("outside the image");
    }
    // SAFETY: inside the mapped image (checked above).
    let bytes = |at: usize, len: usize| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) };
    if fnv(bytes(UPDATE, UPDATE_LEN)) != UPDATE_HASH {
        tracing::warn!("first person: the view update's bytes differ");
        return Hooked::Differs;
    }
    if let Err(what) = check_window(bytes(WINDOW, WINDOW_BYTES.len()), bytes(PRESSED, PRESSED_HEAD.len()), bytes(NEXT, NEXT_HEAD.len())) {
        tracing::warn!(what, "first person: differs");
        return Hooked::Differs;
    }
    TITLE_PRESSED.store(base + PRESSED, Relaxed);
    TITLE_NEXT.store(base + NEXT, Relaxed);
    // The first list's function, only if its bytes are the ones read (the
    // actions' pointer is the window's own, checked with it).
    if EARLY + EARLY_HEAD.len() <= size && bytes(EARLY, EARLY_HEAD.len()) == EARLY_HEAD {
        TITLE_EARLY.store(base + EARLY, Relaxed);
        TITLE_ACTIONS.store(base + ACTIONS, Relaxed);
    } else {
        tracing::warn!("first person: the first list's function differs; View leaves first person only by the window's list");
    }
    let at = base + WINDOW + CALL;
    // Room for the stub within a rel32 of the call (as the other hooks of
    // this tree: settings_hook, queue_hook).
    let Some(to) = crate::console_insn::near(at) else {
        return Hooked::Failed("no room for code near the title's");
    };
    let Some(mut call) = crate::console_insn::jump(at, to) else {
        return Hooked::Failed("out of reach");
    };
    call[0] = 0xe8;
    let code = stub(toggle_pressed as *const () as usize);
    // SAFETY: our own fresh code memory, which nothing runs yet; then the
    // title's call (five bytes, compared above), which nothing runs either.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), to as *mut u8, code.len());
        if let Err(why) = crate::constant_ring::write_code(at, &call) {
            return Hooked::Failed(why);
        }
    }
    Hooked::Done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn seen(state: i32, distance: i32) -> Seen {
        Seen { state, distance, fourth: false, forced: false, phone: false }
    }

    #[test]
    fn only_the_switch_asks_for_it() {
        assert!(!asked(None));
        assert!(!asked(Some("0")));
        assert!(!asked(Some("")));
        assert!(asked(Some("1")));
        assert!(asked(Some(" On ")));
    }

    #[test]
    fn the_window_is_checked_byte_for_byte_and_its_call_goes_to_the_title_s_function() {
        assert_eq!(check_window(&WINDOW_BYTES, &PRESSED_HEAD, &NEXT_HEAD), Ok(()));
        assert_eq!(WINDOW + WINDOW_BYTES.len(), UPDATE + UPDATE_LEN, "the hash ends at the call's end");
        assert_eq!(WINDOW + CALL, 0x422_42de);
        assert_eq!(&WINDOW_BYTES[..3], &[0x48, 0x89, 0xf1], "mov rcx, rsi: the context in rsi");
        for i in 0..WINDOW_BYTES.len() {
            let mut other = WINDOW_BYTES;
            other[i] ^= 1;
            assert!(check_window(&other, &PRESSED_HEAD, &NEXT_HEAD).is_err(), "byte {i}");
        }
        let mut short = PRESSED_HEAD;
        short[0] = 0xcc;
        assert_eq!(check_window(&WINDOW_BYTES, &short, &NEXT_HEAD), Err("the pressed-action function"));
        let mut next = NEXT_HEAD;
        next[7] = 0;
        assert_eq!(check_window(&WINDOW_BYTES, &PRESSED_HEAD, &next), Err("the next-distance function"));
        assert_eq!(check_window(&WINDOW_BYTES[..10], &PRESSED_HEAD, &NEXT_HEAD), Err("the call's window"));
    }

    #[test]
    fn fnv_is_fnv_1a_64() {
        assert_eq!(fnv(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn the_stub_passes_rsi_and_jumps_to_the_hook() {
        let code = stub(0x1122_3344_5566_7788);
        assert_eq!(code, [0x49, 0x89, 0xf1, 0x48, 0xb8, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0xff, 0xe0]);
    }

    /// The title's answer with `down` the actions pressed; how often asked.
    fn ask(action: u32, down: &[u32], seen_now: Seen, next_is: i32) -> (bool, Option<Step>, usize, bool) {
        ask_early(action, down, false, seen_now, next_is)
    }

    /// As [`ask`], with `early` View's press in the update's first list.
    fn ask_early(action: u32, down: &[u32], early: bool, seen_now: Seen, next_is: i32) -> (bool, Option<Step>, usize, bool) {
        let asks = Cell::new(0);
        let looked = Cell::new(false);
        let (yes, step) = answer(
            action,
            |a| {
                asks.set(asks.get() + 1);
                down.contains(&a)
            },
            early,
            || {
                looked.set(true);
                seen_now
            },
            |_| next_is,
        );
        (yes, step.map(|(_, s)| s), asks.get(), looked.get())
    }

    #[test]
    fn the_title_s_answer_is_asked_first_and_kept() {
        // Its toggle pressed: yes, and nothing else asked or read.
        assert_eq!(ask(TOGGLE, &[TOGGLE], seen(NORMAL, 0), 1), (true, None, 1, false));
        // Another action of the title's through the same function: its own answer.
        assert_eq!(ask(VIEW[0], &[VIEW[0]], seen(NORMAL, 2), 3), (true, None, 1, false));
        assert_eq!(ask(0x1234, &[VIEW[0]], seen(NORMAL, 2), 3), (false, None, 1, false));
        // No View: no, and the context is not read.
        assert_eq!(ask(TOGGLE, &[], seen(NORMAL, 2), 3), (false, None, 3, false));
    }

    #[test]
    fn view_goes_to_first_person_after_the_farthest_distance_and_back() {
        for view in VIEW {
            assert!(!ask(TOGGLE, &[view], seen(NORMAL, 0), 1).0);
            assert!(!ask(TOGGLE, &[view], seen(NORMAL, 1), 2).0);
            assert!(!ask(TOGGLE, &[view], seen(NORMAL, 2), 0).0, "the title steps on within the three");
            assert_eq!(ask(TOGGLE, &[view], seen(NORMAL, 2), 3).1, Some(Step::Enter));
            assert_eq!(ask(TOGGLE, &[view], seen(FIRST_PERSON, 2), 3).1, Some(Step::Leave));
            // The glitch's first person (any distance) is left the same way.
            assert_eq!(ask(TOGGLE, &[view], seen(FIRST_PERSON, 0), 1).1, Some(Step::Leave));
        }
    }

    #[test]
    fn the_fourth_distance_keeps_its_place() {
        // At 1 with distance 2 off, the title's next is 3: first person.
        assert_eq!(step(seen(NORMAL, 1), || 3), Some(Step::Enter));
        // On the fourth distance: the title's own step, back to the first.
        let fourth = Seen { fourth: true, ..seen(NORMAL, 3) };
        assert_eq!(step(fourth, || panic!("not asked")), None);
        assert_eq!(step(seen(NORMAL, 3), || panic!("not asked")), None);
        // The other override is the title's.
        assert_eq!(step(seen(1, 2), || panic!("not asked")), None);
    }

    #[test]
    fn the_way_in_waits_for_the_phone_and_a_forced_view() {
        assert_eq!(step(Seen { phone: true, ..seen(NORMAL, 2) }, || 3), None);
        assert_eq!(step(Seen { forced: true, ..seen(NORMAL, 2) }, || 3), None);
    }

    /// As the title's own toggle out of first person, which asks neither.
    #[test]
    fn the_way_out_does_not_wait_for_the_phone_or_a_forced_view() {
        assert_eq!(step(Seen { phone: true, ..seen(FIRST_PERSON, 2) }, || 3), Some(Step::Leave));
        assert_eq!(step(Seen { forced: true, ..seen(FIRST_PERSON, 2) }, || 3), Some(Step::Leave));
    }

    #[test]
    fn view_in_the_first_list_only_leaves_first_person() {
        // In first person the window's list has no View: the first list's press leaves.
        assert_eq!(ask_early(TOGGLE, &[], true, seen(FIRST_PERSON, 2), 3), (true, Some(Step::Leave), 3, true));
        // Not with the phone up (the phone's camera is state 2 too).
        assert_eq!(ask_early(TOGGLE, &[], true, Seen { phone: true, ..seen(FIRST_PERSON, 2) }, 3).0, false);
        // Anywhere else it asks nothing: the way in stays the window's View.
        assert_eq!(ask_early(TOGGLE, &[], true, seen(NORMAL, 2), 3), (false, None, 3, true));
        // Without it, nothing is read.
        assert_eq!(ask_early(TOGGLE, &[], false, seen(FIRST_PERSON, 2), 3), (false, None, 3, false));
        // Only the toggle's call asks.
        assert_eq!(ask_early(VIEW[0], &[], true, seen(FIRST_PERSON, 2), 3), (false, None, 1, false));
    }
}
