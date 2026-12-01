//! What other crates give the menu, and what the menu asks of them.
//!
//! - Sections of rows: the HLE probes of the title's streaming
//!   (`victory_hle::title_stream`) put their latest look here; the menu's
//!   title tab shows each as rows of a name and a value.
//! - The title's quality levels (`victory_hle::title_settings`): their live
//!   values and whether they can be changed ([`publish_title_settings`]);
//!   the menu's changes wait here ([`request_title_settings`]) until the
//!   title's own settings update takes them on its thread
//!   ([`take_title_settings_request`]), and what came of it is said back
//!   ([`title_settings_outcome`]).
//! - The Cheats tab (`VICTORY_CHEATS`, `victory_hle::title_cheats`): which
//!   cheats the game's code allows ([`publish_cheats`]); a click waits here
//!   ([`request_cheat`]) until one of the title's threads takes it
//!   ([`take_cheat_request`]) and hands it to the game's own task queue, and
//!   what the game did is said back ([`cheat_outcome`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;

struct Section {
    name: &'static str,
    at: Instant,
    rows: Vec<(String, String)>,
}

static SECTIONS: Mutex<Vec<Section>> = Mutex::new(Vec::new());

/// Puts `rows` in place of what section `name` held.
pub fn publish(name: &'static str, rows: Vec<(String, String)>) {
    let mut sections = SECTIONS.lock().unwrap_or_else(|e| e.into_inner());
    let at = Instant::now();
    match sections.iter_mut().find(|s| s.name == name) {
        Some(s) => (s.at, s.rows) = (at, rows),
        None => sections.push(Section { name, at, rows }),
    }
}

/// Each section's name, seconds since it was given, and rows.
pub(crate) fn sections() -> Vec<(&'static str, f32, Vec<(String, String)>)> {
    let sections = SECTIONS.lock().unwrap_or_else(|e| e.into_inner());
    sections.iter().map(|s| (s.name, s.at.elapsed().as_secs_f32(), s.rows.clone())).collect()
}

/// The title's draw-distance values: floats of its settings object
/// (`settings.xml` lists them, but the game neither takes them from the file
/// nor writes a change back, run play-20261201-024058: the menu keeps its own
/// choice, `title_<name>` in overlay.txt, and asks for it again at each
/// start), at their offsets in that object (game_scarlett_master.exe 1.0.2.1: its
/// settings apply at +0x22434a0 reads them there; after ToLIManl/VIctory-Hydra
/// ecbd78be and eikkapine/victory-amd #58's VICTORY_LOD_KNOBS), and the values
/// the menu offers. The menu's knob for one holds an index into its values.
pub const LOD_KNOBS: &[(&str, usize, &[f32])] = &[
    ("lodScale", 0xd4, &[0.35, 0.5, 0.75, 1.0]),
    ("smallCullThreshold", 0x10c, &[1.0, 1.5, 2.5, 4.0]),
    ("vehicleLodBias", 0x184, &[0.0, 0.5, 1.0]),
];

/// The offset and the values offered of draw-distance value `name`, if it
/// is one ([`LOD_KNOBS`]).
pub fn lod_knob(name: &str) -> Option<(usize, &'static [f32])> {
    LOD_KNOBS.iter().find(|k| k.0 == name).map(|k| (k.1, k.2))
}

/// The index of the value of `choices` nearest `v`.
pub fn lod_index(choices: &[f32], v: f32) -> u32 {
    choices
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - v).abs().total_cmp(&(b.1 - v).abs()))
        .map_or(0, |(i, _)| i as u32)
}

/// A quality level of the title's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleKnob {
    /// Its name in the title's settings (`directionalShadowQuality`).
    pub name: &'static str,
    /// Its value now, and when the run began.
    pub value: u32,
    pub start: u32,
    /// The highest value offered.
    pub max: u32,
}

/// The title's levels as last read, whether they can be changed (or why
/// not), and when they were read.
#[derive(Clone, Debug)]
pub(crate) struct TitleSettings {
    pub(crate) knobs: Vec<TitleKnob>,
    pub(crate) edit: Result<(), String>,
    pub(crate) at: Instant,
    /// What came of the last change asked for, and when.
    pub(crate) done: Option<(Outcome, String, Instant)>,
    /// The game's settings update as our hook saw it: calls, and seconds
    /// since the last one (`None`: not since the start).
    pub(crate) update: (u64, Option<f32>),
}

/// Where a change asked for stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Asked, not taken by the game yet.
    Waiting,
    /// The game took it and applied it, and the levels read back hold it.
    Applied,
    /// Refused or put back, with the reason in the text.
    Refused,
}

/// Bytes the title's DirectStorage reads delivered since the start
/// (`victory_hle::modules::dstorage`), for the startup card.
static DATA_READ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A DirectStorage request of the title's finished with `bytes`.
#[inline]
pub fn add_data_read(bytes: u64) {
    DATA_READ.fetch_add(bytes, Relaxed);
}

pub(crate) fn data_read() -> u64 {
    DATA_READ.load(Relaxed)
}

static TITLE: Mutex<Option<TitleSettings>> = Mutex::new(None);
static REQUEST: Mutex<Option<Vec<(&'static str, u32)>>> = Mutex::new(None);
static PENDING: AtomicBool = AtomicBool::new(false);
/// When the waiting request was asked for.
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
/// What came of the last request before the levels were first published.
static OUTCOME: Mutex<Option<(Outcome, String, Instant)>> = Mutex::new(None);

/// The title's quality levels as read now; `edit`: whether the menu can
/// change them (`Err`: why not, shown in the menu); `update`: the game's
/// settings update's calls and seconds since its last.
pub fn publish_title_settings(knobs: Vec<TitleKnob>, edit: Result<(), String>, update: (u64, Option<f32>)) {
    let mut title = TITLE.lock().unwrap_or_else(|e| e.into_inner());
    let done = OUTCOME.lock().unwrap_or_else(|e| e.into_inner()).clone();
    *title = Some(TitleSettings { knobs, edit, at: Instant::now(), done, update });
}

/// What came of the change asked for, for the menu (and the log, by the
/// caller).
pub fn title_settings_outcome(outcome: Outcome, text: String) {
    let at = Instant::now();
    *OUTCOME.lock().unwrap_or_else(|e| e.into_inner()) = Some((outcome, text.clone(), at));
    if let Some(title) = TITLE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        title.done = Some((outcome, text, at));
    }
}

/// How long the waiting request has waited.
pub fn title_settings_request_age() -> Option<std::time::Duration> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).map(|t| t.elapsed())
}

/// A function of the HLE side's that may take a waiting request on the
/// title's thread ([`title_thread_point`]).
static TITLE_THREAD_POINT: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

