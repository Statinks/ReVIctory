//! The title's live quality levels as its settings object holds them
//! (`VICTORY_TITLE_SETTINGS_PROBE`, on unless `0`): a line when they are
//! first there and whenever one changes, from a look every second, which
//! the overlay's menu also shows (`victory_gpu::overlay::feed`).
//!
//! With `VICTORY_TITLE_SETTINGS_EDIT` (on unless `0`) the menu can change them: the
//! title's settings update calls [`update_hook`] first
//! (`victory_loader::settings_hook`), which hands a copy of the current
//! settings with the levels chosen to the title's own request function, on
//! the title's thread; the update right after applies it as the title's
//! menu would. Otherwise this reads only.
//!
//! The enum members of the title's settings (`directionalShadowQuality`,
//! `volumetricsQuality`, ...) are not in `settings.xml`, so the log is the
//! only place that says which levels the console build runs at, and so
//! which values of `VICTORY_TITLE_QUALITY` (`victory_loader::title_quality`)
//! are lower. The object is found as the title's `GetCurrentSettings`
//! (+0x504c1c0) finds it: the manager at `[[+0xaad3ce0] + 8]`, whose virtual
//! function +0x48 (+0x5073a10) gives +0x848, and the collection at +0x450 of
//! that. The getter's bytes are compared first; another build of the title,
//! and the probe stays off and says so.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use victory_gpu::overlay::feed::{LOD_KNOBS, TitleKnob, lod_index, lod_knob};
use victory_loader::settings_hook;
use victory_loader::title_quality::{KNOBS, TITLE};

/// The manager's global and the virtual function the getter expects.
const MANAGER: usize = 0xaad_3ce0;
const SETTINGS_OF: usize = 0x507_3a10;
/// `lea rax, [rcx + 848h]`: what that function does.
const SETTINGS_OF_BYTES: [u8; 7] = [0x48, 0x8d, 0x81, 0x48, 0x08, 0x00, 0x00];
const COLLECTION: usize = 0x848 + 0x450;

/// `n` bytes at `address` of our own process, if they can be read.
pub(crate) fn peek(address: usize, n: usize) -> Option<u64> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if n > 8 || address == 0 {
        return None;
    }
    let mut value = [0u8; 8];
    // SAFETY: the kernel copies at most eight bytes into `value`, and fails
    // where there is nothing to read.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), address as *const _, value.as_mut_ptr().cast(), n, std::ptr::null_mut())
    };
    (ok != 0).then(|| u64::from_le_bytes(value))
}

pub(crate) fn same_bytes(at: usize, bytes: &[u8]) -> bool {
    bytes.iter().enumerate().all(|(i, &b)| peek(at + i, 1) == Some(u64::from(b)))
}

/// The live collection, if the title has made its manager.
fn collection(base: usize) -> Option<usize> {
    let manager_holder = peek(base + MANAGER, 8)? as usize;
    let manager = peek(manager_holder + 8, 8)? as usize;
    let vtable = peek(manager, 8)? as usize;
    let settings_of = peek(vtable + 0x48, 8)? as usize;
    (settings_of == base + SETTINGS_OF).then_some(manager + COLLECTION)
}

/// The levels, in the order of [`KNOBS`].
fn levels(collection: usize) -> Option<Vec<u32>> {
    KNOBS.iter().map(|k| peek(collection + k.offset, 4).map(|v| v as u32)).collect()
}

/// The draw-distance values ([`LOD_KNOBS`]), in their order.
fn lod_values(collection: usize) -> Option<Vec<f32>> {
    LOD_KNOBS.iter().map(|k| peek(collection + k.1, 4).map(|v| f32::from_bits(v as u32))).collect()
}

/// The key the menu keeps draw-distance value `name` under (overlay.txt).
fn lod_key(name: &str) -> String {
    format!("title_{name}")
}

/// Of the draw-distance values the menu kept ([`lod_key`]), those that differ
/// from the live ones `now` (indices into the values offered): the changes
/// that ask for them again.
fn saved_lod(now: &[u32]) -> Vec<(&'static str, u32)> {
    saved_lod_from(now, |key| victory_gpu::overlay::saved_setting(key))
}

fn saved_lod_from(now: &[u32], saved: impl Fn(&str) -> Option<String>) -> Vec<(&'static str, u32)> {
    LOD_KNOBS
        .iter()
        .zip(now)
        .filter_map(|(k, &live)| {
            let want: f32 = saved(&lod_key(k.0))?.trim().parse().ok().filter(|x: &f32| x.is_finite())?;
            let i = lod_index(k.2, want);
            (i != live).then_some((k.0, i))
        })
        .collect()
}

/// Whether draw-distance values read look like the title's (a LOD scale
/// above 0, the others in their ranges): only then are they offered, so
/// another layout, or settings not loaded yet, offer nothing.
fn lod_plausible(v: &[f32]) -> bool {
    v.len() == 3
        && v.iter().all(|x| x.is_finite())
        && v[0] > 0.0
        && v[0] <= 4.0
        && (0.0..=32.0).contains(&v[1])
        && (-8.0..=8.0).contains(&v[2])
}

/// `name=value` for each level.
fn describe(levels: &[u32]) -> String {
    KNOBS.iter().zip(levels).map(|(k, v)| format!("{}={v}", k.name)).collect::<Vec<_>>().join(", ")
}

/// Starts the probe for the image at `base`, unless switched off.
pub(crate) fn start(base: usize) {
    victory_gpu::overlay::feed::set_title_thread_point(title_thread_point);
    if base == 0 || std::env::var_os("VICTORY_TITLE_SETTINGS_PROBE").is_some_and(|v| v == "0") {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-title-settings".into()).spawn(move || run(base));
    });
}

fn run(base: usize) {
    if !same_bytes(base + TITLE.getter_at, TITLE.getter_head) || !same_bytes(base + SETTINGS_OF, &SETTINGS_OF_BYTES) {
        tracing::info!("title settings probe off: the title's getter is not the one expected (another build?)");
        return;
    }
    let mut last: Option<Vec<u32>> = None;
    let mut start: Option<Vec<u32>> = None;
    let mut lod_last: Option<Vec<u32>> = None;
    let mut lod_start: Option<Vec<u32>> = None;
    let mut lod_asked_again = false;
    loop {
        // Once a second, for the overlay's menu.
        std::thread::sleep(Duration::from_secs(1));
        let Some(now) = collection(base).and_then(levels) else { continue };
        // Before the settings are loaded the object is all zeros but for
        // what the constructor set: the first values that are not all zero
        // and hold still over two looks are the run's start.
        if start.is_none() && last.as_ref() == Some(&now) && now.iter().any(|&v| v != 0) {
            start = Some(now.clone());
        }
        let at_start = start.as_deref().unwrap_or(&now);
        // The draw-distance values, first in the menu (indices into the
        // values it offers), once they look like the title's.
        let lod = collection(base).and_then(lod_values).filter(|v| lod_plausible(v));
        let lod_now: Option<Vec<u32>> = lod.as_ref().map(|v| LOD_KNOBS.iter().zip(v).map(|(k, &x)| lod_index(k.2, x)).collect());
        if lod_start.is_none() && start.is_some() {
            lod_start.clone_from(&lod_now);
        }
        // Once the title's settings are loaded: the values the menu kept
        // ([`saved_lod`]) are asked for again, the game keeping none itself.
        if !lod_asked_again
            && lod_start.is_some()
            && let Some(lod_now) = &lod_now
        {
            lod_asked_again = true;
            let changes = saved_lod(lod_now);
            if !changes.is_empty() {
                tracing::info!(?changes, "title settings: the draw-distance values the menu kept asked for again at the start");
                victory_gpu::overlay::feed::ask_title_settings(changes);
            }
        }
        let mut knobs: Vec<TitleKnob> = Vec::new();
        if let Some(lod_now) = &lod_now {
            let lod_at_start = lod_start.as_deref().unwrap_or(lod_now);
            knobs.extend(LOD_KNOBS.iter().zip(lod_now.iter().zip(lod_at_start)).map(|(k, (&value, &start))| TitleKnob {
                name: k.0,
                value,
                start,
                max: k.2.len() as u32 - 1,
            }));
        }
        knobs.extend(
            KNOBS.iter().zip(now.iter().zip(at_start)).map(|(k, (&value, &start))| TitleKnob { name: k.name, value, start, max: k.max }),
        );
        victory_gpu::overlay::feed::publish_title_settings(knobs, editable(), update_seen());
        check_expected(&now, lod_now.as_deref());
        if let Some(values) = &lod
            && lod_last.as_ref() != lod_now.as_ref()
        {
            tracing::info!(
                lod_scale = values[0],
                small_cull = values[1],
                vehicle_lod_bias = values[2],
                "title settings: the draw-distance values (the menu's Title tab can change them, and keeps the choice for the next start)"
            );
            lod_last.clone_from(&lod_now);
        }
        if last.as_ref() != Some(&now) {
            if last.is_some() || now.iter().any(|&v| v != 0) {
                tracing::info!(levels = %describe(&now), "title settings: the live quality levels (VICTORY_TITLE_QUALITY can set them)");
            }
            last = Some(now);
        }
    }
}