/// Sets what [`title_thread_point`] runs.
pub fn set_title_thread_point(f: fn()) {
    let _ = TITLE_THREAD_POINT.set(f);
}

/// The title called into our layer (its frame wait, its input reading):
/// with a request waiting, the HLE side may take it here, on this thread.
#[inline]
pub fn title_thread_point() {
    if PENDING.load(Relaxed)
        && let Some(f) = TITLE_THREAD_POINT.get()
    {
        f();
    }
    if (CHEAT_PENDING.load(Relaxed) || CHEAT_TICKING.load(Relaxed))
        && let Some(f) = CHEAT_THREAD_POINT.get()
    {
        f();
    }
}

/// A cheat of the menu's Cheats tab (`VICTORY_CHEATS`). The HLE side
/// (`victory_hle::title_cheats`) makes it with the game's own functions, on
/// the game's update.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cheat {
    /// The player's health back to full.
    Heal,
    /// No wanted level.
    ClearWanted,
    /// One star more.
    WantedUp,
    /// One star less.
    WantedDown,
    /// The player's vehicle repaired.
    RepairVehicle,
    /// The next weather.
    NextWeather,
    /// The clock moved on to this hour (0-23), as the game skips time.
    SetHour(u8),
    /// One of the game's own cheat vehicles spawned in front of the player:
    /// the index in [`CHEAT_VEHICLES`].
    SpawnVehicle(u8),
    /// Cash added to the player's inventory by the game's own reward path.
    AddCash,
    /// God mode turned on (`true`) or off: the player's health refilled on
    /// the game's update while on.
    GodMode(bool),
    /// The clock set to this hour (0-23) by the game's script native
    /// `SET_CLOCK_TIME`, read back by `GET_CLOCK_HOURS` (the native bridge's
    /// proof, `victory_hle::title_natives`).
    NativeClock(u8),
    /// Where the player is now kept (`GET_ENTITY_COORDS` of
    /// `PLAYER_PED_ID`), for [`Cheat::GoToSpot`].
    SaveSpot,
    /// The player moved to the kept spot (the native `SET_ENTITY_COORDS`).
    GoToSpot,
    /// The player moved to a spot of the bench's file ([`bench_spots`]: its
    /// index there) and turned to its heading (`SET_ENTITY_COORDS`, then
    /// `SET_ENTITY_HEADING`).
    GoToNamedSpot(u8),
    /// Where the player is and its heading kept in the bench's file, as the
    /// next free `spotN` ([`next_spot_name`]).
    SaveNamedSpot,
    /// The clock held at the time it is when turned on.
    FreezeClock(bool),
    /// The weather held clear.
    WeatherClear(bool),
    /// No new traffic or pedestrians (the per-frame densities held at 0).
    NoTraffic(bool),
    /// The player proofed against all damage and kept without a wanted
    /// level.
    Invincible(bool),
    /// The weather set to this type (its index in the game's list,
    /// [`WEATHER_NAMES`]) and held, as Hold clear weather holds its own.
    WeatherType(u8),
    /// The gameplay camera asked to this heading and pitch (whole degrees,
    /// -180..=180 and -90..=90), its rotation logged before and after (the
    /// bench pipe's `cam <heading> <pitch>`, to see live what the heading
    /// is relative to).
    CamTurn(i16, i8),
    /// The gameplay camera's rotation and the player's heading logged (the
    /// pipe's `cam`).
    CamRead,
    /// The idle camera kept away: our input layer gives the title a short
    /// right-stick push, left and right in turn, every few seconds while no
    /// real input is in use (a bench hold).
    NoIdleCam(bool),
    /// Experimental: a candidate per-frame native (`+0x3cce090`) called
    /// each frame, to compare live with [`Cheat::NoIdleCam`].
    IdleByte(bool),
}

/// The game's cheat vehicles the Cheats tab spawns: the number of the
/// game's dormant cheat (7-15; 12 spawns the same model as 7 and is left
/// out) and what the menu calls it. The model names are not in the game's
/// code (64-bit model hashes only, `victory_hle::title_cheats`).
pub const CHEAT_VEHICLES: [(u8, &str); 8] =
    [(7, "No. 7"), (8, "No. 8"), (9, "No. 9"), (10, "No. 10"), (11, "No. 11"), (13, "No. 13"), (14, "No. 14"), (15, "No. 15")];

impl Cheat {
    /// Each kind of cheat once (a time of day stands for all hours).
    pub const ALL: [Cheat; 24] = [
        Cheat::Heal,
        Cheat::ClearWanted,
        Cheat::WantedUp,
        Cheat::WantedDown,
        Cheat::RepairVehicle,
        Cheat::NextWeather,
        Cheat::SetHour(0),
        Cheat::SpawnVehicle(0),
        Cheat::AddCash,
        Cheat::GodMode(false),
        Cheat::NativeClock(0),
        Cheat::SaveSpot,
        Cheat::GoToSpot,
        Cheat::GoToNamedSpot(0),
        Cheat::SaveNamedSpot,
        Cheat::FreezeClock(false),
        Cheat::WeatherClear(false),
        Cheat::NoTraffic(false),
        Cheat::Invincible(false),
        Cheat::WeatherType(0),
        Cheat::CamTurn(0, 0),
        Cheat::CamRead,
        Cheat::NoIdleCam(false),
        Cheat::IdleByte(false),
    ];

    /// A number for passing through the game's task queue: the kind in the
    /// low byte, its value (an hour, a vehicle, on or off) above it.
    pub fn code(self) -> u32 {
        match self {
            Cheat::Heal => 0,
            Cheat::ClearWanted => 1,
            Cheat::WantedUp => 2,
            Cheat::WantedDown => 3,
            Cheat::RepairVehicle => 4,
            Cheat::NextWeather => 5,
            Cheat::SetHour(h) => 6 | u32::from(h % 24) << 8,
            Cheat::SpawnVehicle(i) => 7 | u32::from(i) << 8,
            Cheat::AddCash => 8,
            Cheat::GodMode(on) => 9 | u32::from(on) << 8,
            Cheat::NativeClock(h) => 10 | u32::from(h % 24) << 8,
            Cheat::SaveSpot => 11,
            Cheat::GoToSpot => 12,
            Cheat::GoToNamedSpot(i) => 13 | u32::from(i) << 8,
            Cheat::SaveNamedSpot => 14,
            Cheat::FreezeClock(on) => 15 | u32::from(on) << 8,
            Cheat::WeatherClear(on) => 16 | u32::from(on) << 8,
            Cheat::NoTraffic(on) => 17 | u32::from(on) << 8,
            Cheat::Invincible(on) => 18 | u32::from(on) << 8,
            Cheat::WeatherType(i) => 19 | u32::from(i) << 8,
            Cheat::CamTurn(h, p) => 20 | ((h.clamp(-180, 180) + 180) as u32) << 8 | ((i16::from(p).clamp(-90, 90) + 90) as u32) << 17,
            Cheat::CamRead => 21,
            Cheat::NoIdleCam(on) => 22 | u32::from(on) << 8,
            Cheat::IdleByte(on) => 23 | u32::from(on) << 8,
        }
    }

    pub fn from_code(code: u32) -> Option<Cheat> {
        match code & 0xff {
            6 => Some(Cheat::SetHour(((code >> 8) % 24) as u8)),
            7 => ((code >> 8) < CHEAT_VEHICLES.len() as u32).then_some(Cheat::SpawnVehicle((code >> 8) as u8)),
            9 if code >> 8 <= 1 => Some(Cheat::GodMode(code >> 8 == 1)),
            10 => Some(Cheat::NativeClock(((code >> 8) % 24) as u8)),
            13 if code >> 8 <= 0xff => Some(Cheat::GoToNamedSpot((code >> 8) as u8)),
            15 if code >> 8 <= 1 => Some(Cheat::FreezeClock(code >> 8 == 1)),
            16 if code >> 8 <= 1 => Some(Cheat::WeatherClear(code >> 8 == 1)),
            17 if code >> 8 <= 1 => Some(Cheat::NoTraffic(code >> 8 == 1)),
            18 if code >> 8 <= 1 => Some(Cheat::Invincible(code >> 8 == 1)),
            19 if code >> 8 <= 0xff => Some(Cheat::WeatherType((code >> 8) as u8)),
            22 if code >> 8 <= 1 => Some(Cheat::NoIdleCam(code >> 8 == 1)),
            23 if code >> 8 <= 1 => Some(Cheat::IdleByte(code >> 8 == 1)),
            20 if (code >> 8 & 0x1ff) <= 360 && code >> 17 <= 180 => {
                Some(Cheat::CamTurn((code >> 8 & 0x1ff) as i16 - 180, ((code >> 17) as i16 - 90) as i8))
            }
            kind if code >> 8 == 0 => Cheat::ALL.get(kind as usize).copied().filter(|c| !c.has_value()),
            _ => None,
        }
    }

    /// The cheat without its value (what availability and outcomes are
    /// kept by).
    pub fn kind(self) -> Cheat {
        match self {
            Cheat::SetHour(_) => Cheat::SetHour(0),
            Cheat::SpawnVehicle(_) => Cheat::SpawnVehicle(0),
            Cheat::GodMode(_) => Cheat::GodMode(false),
            Cheat::NativeClock(_) => Cheat::NativeClock(0),
            Cheat::GoToNamedSpot(_) => Cheat::GoToNamedSpot(0),
            Cheat::FreezeClock(_) => Cheat::FreezeClock(false),
            Cheat::WeatherClear(_) => Cheat::WeatherClear(false),
            Cheat::NoTraffic(_) => Cheat::NoTraffic(false),
            Cheat::Invincible(_) => Cheat::Invincible(false),
            Cheat::WeatherType(_) => Cheat::WeatherType(0),
            Cheat::CamTurn(..) => Cheat::CamTurn(0, 0),
            Cheat::NoIdleCam(_) => Cheat::NoIdleCam(false),
            Cheat::IdleByte(_) => Cheat::IdleByte(false),
            c => c,
        }
    }

    /// Whether the cheat carries a value (its code has bits above the kind).
    fn has_value(self) -> bool {
        matches!(
            self,
            Cheat::SetHour(_)
                | Cheat::SpawnVehicle(_)
                | Cheat::GodMode(_)
                | Cheat::NativeClock(_)
                | Cheat::GoToNamedSpot(_)
                | Cheat::FreezeClock(_)
                | Cheat::WeatherClear(_)
                | Cheat::NoTraffic(_)
                | Cheat::Invincible(_)
                | Cheat::WeatherType(_)
                | Cheat::CamTurn(..)
                | Cheat::NoIdleCam(_)
                | Cheat::IdleByte(_)
        )
    }

    /// What the menu calls it.
    pub fn label(self) -> &'static str {
        match self {
            Cheat::Heal => "Heal",
            Cheat::ClearWanted => "Clear wanted level",
            Cheat::WantedUp => "Wanted level +1",
            Cheat::WantedDown => "Wanted level −1",
            Cheat::RepairVehicle => "Repair vehicle",
            Cheat::NextWeather => "Next weather",
            Cheat::SetHour(_) => "Time of day",
            Cheat::SpawnVehicle(_) => "Spawn a cheat vehicle",
            Cheat::AddCash => "Add cash",
            Cheat::GodMode(_) => "God mode",
            Cheat::NativeClock(_) => "Clock by script native",
            Cheat::SaveSpot => "Save spot",
            Cheat::GoToSpot => "Teleport to saved spot",
            Cheat::GoToNamedSpot(_) => "Go to bench spot",
            Cheat::SaveNamedSpot => "Save bench spot",
            Cheat::FreezeClock(_) => "Freeze clock",
            Cheat::WeatherClear(_) => "Hold clear weather",
            Cheat::NoTraffic(_) => "No traffic or pedestrians",
            Cheat::Invincible(_) => "Invincible, never wanted",
            Cheat::WeatherType(_) => "Weather type",
            Cheat::CamTurn(..) => "Camera heading and pitch",
            Cheat::CamRead => "Camera rotation",
            Cheat::NoIdleCam(_) => "No idle camera",
            Cheat::IdleByte(_) => "Idle byte (experimental)",
        }
    }

    /// Whether the cheat is one the HLE side keeps on from frame to frame
    /// (on or off, [`held`]).
    pub fn is_hold(self) -> bool {
        matches!(
            self,
            Cheat::FreezeClock(_) | Cheat::WeatherClear(_) | Cheat::NoTraffic(_) | Cheat::Invincible(_) | Cheat::NoIdleCam(_) | Cheat::IdleByte(_)
        )
    }
}