/// Whether the overlay's menu can change the levels, or why not.
fn editable() -> Result<(), String> {
    match settings_hook::hooked() {
        Some(Ok(())) => Ok(()),
        Some(Err(why)) => Err(format!("Read-only: {why}.")),
        None => Err("Read-only: VICTORY_TITLE_SETTINGS_EDIT=0 at launch. Start the game without it to change these here (the game applies them itself).".to_owned()),
    }
}

/// Milliseconds since the first look (a clock for the update's last call).
fn now_ms() -> u64 {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_millis() as u64 + 1
}

pub(crate) fn thread_id() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// The game's settings update as our hook saw it: calls, when the last was
/// ([`now_ms`]; 0: never) and on which thread.
static UPDATE_CALLS: AtomicU64 = AtomicU64::new(0);
static UPDATE_LAST_MS: AtomicU64 = AtomicU64::new(0);
static UPDATE_THREAD: AtomicU32 = AtomicU32::new(0);

/// The calls so far and seconds since the last (`None`: none yet).
fn update_seen() -> (u64, Option<f32>) {
    let last = UPDATE_LAST_MS.load(Relaxed);
    (UPDATE_CALLS.load(Relaxed), (last != 0).then(|| now_ms().saturating_sub(last) as f32 / 1000.0))
}

/// The levels a request set, to be read back: when, and name and value.
static EXPECTED: Mutex<Option<(std::time::Instant, Vec<(&'static str, u32)>)>> = Mutex::new(None);

/// How a request was taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Path {
    /// By the game's settings update, which applies it right after.
    Update,
    /// By our fallback on the thread the update ran on, which applies it as
    /// the update would.
    Fallback,
}

/// The title's settings update calls this first, on the title's thread
/// (`victory_loader::settings_hook`, with `VICTORY_TITLE_SETTINGS_EDIT`, on
/// unless `0`): it is counted (for the menu and the log), and when the
/// overlay's menu has asked for levels, a copy of the current settings with
/// them goes to the title's own request function, which the update right
/// after applies (and its listeners remake what depends on them).
pub extern "system" fn update_hook(manager: *mut u8) {
    let calls = UPDATE_CALLS.fetch_add(1, Relaxed) + 1;
    UPDATE_LAST_MS.store(now_ms(), Relaxed);
    if calls == 1 || UPDATE_THREAD.load(Relaxed) == 0 {
        let thread = thread_id();
        UPDATE_THREAD.store(thread, Relaxed);
        tracing::info!(thread, "title settings: the game's settings update runs (its first call seen)");
    }
    // The Cheats tab's waiting clicks: this is the game's update thread.
    crate::title_cheats::update_point();
    if !victory_gpu::overlay::feed::title_settings_pending() {
        return;
    }
    let Some(changes) = victory_gpu::overlay::feed::take_title_settings_request() else {
        return;
    };
    let Some(base) = crate::runtime::main_image() else { return };
    take(base, manager, &changes, Path::Update);
}

/// The title called into our layer (`overlay::feed::title_thread_point`,
/// only with a request waiting): if the game's settings update has not run
/// for a second while the request has waited 1.5 s, and this is the thread
/// it last ran on, the request is made here and applied as the update
/// would (`VICTORY_TITLE_SETTINGS_FALLBACK`, on unless `0`). Otherwise the
/// menu says what it waits for.
fn title_thread_point() {
    let thread = UPDATE_THREAD.load(Relaxed);
    let since_update = now_ms().saturating_sub(UPDATE_LAST_MS.load(Relaxed));
    let waited = victory_gpu::overlay::feed::title_settings_request_age().unwrap_or_default();
    // The menu's "Apply" / "Force apply": on whichever of the title's threads
    // calls first (its frame wait or input reading), as long as the update is
    // not actively running right now.
    let forced = victory_gpu::overlay::feed::title_settings_forced();
    if forced {
        if thread == 0 || since_update < 200 {
            return;
        }
    } else if thread == 0 || thread != thread_id() || since_update < 1000 || waited < Duration::from_millis(1500) {
        return;
    }
    static SAID: AtomicBool = AtomicBool::new(false);
    let fallback = std::env::var_os("VICTORY_TITLE_SETTINGS_FALLBACK").is_none_or(|v| v != "0");
    if !fallback || !settings_hook::apply_requested_known() {
        if !SAID.swap(true, Relaxed) {
            tracing::info!(since_update_s = since_update / 1000, fallback, "title settings: a change waits; the game's settings update has not run lately");
        }
        return;
    }
    let Some(base) = crate::runtime::main_image() else { return };
    let Some(manager) = peek(base + MANAGER, 8).and_then(|holder| peek(holder as usize + 8, 8)) else {
        return;
    };
    let Some(changes) = victory_gpu::overlay::feed::take_title_settings_request() else {
        return;
    };
    tracing::info!(thread, on = thread_id(), forced, since_update_s = since_update / 1000, "title settings: the game's settings update has not run lately; the change is made at a call of the title's into ours");
    take(base, manager as usize as *mut u8, &changes, Path::Fallback);
}

/// Makes the request (and, on the fallback, the apply) and says what came
/// of it.
fn take(base: usize, manager: *mut u8, changes: &[(&'static str, u32)], path: Path) {
    use victory_gpu::overlay::feed::{Outcome, title_settings_outcome};
    // (A panic must not unwind into the title's code.)
    let done = std::panic::catch_unwind(|| {
        let (what, changed) = request(base, manager, changes)?;
        if path == Path::Fallback {
            apply_requested(base, manager, !changed)?;
        }
        Ok::<_, String>((what, changed))
    })
    .unwrap_or_else(|_| Err("a panic in our code".to_owned()));
    let by = match path {
        Path::Update => "the game's settings update",
        Path::Fallback => "our forced apply",
    };
    match done {
        Ok((what, true)) => {
            let set: Vec<(&'static str, u32)> = changes.to_vec();
            *EXPECTED.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), set));
            tracing::info!(levels = %what, by, "menu: the title's quality levels asked of its settings request; reading them back");
            title_settings_outcome(Outcome::Waiting, format!("Taken by {by}: {what}; reading the levels back."));
        }
        Ok((what, false)) => {
            tracing::info!(levels = %what, by, "menu: the title's settings request saw no change (forced apply ran)");
            title_settings_outcome(Outcome::Applied, format!("Applied ({what})."));
        }
        Err(why) => {
            tracing::warn!(why, by, "title settings: the menu's levels not asked of the title");
            title_settings_outcome(Outcome::Refused, format!("Not applied: {why}."));
        }
    }
}

/// What the update does with +0x2488 set: apply +0xf40 (unless a deferred
/// apply waits), then clear the flag. When `force_now` is true (user clicked
/// Apply with no new delta), still invokes the apply routine directly.
fn apply_requested(base: usize, manager: *mut u8, force_now: bool) -> Result<(), String> {
    // SAFETY: the manager's flags, on the thread its update runs on.
    let flagged = unsafe { manager.add(settings_hook::APPLY_FLAG).read() } != 0;
    if !flagged && !force_now {
        // A change that waits for the deferred apply: the game's own.
        return Ok(());
    }
    type Apply = unsafe extern "system" fn(*mut u8);
    // SAFETY: the function the update calls (its bytes compared at load),
    // with the manager, on the thread the update last ran on.
    unsafe {
        let apply: Apply = std::mem::transmute::<usize, Apply>(base + settings_hook::APPLY_REQUESTED_AT);
        apply(manager);
        manager.add(settings_hook::APPLY_FLAG).write(0);
    }
    Ok(())
}

/// After a request: whether the levels read back hold what it set, at
/// least 1.5 s on (the probe's look, once a second).
fn check_expected(now: &[u32], lod: Option<&[u32]>) {
    use victory_gpu::overlay::feed::{Outcome, title_settings_outcome};
    let mut expected = EXPECTED.lock().unwrap_or_else(|e| e.into_inner());
    let Some((at, set)) = expected.as_ref() else { return };
    if at.elapsed() < Duration::from_millis(1500) {
        return;
    }
    let mut held = Vec::new();
    let mut lost = Vec::new();
    for (name, value) in set {
        let live = if let Some(i) = KNOBS.iter().position(|k| k.name == *name) {
            now.get(i).copied().unwrap_or(u32::MAX)
        } else if let Some(i) = LOD_KNOBS.iter().position(|k| k.0 == *name) {
            lod.and_then(|l| l.get(i).copied()).unwrap_or(u32::MAX)
        } else {
            continue;
        };
        if live == *value {
            held.push(format!("{name} {value}"));
            // A draw-distance value the game took: kept for the next start.
            if let Some((_, choices)) = lod_knob(name)
                && let Some(x) = choices.get(*value as usize)
            {
                victory_gpu::overlay::save_setting(&lod_key(name), &format!("{x}"));
            }
        } else {
            lost.push(format!("{name} is {live}, not {value}"));
        }
    }
    if lost.is_empty() {
        tracing::info!(levels = %held.join(", "), "title settings: the levels asked for hold");
        title_settings_outcome(Outcome::Applied, format!("Applied: {}.", held.join(", ")));
    } else {
        tracing::warn!(lost = %lost.join(", "), "title settings: the levels asked for do not hold (the game put them back, or has not applied them)");
        title_settings_outcome(Outcome::Refused, format!("The game did not keep them: {}.", lost.join(", ")));
    }
    *expected = None;
}

/// The settings wrapper as the title's request takes it.
#[repr(C, align(16))]
struct Wrapper([u8; settings_hook::WRAPPER_LEN.next_multiple_of(16)]);

/// Asks the title of the image at `base` for `changes` through the request
/// of `manager`, on the thread of its settings update.
fn request(base: usize, manager: *mut u8, changes: &[(&'static str, u32)]) -> Result<(String, bool), String> {
    // The manager is the one the request belongs to: its vtable's slot holds
    // the request's thunk (compared at load with the request itself).
    let vtable = peek(manager as usize, 8).ok_or("the manager cannot be read")? as usize;
    if vtable != base + settings_hook::VTABLE_AT
        || peek(vtable + settings_hook::REQUEST_SLOT, 8) != Some((base + settings_hook::TITLE.thunk_at) as u64)
    {
        return Err("the settings manager is not the one expected".to_owned());
    }
    let mut wrapper = Box::new(Wrapper([0; settings_hook::WRAPPER_LEN.next_multiple_of(16)]));
    let mut said = Vec::new();
    // SAFETY: the title's current settings wrapper, on the title's thread
    // inside its own settings update (nothing changes it meanwhile); our
    // copy is as long; each level is a 4-byte member inside it.
    unsafe {
        std::ptr::copy_nonoverlapping(manager.add(settings_hook::CURRENT), wrapper.0.as_mut_ptr(), settings_hook::WRAPPER_LEN);
        for (name, value) in changes {
            if let Some(knob) = KNOBS.iter().find(|k| k.name == *name) {
                if *value > knob.max {
                    continue;
                }
                let at = settings_hook::COLLECTION + knob.offset;
                let was = wrapper.0.as_ptr().add(at).cast::<u32>().read();
                wrapper.0.as_mut_ptr().add(at).cast::<u32>().write(*value);
                said.push(format!("{name} {was} -> {value}"));
            } else if let Some((offset, choices)) = lod_knob(name) {
                // A draw-distance value: the index of a value offered.
                let Some(&x) = choices.get(*value as usize) else { continue };
                let at = settings_hook::COLLECTION + offset;
                let was = f32::from_bits(wrapper.0.as_ptr().add(at).cast::<u32>().read());
                wrapper.0.as_mut_ptr().add(at).cast::<u32>().write(x.to_bits());
                said.push(format!("{name} {was:.2} -> {x:.2}"));
            }
        }
    }
    if said.is_empty() {
        return Ok(("nothing to apply".to_owned(), false));
    }
    type Request = unsafe extern "system" fn(*mut u8, *const u8) -> u8;
    // SAFETY: the title's request function (its bytes compared at load), as
    // its vtable calls it: the manager and a settings wrapper, on the thread
    // that updates the settings. It copies what it needs (by value).
    let changed = unsafe {
        let request: Request = std::mem::transmute::<usize, Request>(base + settings_hook::TITLE.request_at);
        request(manager, wrapper.0.as_ptr()) & 1 != 0
    };
    Ok((said.join(", "), changed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kept draw-distance values that differ from the live ones are asked
    /// for again; equal, missing or unreadable ones are not.
    #[test]
    fn kept_draw_distance_values_are_asked_again() {
        let kept = |key: &str| match key {
            "title_lodScale" => Some("0.35".to_owned()),
            "title_smallCullThreshold" => Some("1".to_owned()),
            "title_vehicleLodBias" => Some("nonsense".to_owned()),
            _ => None,
        };
        // Live: lodScale 1.00 (index 3), cull 1.0 (index 0), bias 0.0 (index 0).
        assert_eq!(saved_lod_from(&[3, 0, 0], kept), vec![("lodScale", 0)]);
        assert!(saved_lod_from(&[0, 0, 0], kept).is_empty());
        assert!(saved_lod_from(&[3, 0, 0], |_| None).is_empty());
    }

    /// Draw-distance values are offered only when they look like the title's.
    #[test]
    fn draw_distance_values_are_checked() {
        assert!(lod_plausible(&[1.0, 1.0, 0.0]));
        assert!(lod_plausible(&[0.35, 2.5, 0.5]));
        assert!(!lod_plausible(&[0.0, 0.0, 0.0]));
        assert!(!lod_plausible(&[f32::NAN, 1.0, 0.0]));
        assert!(!lod_plausible(&[1.0e9, 1.0, 0.0]));
        assert!(!lod_plausible(&[1.0, 1.0]));
    }

    #[test]
    fn levels_are_described_by_name() {
        let levels: Vec<u32> = (0..KNOBS.len() as u32).collect();
        let line = describe(&levels);
        assert!(line.starts_with("ambientLightingQuality=0, directionalShadowQuality=1"));
        assert_eq!(line.matches('=').count(), KNOBS.len());
    }

    /// The request goes to the title's function with the manager and a copy
    /// of the current settings holding the levels asked for, the current
    /// ones untouched; a manager of another vtable is refused. On a fake
    /// image: a "request" at the request's place that keeps what it got.
    #[test]
    fn the_request_gets_a_changed_copy() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let shadow = KNOBS.iter().find(|k| k.name == "directionalShadowQuality").unwrap().offset;
        let tiles = KNOBS.iter().find(|k| k.name == "localShadowQuality").unwrap().offset;
        let at = |o: usize| (settings_hook::COLLECTION + o) as u32;
        // mov eax, [rdx+shadow] ; mov [rcx+10h], eax ; mov eax, [rdx+tiles] ;
        // mov [rcx+14h], eax ; mov [rcx+18h], rdx ; mov byte [rcx+2488h], 1 ;
        // mov al, 1 ; ret (the flag as the real one sets it)
        let mut code = vec![0x8b, 0x82];
        code.extend(at(shadow).to_le_bytes());
        code.extend([0x89, 0x41, 0x10, 0x8b, 0x82]);
        code.extend(at(tiles).to_le_bytes());
        code.extend([0x89, 0x41, 0x14, 0x48, 0x89, 0x51, 0x18, 0xc6, 0x81, 0x88, 0x24, 0x00, 0x00, 0x01, 0xb0, 0x01, 0xc3]);
        // The apply of a requested change: mov dword [rcx+20h], 5ah ; ret.
        let apply = [0xc7, 0x41, 0x20, 0x5a, 0x00, 0x00, 0x00, 0xc3];
        // SAFETY: memory of our own: reserved, the pages used committed,
        // written and run inside it.
        unsafe {
            let size = settings_hook::VTABLE_AT + 0x1000;
            let base = VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_READWRITE) as usize;
            assert_ne!(base, 0);
            let request_page = (base + settings_hook::TITLE.request_at) & !0xfff;
            assert_ne!(VirtualAlloc(request_page as *const _, 0x3000, MEM_COMMIT, PAGE_EXECUTE_READWRITE), std::ptr::null_mut());
            std::ptr::copy_nonoverlapping(apply.as_ptr(), (base + settings_hook::APPLY_REQUESTED_AT) as *mut u8, apply.len());
            let vtable = base + settings_hook::VTABLE_AT;
            assert_ne!(VirtualAlloc(vtable as *const _, 0x1000, MEM_COMMIT, PAGE_READWRITE), std::ptr::null_mut());
            std::ptr::copy_nonoverlapping(code.as_ptr(), (base + settings_hook::TITLE.request_at) as *mut u8, code.len());
            ((vtable + settings_hook::REQUEST_SLOT) as *mut usize).write(base + settings_hook::TITLE.thunk_at);
            let mut manager = vec![0u8; 0x3000];
            let m = manager.as_mut_ptr();
            (m as *mut usize).write(vtable);
            let current = m.add(settings_hook::CURRENT + settings_hook::COLLECTION);
            current.add(shadow).cast::<u32>().write(0);
            current.add(tiles).cast::<u32>().write(2);
            let said = request(base, m, &[("directionalShadowQuality", 3), ("noSuchLevel", 1), ("localShadowQuality", 9)]).unwrap();
            assert_eq!(said, ("directionalShadowQuality 0 -> 3".to_owned(), true));
            // The copy had the new level and the old one where the value was
            // refused; the current settings are as they were.
            assert_eq!(m.add(0x10).cast::<u32>().read(), 3);
            assert_eq!(m.add(0x14).cast::<u32>().read(), 2);
            assert_ne!(m.add(0x18).cast::<usize>().read(), m as usize + settings_hook::CURRENT);
            assert_eq!(m.add(0x18).cast::<usize>().read() % 16, 0);
            assert_eq!(current.add(shadow).cast::<u32>().read(), 0);
            // Another object: refused, nothing called.
            m.add(0x10).cast::<u32>().write(0);
            (m as *mut usize).write(vtable + 8);
            assert!(request(base, m, &[("directionalShadowQuality", 3)]).is_err());
            assert_eq!(m.add(0x10).cast::<u32>().read(), 0);
            (m as *mut usize).write(vtable);
            // Taken by the update: the request sets the flag, the update
            // applies it after (not we).
            let flag = m.add(settings_hook::APPLY_FLAG);
            flag.write(0);
            take(base, m, &[("directionalShadowQuality", 2)], Path::Update);
            assert_eq!((flag.read(), m.add(0x20).cast::<u32>().read()), (1, 0));
            // Taken by the fallback: applied as the update would, the flag
            // cleared.
            flag.write(0);
            take(base, m, &[("directionalShadowQuality", 1)], Path::Fallback);
            assert_eq!(m.add(0x10).cast::<u32>().read(), 1);
            assert_eq!((flag.read(), m.add(0x20).cast::<u32>().read()), (0, 0x5a));
            // A change the request leaves for the deferred apply (no flag):
            // not applied unless `force_now` is true.
            m.add(0x20).cast::<u32>().write(0);
            assert!(apply_requested(base, m, false).is_ok());
            assert_eq!(m.add(0x20).cast::<u32>().read(), 0);
            assert!(apply_requested(base, m, true).is_ok());
            assert_eq!(m.add(0x20).cast::<u32>().read(), 0x5a);
            VirtualFree(base as *mut _, 0, MEM_RELEASE);
        }
    }
}