/// The cheat a line of text names (the local control channel's words):
/// `go-spot <n>` (the n-th spot of the bench's file, from 0, or a spot's
/// name), `save-spot`, `freeze-clock on|off`, `weather-clear on|off`,
/// `no-traffic on|off`, `invincible on|off`, `no-idle-cam on|off`,
/// `idle-byte on|off` (experimental), `weather <name|index>` (a
/// weather type of [`WEATHER_NAMES`], held; `weather off` lets it go),
/// `cam <heading> <pitch>` (degrees; the gameplay camera asked there, its
/// rotation logged), `cam` (the rotation logged), `clock <hour>` (the native
/// clock), `save-spot-legacy` and `go-spot-legacy` (the spot kept in
/// memory). Case and extra spaces do not matter.
pub fn cheat_from_name(text: &str) -> Option<Cheat> {
    let words: Vec<String> = text.split_whitespace().map(str::to_ascii_lowercase).collect();
    let on = |w: &str| match w {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["go-spot", n] => match n.parse::<u8>() {
            Ok(i) => Some(Cheat::GoToNamedSpot(i)),
            Err(_) => spot_index(&read_bench_spots(), text.split_whitespace().nth(1)?).map(Cheat::GoToNamedSpot),
        },
        ["save-spot"] => Some(Cheat::SaveNamedSpot),
        ["freeze-clock", v] => on(v).map(Cheat::FreezeClock),
        ["weather-clear", v] => on(v).map(Cheat::WeatherClear),
        ["no-traffic", v] => on(v).map(Cheat::NoTraffic),
        ["invincible", v] => on(v).map(Cheat::Invincible),
        ["no-idle-cam", v] => on(v).map(Cheat::NoIdleCam),
        ["idle-byte", v] => on(v).map(Cheat::IdleByte),
        ["clock", h] => h.parse::<u8>().ok().filter(|h| *h < 24).map(Cheat::NativeClock),
        ["weather", "off"] => Some(Cheat::WeatherClear(false)),
        ["cam"] => Some(Cheat::CamRead),
        ["cam", h, p] => {
            let (h, p) = (h.parse::<f32>().ok()?, p.parse::<f32>().ok()?);
            ((-180.0..=180.0).contains(&h) && (-90.0..=90.0).contains(&p)).then(|| Cheat::CamTurn(h.round() as i16, p.round() as i8))
        }
        ["weather", w] => w.parse::<u8>().ok().or_else(|| weather_index(w)).map(Cheat::WeatherType),
        ["save-spot-legacy"] => Some(Cheat::SaveSpot),
        ["go-spot-legacy"] => Some(Cheat::GoToSpot),
        _ => None,
    }
}

/// The game's weather types in its order (1.0.2.1: 168), by the names whose
/// `atStringHash` is each type's hash: the names are the timecycle files'
/// in `common.rpf` (`AM_<kind>[_<season>]`, seasons W, Sp, Su, Au; the first
/// sixteen are older base types). The HLE side checks each hash before it
/// uses a name.
pub const WEATHER_NAMES: [&str; 168] = [
    "HIGHPRESSURE",
    "SUNNY",
    "MISTY",
    "FOG",
    "CLOUDS",
    "OVERCAST",
    "OVERCASTDARK",
    "DRIZZLE",
    "RAIN",
    "THUNDER",
    "THUNDERSTORM",
    "HURRICANE",
    "SHOWER",
    "HAIL",
    "SandStorm",
    "CALIBRATION",
    "AM_OVERCAST_LIGHT",
    "AM_HighPressure",
    "AM_HighPressure_cool",
    "AM_Clear",
    "AM_Clear_cool",
    "AM_Sunny",
    "AM_Misty",
    "AM_PatchyMist",
    "AM_Fog",
    "AM_VeryFoggy",
    "AM_Scattered_Clouds",
    "AM_Clouds",
    "AM_Mixed",
    "AM_Mixed_Heavy",
    "AM_Overcast_Bright",
    "AM_Overcast",
    "AM_Haze",
    "AM_Haze_Cool",
    "AM_VeryHaze",
    "AM_HeavyRain",
    "AM_Rain",
    "AM_Shower",
    "AM_HeavyShowerA",
    "AM_HeavyShowerB",
    "AM_Drizzle",
    "AM_Thunder",
    "AM_Thunder_Lightning",
    "AM_Thunder_Storm",
    "AM_Tropical_Storm",
    "AM_Hurricane",
    "AM_Convection",
    "AM_Seafog",
    "AM_HighPressure_W",
    "AM_HighPressure_coolN_W",
    "AM_Clear_W",
    "AM_Clear_coolN_W",
    "AM_Sunny_W",
    "AM_Mixed_W",
    "AM_Misty_W",
    "AM_PatchyMist_W",
    "AM_Fog_W",
    "AM_VeryFoggy_W",
    "AM_Overcast_Bright_W",
    "AM_Scattered_Clouds_W",
    "AM_Drizzle_W",
    "AM_Shower_W",
    "AM_Convection_W",
    "AM_Seafog_W",
    "AM_HighPressure_Sp",
    "AM_HighPressure_CoolN_Sp",
    "AM_Clear_Sp",
    "AM_Sunny_Sp",
    "AM_Scattered_Clouds_Sp",
    "AM_Mixed_Sp",
    "AM_Overcast_Bright_Sp",
    "AM_Clouds_Sp",
    "AM_Drizzle_Sp",
    "AM_Rain_Sp",
    "AM_HeavyRain_Sp",
    "AM_Shower_Sp",
    "AM_Shower_Clear_Sp",
    "AM_Shower_Mixed_Sp",
    "AM_Shower_MixedH_Sp",
    "AM_Shower_Thin_Sp",
    "AM_Shower_Thick_Sp",
    "AM_Convection_Sp",
    "AM_Misty_Sp",
    "AM_PatchyMist_Sp",
    "AM_Fog_Sp",
    "AM_VeryFoggy_Sp",
    "AM_Seafog_Sp",
    "AM_HighPressure_Su",
    "AM_Clear_Su",
    "AM_Sunny_Su",
    "AM_Clear_Cool_Su",
    "AM_Scattered_Clouds_Su",
    "AM_Scattered_Cool_Clouds_Su",
    "AM_Clouds_Su",
    "AM_Haze_Su",
    "AM_Haze_Cool_Su",
    "AM_VeryHaze_Su",
    "AM_Mixed_Su",
    "AM_Mixed_Cool_Su",
    "AM_Mixed_Heavy_Su",
    "AM_Overcast_Bright_Su",
    "AM_Overcast_Bright_Cool_Su",
    "AM_Overcast_Su",
    "AM_Rain_Su",
    "AM_HeavyRain_Su",
    "AM_Shower_Su",
    "AM_Shower_Clear_Su",
    "AM_Shower_Mixed_Su",
    "AM_Shower_MixedH_Su",
    "AM_Shower_Thin_Su",
    "AM_Shower_Thick_Su",
    "AM_HeavyShowerA_Su",
    "AM_HeavyShowerB_Su",
    "AM_Drizzle_Su",
    "AM_Thunder_Su",
    "AM_Thunder_Thick_Su",
    "AM_Thunder_Lightning_Su",
    "AM_Thunder_Storm_Su",
    "AM_Tropical_Storm_Su",
    "AM_Convection_Su",
    "AM_HighPressure_Au",
    "AM_Clear_Au",
    "AM_Clear_Cool_Au",
    "AM_Sunny_Au",
    "AM_Scattered_Clouds_Au",
    "AM_Scattered_Clouds_Cool_Au",
    "AM_Clouds_Au",
    "AM_Mixed_Au",
    "AM_Mixed_Heavy_Au",
    "AM_Haze_Au",
    "AM_Overcast_Bright_Au",
    "AM_Overcast_Au",
    "AM_Rain_Au",
    "AM_HeavyRain_Au",
    "AM_Shower_Au",
    "AM_Shower_Clear_Au",
    "AM_Shower_Mixed_Au",
    "AM_Shower_MixedH_Au",
    "AM_Shower_Thin_Au",
    "AM_Shower_Thick_Au",
    "AM_HeavyShowerA_Au",
    "AM_HeavyShowerB_Au",
    "AM_Drizzle_Au",
    "AM_Thunder_Au",
    "AM_Thunder_Thick_Au",
    "AM_Thunder_Lightning_Au",
    "AM_Thunder_Storm_Au",
    "AM_Tropical_Storm_Au",
    "AM_Hurricane_Au",
    "AM_Misty_Au",
    "AM_PatchyMist_Au",
    "AM_Fog_Au",
    "AM_VeryFoggy_Au",
    "AM_Convection_Au",
    "AM_Seafog_Au",
    "AM_MISSION_StealSafe",
    "AM_MISSION_Confront",
    "AM_MISSION_Escort",
    "AM_MISSION_EscortMB",
    "AM_MISSION_Wheelchair",
    "AM_MISSION_LaunchParty",
    "AM_MISSION_Penthouse",
    "AM_MISSION_Confront02",
    "AM_MISSION_Confront03",
    "AM_MISSION_Kidnap",
    "AM_MISSION_KeysCookout",
    "AM_MISSION_AirportFinale",
    "AM_MISSION_TakenDeal",
];

/// The index of the weather type named `name` (case aside).
pub fn weather_index(name: &str) -> Option<u8> {
    WEATHER_NAMES.iter().position(|n| n.eq_ignore_ascii_case(name)).and_then(|i| u8::try_from(i).ok())
}

/// The index of the spot named `name` (case aside) among `spots`, if it is
/// one of the first 256.
fn spot_index(spots: &[BenchSpot], name: &str) -> Option<u8> {
    spots.iter().position(|s| s.name.eq_ignore_ascii_case(name)).and_then(|i| u8::try_from(i).ok())
}

/// A spot of the bench: a name (no spaces), where (x, y, z) and the
/// heading (the game's: radians, as `GET_ENTITY_HEADING` gives it).
#[derive(Clone, Debug, PartialEq)]
pub struct BenchSpot {
    pub name: String,
    pub at: [f32; 3],
    pub heading: f32,
}

/// The bench's spots file: `%LOCALAPPDATA%\revictory\bench-spots.txt`, one
/// spot a line, `name x y z heading`; `#` starts a comment line. The user
/// may edit it; Save bench spot adds a line at its end.
pub fn bench_spots_path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("revictory").join("bench-spots.txt"))
}

/// The spots of a spots file's text, in its order: lines that are not
/// `name x y z heading` (five words, the four numbers finite) are left
/// out.
pub fn parse_bench_spots(text: &str) -> Vec<BenchSpot> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let words: Vec<&str> = line.split_whitespace().collect();
            let [name, x, y, z, heading] = words[..] else { return None };
            let n = |w: &str| w.parse::<f32>().ok().filter(|v| v.is_finite());
            Some(BenchSpot { name: name.to_owned(), at: [n(x)?, n(y)?, n(z)?], heading: n(heading)? })
        })
        .collect()
}

/// A spot as its line in the file (no line end).
pub fn format_bench_spot(spot: &BenchSpot) -> String {
    format!("{} {:.3} {:.3} {:.3} {:.4}", spot.name, spot.at[0], spot.at[1], spot.at[2], spot.heading)
}

/// The first of `spot1`, `spot2`, ... that no spot is named.
pub fn next_spot_name(spots: &[BenchSpot]) -> String {
    (1u32..).map(|i| format!("spot{i}")).find(|name| !spots.iter().any(|s| s.name.eq_ignore_ascii_case(name))).unwrap_or_default()
}

/// The text with `spot` added as its last line, in the text's own line
/// ends (CRLF when it has them).
pub fn add_bench_spot(text: &str, spot: &BenchSpot) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = text.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(end);
    }
    out.push_str(&format_bench_spot(spot));
    out.push_str(end);
    out
}

/// The spots in the file now (none when it is missing or unreadable).
pub fn read_bench_spots() -> Vec<BenchSpot> {
    bench_spots_path().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Vec::new, |t| parse_bench_spots(&t))
}

/// Adds `spot` at the end of the file (made, with its folder, when
/// missing), the user's lines kept as they are; where the file is.
pub fn save_bench_spot(spot: &BenchSpot) -> Result<std::path::PathBuf, String> {
    let path = bench_spots_path().ok_or("LOCALAPPDATA is not set")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "# Bench spots: name x y z heading (radians), one a line.\n".to_owned(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    std::fs::write(&path, add_bench_spot(&text, spot)).map_err(|e| format!("{}: {e}", path.display()))?;
    *BENCH_SPOTS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    Ok(path)
}

/// The file's spots as last read, and when (the menu reads it at most
/// once a second).
static BENCH_SPOTS: Mutex<Option<(Instant, Vec<BenchSpot>)>> = Mutex::new(None);

/// The spots of the file for the menu (read again at most once a second).
pub fn bench_spots() -> Vec<BenchSpot> {
    let mut cached = BENCH_SPOTS.lock().unwrap_or_else(|e| e.into_inner());
    match cached.as_ref() {
        Some((at, spots)) if at.elapsed().as_secs_f32() < 1.0 => spots.clone(),
        _ => {
            let spots = read_bench_spots();
            *cached = Some((Instant::now(), spots.clone()));
            spots
        }
    }
}

/// Which holds are on ([`Cheat::is_hold`]), one bit each by the kind.
static HELD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// A hold is on or off now (the HLE side made it so).
pub fn set_held(cheat: Cheat, on: bool) {
    let bit = 1u32 << (cheat.kind().code() & 31);
    if on {
        HELD.fetch_or(bit, Relaxed);
    } else {
        HELD.fetch_and(!bit, Relaxed);
    }
}

/// Whether a hold is on.
pub fn held(cheat: Cheat) -> bool {
    HELD.load(Relaxed) & 1u32 << (cheat.kind().code() & 31) != 0
}


/// What the HLE side said of each cheat (whether the game's functions are
/// the ones expected), and what came of the ones asked for.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cheats {
    /// `None`: not checked yet.
    pub(crate) each: Option<Vec<(Cheat, Result<(), String>)>>,
    /// The last outcome of each cheat asked for, and when.
    pub(crate) done: Vec<(Cheat, Outcome, String, Instant)>,
}

static CHEATS: Mutex<Cheats> = Mutex::new(Cheats { each: None, done: Vec::new() });
/// The cheats asked for and not taken yet, oldest first, with when.
static CHEAT_QUEUE: Mutex<std::collections::VecDeque<(Cheat, Instant)>> = Mutex::new(std::collections::VecDeque::new());
static CHEAT_PENDING: AtomicBool = AtomicBool::new(false);
/// A function of the HLE side's that may take waiting cheats on the title's
/// thread ([`title_thread_point`]).
static CHEAT_THREAD_POINT: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();
/// Whether the HLE side wants [`title_thread_point`] even with no cheat
/// waiting (god mode refills the health on the game's update while on).
static CHEAT_TICKING: AtomicBool = AtomicBool::new(false);
/// Whether god mode is on, as the HLE side last made it (what the menu's
/// button shows).
static GOD_MODE: AtomicBool = AtomicBool::new(false);
/// At most this many cheats wait (more clicks while the game is busy are
/// refused, not stacked).
const CHEAT_QUEUE_MAX: usize = 4;

/// Sets what [`title_thread_point`] runs while a cheat waits.
pub fn set_cheat_thread_point(f: fn()) {
    let _ = CHEAT_THREAD_POINT.set(f);
}

/// Whether [`title_thread_point`] calls the HLE side's function on every
/// call of the title's, not only while a cheat waits.
pub fn set_cheat_ticking(on: bool) {
    CHEAT_TICKING.store(on, Relaxed);
}

/// God mode is on or off now (the HLE side made it so).
pub fn set_god_mode(on: bool) {
    GOD_MODE.store(on, Relaxed);
}

/// Whether god mode is on.
pub fn god_mode() -> bool {
    GOD_MODE.load(Relaxed)
}

/// Whether the Cheats tab is on (`VICTORY_CHEATS`, else the menu's saved
/// choice; off by default).
pub fn cheats_enabled() -> bool {
    crate::live::CHEATS.get()
}

/// Whether each cheat can be made (`Err`: why not, shown in the menu).
pub fn publish_cheats(each: Vec<(Cheat, Result<(), String>)>) {
    CHEATS.lock().unwrap_or_else(|e| e.into_inner()).each = Some(each);
}

pub(crate) fn cheats() -> Cheats {
    CHEATS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What the menu was told of `cheat` last.
pub fn last_cheat_outcome(cheat: Cheat) -> Option<(Outcome, String)> {
    cheats().done.iter().find(|d| d.0.kind() == cheat.kind()).map(|d| (d.1, d.2.clone()))
}

/// What came of a cheat asked for, for the menu (and the log, by the
/// caller).
pub fn cheat_outcome(cheat: Cheat, outcome: Outcome, text: String) {
    let mut cheats = CHEATS.lock().unwrap_or_else(|e| e.into_inner());
    cheats.done.retain(|d| d.0.kind() != cheat.kind());
    cheats.done.push((cheat, outcome, text, Instant::now()));
}

/// The menu (a click) or the local control channel asks for `cheat`.
/// Refused when the tab is off, when the HLE side said it cannot be made,
/// or when too many wait.
pub fn request_cheat(cheat: Cheat) {
    let refused = |why: &str| cheat_outcome(cheat, Outcome::Refused, why.to_owned());
    if !cheats_enabled() {
        return refused("Cheats are off (Switches, Overlay, Cheats tab).");
    }
    match cheats().each.as_ref().and_then(|each| each.iter().find(|e| e.0 == cheat.kind()).map(|e| e.1.clone())) {
        Some(Ok(())) => {}
        Some(Err(why)) => return refused(&why),
        None => return refused("Not checked yet: the game's code is compared once it is loaded."),
    }
    let mut queue = CHEAT_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    // A second click on the same kind replaces the value (another hour).
    if let Some(waiting) = queue.iter_mut().find(|q| q.0.kind() == cheat.kind()) {
        waiting.0 = cheat;
        return;
    }
    if queue.len() >= CHEAT_QUEUE_MAX {
        drop(queue);
        return refused("The game has not taken the last ones yet; try again in a moment.");
    }
    queue.push_back((cheat, Instant::now()));
    CHEAT_PENDING.store(true, Relaxed);
    drop(queue);
    tracing::info!(cheat = cheat.label(), "menu: cheat asked for (made by the game's own functions on its update)");
    cheat_outcome(cheat, Outcome::Waiting, "Asked; waiting for one of the game's threads.".to_owned());
}

/// Whether a cheat waits (one load: the title's threads ask often).
#[inline]
pub fn cheats_pending() -> bool {
    CHEAT_PENDING.load(Relaxed)
}

/// Whether the HLE side wants a call on one of the title's threads: a
/// cheat waits, or god mode is on (two atomic loads: the title's
/// task-queue hook asks on every call).
#[inline]
pub fn cheat_wants_thread() -> bool {
    CHEAT_PENDING.load(Relaxed) || CHEAT_TICKING.load(Relaxed)
}

/// How long the oldest waiting cheat has waited.
pub fn cheat_request_age() -> Option<std::time::Duration> {
    CHEAT_QUEUE.lock().unwrap_or_else(|e| e.into_inner()).front().map(|q| q.1.elapsed())
}

/// The oldest cheat asked for, once.
pub fn take_cheat_request() -> Option<Cheat> {
    let mut queue = CHEAT_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let taken = queue.pop_front().map(|q| q.0);
    if queue.is_empty() {
        CHEAT_PENDING.store(false, Relaxed);
    }
    taken
}

/// The cheats that wait, each said refused with `why` (the tab was turned
/// off before the game took them).
pub fn drop_cheat_requests(why: &str) {
    while let Some(cheat) = take_cheat_request() {
        cheat_outcome(cheat, Outcome::Refused, why.to_owned());
    }
}

pub(crate) fn title_settings() -> Option<TitleSettings> {
    TITLE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The menu asks for these levels (name, value); a request not taken yet
/// is replaced.
pub fn request_title_settings(changes: Vec<(&'static str, u32)>) {
    tracing::info!(?changes, "menu: the title's quality levels asked for (applied by the title's next settings update)");
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(changes);
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    PENDING.store(true, Relaxed);
    title_settings_outcome(Outcome::Waiting, "Asked; waiting for the game's settings update to take it.".to_owned());
}

/// The menu's "Force apply": the waiting change may be made at the next
/// call of the title's into our layer on any of its threads (its frame
/// wait, its input reading), not only on the thread its settings update
/// last ran on. In the game that update runs while loading only, and that
/// thread never calls into ours afterwards: a change waited for ever.
static FORCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The menu forces the waiting change ([`FORCE`]).
pub(crate) fn force_title_settings() {
    if PENDING.load(Relaxed) {
        tracing::info!("menu: the waiting change of the title's quality levels is forced (made at the title's next call into ours, on its frame or input thread)");
        FORCE.store(true, Relaxed);
        title_settings_outcome(Outcome::Waiting, "Forced; making it at the game's next frame.".to_owned());
    }
}

/// Whether the waiting change is forced ([`FORCE`]).
pub fn title_settings_forced() -> bool {
    FORCE.load(Relaxed)
}

/// Whether a change waits (one load: the title's settings update asks
/// every frame).
#[inline]
pub fn title_settings_pending() -> bool {
    PENDING.load(Relaxed)
}

/// The change asked for, once.
pub fn take_title_settings_request() -> Option<Vec<(&'static str, u32)>> {
    if !PENDING.swap(false, Relaxed) {
        return None;
    }
    FORCE.store(false, Relaxed);
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = None;
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_is_replaced() {
        publish("test section", vec![("a".into(), "1".into())]);
        publish("test section", vec![("b".into(), "2".into())]);
        let all = sections();
        let found: Vec<_> = all.iter().filter(|s| s.0 == "test section").collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].2, vec![("b".to_string(), "2".to_string())]);
    }

    #[test]
    fn a_request_is_taken_once() {
        request_title_settings(vec![("localShadowQuality", 2)]);
        request_title_settings(vec![("localShadowQuality", 3)]);
        assert!(title_settings_pending());
        assert_eq!(take_title_settings_request(), Some(vec![("localShadowQuality", 3)]));
        assert_eq!(take_title_settings_request(), None);
        // (One test: the request is shared.) Forcing needs a waiting
        // change, and taking it ends the force.
        force_title_settings();
        assert!(!title_settings_forced());
        request_title_settings(vec![("hairQuality", 1)]);
        force_title_settings();
        assert!(title_settings_forced());
        assert_eq!(take_title_settings_request(), Some(vec![("hairQuality", 1)]));
        assert!(!title_settings_forced());
    }

    /// The spots file: five words a line, comments and bad lines left out;
    /// a spot added keeps the text's line ends and ends with one.
    #[test]
    fn the_bench_spots_file_is_read_and_added_to() {
        let text = "# bench\r\nspot1 10.5 -20 30.25 1.5708\r\n\r\n  bridge  1 2 3 -0.5  \r\nbad 1 2 3\r\nnan 1 2 NaN 0\r\nmore 1 2 3 4 5\r\nword 1 x 3 0\r\n";
        let spots = parse_bench_spots(text);
        assert_eq!(
            spots,
            vec![
                BenchSpot { name: "spot1".into(), at: [10.5, -20.0, 30.25], heading: 1.5708 },
                BenchSpot { name: "bridge".into(), at: [1.0, 2.0, 3.0], heading: -0.5 },
            ]
        );
        assert_eq!(next_spot_name(&spots), "spot2");
        assert_eq!(next_spot_name(&[]), "spot1");
        assert_eq!(spot_index(&spots, "BRIDGE"), Some(1));
        assert_eq!(spot_index(&spots, "none"), None);
        let spot = BenchSpot { name: "spot2".into(), at: [-1.25, 2.0, 300.5], heading: 3.0 };
        assert_eq!(format_bench_spot(&spot), "spot2 -1.250 2.000 300.500 3.0000");
        let added = add_bench_spot(text, &spot);
        assert_eq!(added, format!("{text}spot2 -1.250 2.000 300.500 3.0000\r\n"));
        assert_eq!(parse_bench_spots(&added).last(), Some(&spot));
        assert_eq!(add_bench_spot("a 1 2 3 4", &spot), "a 1 2 3 4\nspot2 -1.250 2.000 300.500 3.0000\n");
        assert_eq!(add_bench_spot("", &spot), "spot2 -1.250 2.000 300.500 3.0000\n");
        assert_eq!(parse_bench_spots(&add_bench_spot("a 1 2 3 4", &spot)).len(), 2);
    }

    /// The control channel's words.
    #[test]
    fn a_cheat_is_named() {
        assert_eq!(cheat_from_name("go-spot 3"), Some(Cheat::GoToNamedSpot(3)));
        assert_eq!(cheat_from_name("  GO-SPOT   0 "), Some(Cheat::GoToNamedSpot(0)));
        assert_eq!(cheat_from_name("go-spot 256"), None);
        assert_eq!(cheat_from_name("go-spot"), None);
        assert_eq!(cheat_from_name("save-spot"), Some(Cheat::SaveNamedSpot));
        assert_eq!(cheat_from_name("freeze-clock on"), Some(Cheat::FreezeClock(true)));
        assert_eq!(cheat_from_name("freeze-clock off"), Some(Cheat::FreezeClock(false)));
        assert_eq!(cheat_from_name("freeze-clock"), None);
        assert_eq!(cheat_from_name("freeze-clock maybe"), None);
        assert_eq!(cheat_from_name("weather-clear ON"), Some(Cheat::WeatherClear(true)));
        assert_eq!(cheat_from_name("no-traffic on"), Some(Cheat::NoTraffic(true)));
        assert_eq!(cheat_from_name("invincible off"), Some(Cheat::Invincible(false)));
        assert_eq!(cheat_from_name("clock 19"), Some(Cheat::NativeClock(19)));
        assert_eq!(cheat_from_name("clock 24"), None);
        assert_eq!(cheat_from_name("save-spot-legacy"), Some(Cheat::SaveSpot));
        assert_eq!(cheat_from_name("go-spot-legacy"), Some(Cheat::GoToSpot));
        assert_eq!(cheat_from_name("heal"), None);
        assert_eq!(cheat_from_name(""), None);
        assert_eq!(cheat_from_name("save-spot now"), None);
        assert_eq!(cheat_from_name("weather 52"), Some(Cheat::WeatherType(52)));
        assert_eq!(cheat_from_name("weather am_sunny_w"), Some(Cheat::WeatherType(52)));
        assert_eq!(cheat_from_name("weather AM_HighPressure_W"), Some(Cheat::WeatherType(48)));
        assert_eq!(cheat_from_name("weather SUNNY"), Some(Cheat::WeatherType(1)));
        assert_eq!(cheat_from_name("weather off"), Some(Cheat::WeatherClear(false)));
        assert_eq!(cheat_from_name("weather nosuch"), None);
        assert_eq!(cheat_from_name("weather 300"), None);
        assert_eq!(cheat_from_name("cam 0 0"), Some(Cheat::CamTurn(0, 0)));
        assert_eq!(cheat_from_name("cam -157.4 -10"), Some(Cheat::CamTurn(-157, -10)));
        assert_eq!(cheat_from_name("cam 181 0"), None);
        assert_eq!(cheat_from_name("cam 0 91"), None);
        assert_eq!(cheat_from_name("cam"), Some(Cheat::CamRead));
        assert_eq!(cheat_from_name("no-idle-cam on"), Some(Cheat::NoIdleCam(true)));
        assert_eq!(cheat_from_name("idle-byte off"), Some(Cheat::IdleByte(false)));
        assert_eq!(WEATHER_NAMES.len(), 168);
        assert_eq!(weather_index("am_misty_w"), Some(54));
    }

    /// The new kinds through the queue's codes, and the holds' state.
    #[test]
    fn the_bench_cheats_have_codes() {
        for c in [
            Cheat::GoToNamedSpot(0),
            Cheat::GoToNamedSpot(255),
            Cheat::SaveNamedSpot,
            Cheat::FreezeClock(true),
            Cheat::WeatherClear(true),
            Cheat::NoTraffic(false),
            Cheat::Invincible(true),
            Cheat::WeatherType(167),
            Cheat::CamTurn(-180, -90),
            Cheat::CamTurn(180, 90),
            Cheat::CamTurn(12, -5),
            Cheat::CamRead,
            Cheat::NoIdleCam(true),
            Cheat::IdleByte(true),
        ] {
            assert_eq!(Cheat::from_code(c.code()), Some(c));
        }
        assert_eq!(Cheat::GoToNamedSpot(9).kind(), Cheat::GoToNamedSpot(0));
        assert_eq!(Cheat::NoTraffic(true).kind(), Cheat::NoTraffic(false));
        assert_eq!(Cheat::from_code(0x20f), None);
        assert_eq!(Cheat::from_code(0x10e), None);
        assert!(Cheat::FreezeClock(true).is_hold() && !Cheat::SaveNamedSpot.is_hold());
        assert!(!held(Cheat::WeatherClear(false)));
        set_held(Cheat::WeatherClear(true), true);
        assert!(held(Cheat::WeatherClear(false)));
        assert!(!held(Cheat::NoTraffic(false)));
        set_held(Cheat::WeatherClear(false), false);
        assert!(!held(Cheat::WeatherClear(true)));
    }

    use super::last_cheat_outcome as last_outcome;

    /// (One test: the queue is shared.) A click is refused while the tab is
    /// off, before the HLE side checked the game's code, and for a cheat it
    /// said cannot be made; otherwise it waits once (a second click on the
    /// same is not stacked) and is taken once, oldest first; at most
    /// `CHEAT_QUEUE_MAX` wait; turning the tab off refuses what waits.
    #[test]
    fn a_cheat_is_asked_for_once_and_only_when_it_can_be() {
        for (i, c) in Cheat::ALL.iter().enumerate() {
            assert_eq!(Cheat::from_code(c.code()), Some(*c));
            assert_eq!(c.code() as usize & 0xff, i);
        }
        assert_eq!(Cheat::from_code(99), None);
        assert_eq!(Cheat::from_code(Cheat::SetHour(20).code()), Some(Cheat::SetHour(20)));
        assert_eq!(Cheat::from_code(Cheat::SetHour(25).code()), Some(Cheat::SetHour(1)));
        assert_eq!(Cheat::from_code(0x105), None);
        assert_eq!(Cheat::SetHour(7).kind(), Cheat::SetHour(0));
        assert_eq!(Cheat::from_code(Cheat::SpawnVehicle(7).code()), Some(Cheat::SpawnVehicle(7)));
        assert_eq!(Cheat::from_code(Cheat::SpawnVehicle(8).code()), None);
        assert_eq!(Cheat::from_code(Cheat::GodMode(true).code()), Some(Cheat::GodMode(true)));
        assert_eq!(Cheat::from_code(0x209), None);
        assert_eq!(Cheat::from_code(0x108), None);
        assert_eq!(Cheat::SpawnVehicle(3).kind(), Cheat::SpawnVehicle(0));
        assert_eq!(Cheat::GodMode(true).kind(), Cheat::GodMode(false));
        assert_eq!(Cheat::from_code(Cheat::NativeClock(19).code()), Some(Cheat::NativeClock(19)));
        assert_eq!(Cheat::NativeClock(19).kind(), Cheat::NativeClock(0));
        assert_eq!(Cheat::from_code(0x10b), None);

        crate::live::CHEATS.store(false);
        request_cheat(Cheat::Heal);
        assert!(!cheats_pending());
        assert_eq!(last_outcome(Cheat::Heal).unwrap().0, Outcome::Refused);

        crate::live::CHEATS.store(true);
        request_cheat(Cheat::Heal);
        assert!(!cheats_pending());
        assert!(last_outcome(Cheat::Heal).unwrap().1.starts_with("Not checked yet"));

        let mut each: Vec<_> = Cheat::ALL.iter().map(|c| (*c, Ok(()))).collect();
        each[Cheat::NextWeather.code() as usize].1 = Err("Not available: another build.".to_owned());
        publish_cheats(each);
        request_cheat(Cheat::NextWeather);
        assert!(!cheats_pending());
        assert_eq!(last_outcome(Cheat::NextWeather), Some((Outcome::Refused, "Not available: another build.".to_owned())));

        request_cheat(Cheat::ClearWanted);
        request_cheat(Cheat::Heal);
        request_cheat(Cheat::ClearWanted);
        assert!(cheats_pending());
        assert!(cheat_request_age().is_some());
        assert_eq!(last_outcome(Cheat::Heal).unwrap().0, Outcome::Waiting);
        assert_eq!(take_cheat_request(), Some(Cheat::ClearWanted));
        assert!(cheats_pending());
        assert_eq!(take_cheat_request(), Some(Cheat::Heal));
        assert!(!cheats_pending());
        assert_eq!(take_cheat_request(), None);

        // Another hour before the game took the first: the later one.
        request_cheat(Cheat::SetHour(8));
        request_cheat(Cheat::SetHour(21));
        assert_eq!(last_outcome(Cheat::SetHour(0)).unwrap().0, Outcome::Waiting);
        assert_eq!(take_cheat_request(), Some(Cheat::SetHour(21)));
        assert_eq!(take_cheat_request(), None);

        for c in [Cheat::Heal, Cheat::ClearWanted, Cheat::WantedUp, Cheat::WantedDown, Cheat::RepairVehicle] {
            request_cheat(c);
        }
        assert_eq!(last_outcome(Cheat::RepairVehicle).unwrap().0, Outcome::Refused);
        crate::live::CHEATS.store(false);
        drop_cheat_requests("Cheats were turned off.");
        assert!(!cheats_pending());
        assert_eq!(last_outcome(Cheat::WantedDown), Some((Outcome::Refused, "Cheats were turned off.".to_owned())));
    }
}
