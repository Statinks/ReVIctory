//! The overlay menu's Cheats tab (`VICTORY_CHEATS`, off by default;
//! `victory_gpu::overlay::feed`): story-mode cheats made by the game's own
//! functions, on the game's own update, only when the user clicks.
//!
//! The game ships a code-side cheat table that its release build can no
//! longer reach (`+0x3013500` compares typed codes against an empty list;
//! the effects at `+0x63b6d10` are intact): the heal at `+0x30119e0`, the
//! wanted level up/down at `+0x3011bd0`/`+0x3011c10`, the weather at
//! `+0x3011cb0`, vehicles at `+0x3011ce0..`. Its entry hands the chosen cheat
//! to the game's task queue 4 (`+0x2e5b80` with a closure), which runs it
//! later on the game's update; so do we. The cheats' wrappers are not called
//! (they post a feed text that is in no text database, and mark a "cheat
//! used" state): we call the game functions inside them.
//!
//! | cheat | the game's function (image offsets) |
//! |---|---|
//! | Heal | `+0x2b83c90(ped)`: the health component's refill (its regeneration `+0x8fbb50` and respawn `+0x2816b80` call it), unless `+0x4e3fa30(id)` says no (the cheat's own guard). Read back: the component (`+0x1a596c0(ped, 0)`) +0x40 (health) and +0x38 (most) |
//! | Clear wanted | `+0x2367480(ped, 0, 1, 1, 1)`: set wanted level, which with 0 runs the clear `+0x2367780` |
//! | Wanted +1 / -1 | `+0x2367300(ped)` / `+0x2367cb0(ped)`. Read back: `+0x4f68b80(id)` +0x5f2c |
//! | Repair vehicle | the heal cheat's vehicle part: `+0x1d1b1c0(vehicle)`, then `+0x3d2e580` on each part of `+0x50572a0(id)` (+0xc4 count, +0xc8 list, 0x14 each) |
//! | Next weather | `+0x23720a0()`. Read back: `+0xab46190` / `+0xab46194` (the weather types blended from and to) |
//! | Time of day | `+0x30139e0(hour, 0, 0)`: the clock moved on to that hour, the date a day on when the hour has passed (what scripts skipping time reach through `+0x3cde620`), then set by `+0x1ab9b20` (also what loading a save calls, `+0x2880d50`). Read back: `+0xab5cdd0` hours, +4 minutes |
//! | Spawn a cheat vehicle | `+0x3011d30(model hash)`: the spawner cheats 7-15 call (their wrappers, compared at load, hold the hashes; 12 is 7's model again). It looks the model up (`+0x0bf810`), has it loaded at once (`+0x3b25440`) and, with more than 4 free slots in the pool `[+0xabbe8c8]` (+0xc minus +0x10), makes the vehicle 10 m in front of the player and 2 m up. Cheats 7 and 10 keep their wrappers' guard (not while `+0x98f78a9` is set or the player's vehicle's kind, +0xfa, is 12-14). Read back: the model index (`+0x0bf810`), the pool's free slots before and after |
//! | Add cash | the game's reward packages (`[+0xabb81f8]`, looked up by `+0x312600`): one whose only output is cash (item 0x7c407083), with no inputs, conditions or requirements, given to the player's inventory (`+0x2ede700`) as `+0x332fdd0` gives a package: `+0x1bdfa40(inventory, &id, &request, &flags)`, the request a `+0x670ed20` one (its transaction, `+0x1ce8d10`, adds the outputs). As many times as reach $100,000, at most 20. Read back: cash in the areas 0x96f2de61 and 0x545aa73a (`+0x2ee6510(inventory id, area)`, what the game's own payments read), the transaction ids (`[+0xab3cd80]`: refused) |
//! | God mode | while on, the heal's refill (`+0x2b83c90`, with its guard) whenever the health is below its most, at most every 250 ms on the game's update. Read back: the health before and after the last refill, how many so far |
//! | Clock by script native | the game's script native `SET_CLOCK_TIME(hour, 0, 0, false)` (`+0x3cd69a0`, [`crate::title_natives`]), the bridge's proof. Read back: the native `GET_CLOCK_HOURS` and the clock `+0xab5cdd0` |
//! | Save spot | the natives `PLAYER_PED_ID` then `GET_ENTITY_COORDS(handle, false)`: the position kept (ours, not the game's) |
//! | Teleport to saved spot | the native `SET_ENTITY_COORDS(handle, spot, false, false, false, false, 0.0)` (`+0x3c13760`), on foot only (no vehicle `[+0xab760c8]`). Read back: `GET_ENTITY_COORDS` before and after, the distance left |
//!
//! The bench scene (fixed, repeatable spots in a held world), with the
//! natives of [`crate::title_natives`]'s second table:
//!
//! | cheat | how |
//! |---|---|
//! | Save bench spot | `GET_ENTITY_COORDS` and `GET_ENTITY_HEADING` of `PLAYER_PED_ID`, added to `%LOCALAPPDATA%\revictory\bench-spots.txt` (`feed::save_bench_spot`) as the next free `spotN` |
//! | Go to bench spot | as Teleport to saved spot, to the file's spot, then `SET_ENTITY_HEADING` to its heading. Read back: the position and the heading |
//! | Freeze clock (hold) | `SET_MILLISECONDS_PER_GAME_MINUTE(2^28)` (the length before kept, set back when off); each frame the game minute and the clock are read, and set again (`SET_CLOCK_TIME`) only if they moved |
//! | Hold clear weather (hold) | the season's clear sky ([`CLEAR_WEATHERS`]: AM_Clear_W in winter, by the types' names in `feed::WEATHER_NAMES`, each checked by its hash), held by the game's own persist (`+0x2371e60(index, 0)`, what `SET_WEATHER_TYPE` reaches; the held type `[+0xab461cc]`), set again whenever it is not that; off: `+0x2370e70` (held type -1) |
//! | Weather type (hold; the pipe's `weather <name\|index>`) | that type, held as above |
//! | No traffic or pedestrians (hold) | `SET_RANDOM_VEHICLE_DENSITY(0)` and `SET_PARKED_VEHICLE_DENSITY(0)` (caps the game does not reset; the ones before put back when off); the eight per-frame densities (`title_natives::FRAME_DENSITIES`, reset to 1 by the game each frame) stored at 0 at every call of the game's task-queue function (many a frame, so before the population reads them whatever the frame's order), and their six natives called each frame; the wanted level's most 0 (`+0x582f080`, back when off); every 250 ms the world's own vehicles and peds within 500 m removed (population kind 1-5 at +0xe8 and no script owner; vehicles with someone not the world's in them, the player's current and last vehicle, and peds the game says may not be deleted are kept; at most 30 vehicles and 10 peds a time: `+0x9ea7e0`, `+0x124d700`, sites the Z-ROX trainer lists for 1.0.2.1, compared here at load) |
//! | Invincible, never wanted (hold) | `SET_ENTITY_PROOFS_ALL(player, true, 6)` when on, again every 2 s or for a new player ped; each frame the wanted level read, cleared (`+0x2367480`, as Clear wanted) when above 0; off: `CLEAR_PED_PROOFS` |
//!
//! The holds start off, last while the game runs, and are made on the
//! game's update: the first call of the game's task-queue function in a
//! game frame (the game timer `[+0xabbef40]` moved; [`queue_point`]) on a
//! thread with the queues hands one closure to task queue 4 while any is on;
//! one read and an atomic load otherwise. Turning the tab off lets them go.
//! (Until 2026-12-01 they hung on the settings update, which runs only
//! while the game loads: they were set once and never again.) Every 10 s,
//! the tab on, the log says how many vehicles and peds are in the world:
//! the pools' taken slots.
//!
//! The player's ped is `[+0xab56e38]` (what every cheat acts on), the player's
//! vehicle `[+0xab760c8]`; an entity's id is at +0x9c. Every function and
//! the instructions that name these globals are compared at load, as the
//! loader left them (its TLS pass turns each `mov r64, gs:[0x58]` into a
//! call to a thunk, `victory_loader::same_code`): a cheat whose bytes
//! differ (another build) is not offered, the tab says which function and
//! the log the first offset that differs. The title's thread-local block
//! is read as the redirected code reads it, `TLS array[loader's index]`.
//! A click is handed to the game only on a thread of the game's that has
//! its task queues (the queue function would otherwise run it at once, at a
//! random point), or made at once on the game's update thread, which calls
//! in through the settings update hook ([`update_point`]); and only while
//! the tab is on. The threads with the queues are found by hooking the
//! game's own task-queue function (`victory_loader::queue_hook`,
//! [`queue_point`]): whoever calls it has them.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use victory_gpu::overlay::feed::{self, Cheat, Outcome};

use crate::title_natives as natives;
use crate::title_settings::peek;

/// `[+0xab56e38]`: the player's ped.
const PLAYER_PED: usize = 0xab5_6e38;
/// `[+0xab760c8]`: the player's (current) vehicle.
const PLAYER_VEHICLE: usize = 0xab7_60c8;
/// The id of an entity, in it.
const ENTITY_ID: usize = 0x9c;
/// The task queue the game's cheats go to.
const PHASE: i32 = 4;

/// `+0x2e5b80(phase, closure)`: runs the closure on the game's task queue
/// `phase` (at once when the thread has no queues, or is in that phase).
const RUN_IN_PHASE: usize = 0x2e_5b80;
/// `+0xab56e40[phase]`: the phase whose queue the queue function takes
/// when the thread has none of its own for `phase` (-1: none; then it runs
/// the closure at once).
const PHASE_FALLBACK: usize = 0xab5_6e40;
/// A closure's manager that copies a 4-byte capture.
const COPY_U32: usize = 0x13b_41f0;
/// `ret`.
const NOTHING: usize = 0x4380;
const HEAL_GUARD: usize = 0x4e3_fa30;
const REFILL_HEALTH: usize = 0x2b8_3c90;
const HEALTH_OF: usize = 0x1a5_96c0;
const SET_WANTED: usize = 0x236_7480;
const WANTED_UP: usize = 0x236_7300;
const WANTED_DOWN: usize = 0x236_7cb0;
const WANTED_OF: usize = 0x4f6_8b80;
/// The wanted level in the component [`WANTED_OF`] gives.
const WANTED_LEVEL: usize = 0x5f2c;
const REPAIR_VEHICLE: usize = 0x1d1_b1c0;
const VEHICLE_PARTS: usize = 0x505_72a0;
const REPAIR_PART: usize = 0x3d2_e580;
const NEXT_WEATHER: usize = 0x237_20a0;
const WEATHER_FROM: usize = 0xab4_6190;
const WEATHER_TO: usize = 0xab4_6194;
/// `+0x30139e0(hours, minutes, seconds)`: the clock moved on to that time
/// (a day later when it is earlier than now), then set (`+0x1ab9b20`, its
/// thunk `+0x3013920`). Scripts reach it through `+0x3cde620`.
const ADVANCE_CLOCK: usize = 0x301_39e0;
/// The clock's time of day: hours, minutes, seconds (u32 each).
const CLOCK_TIME: usize = 0xab5_cdd0;

/// `+0x3011d30(model hash)`: the dormant cheats' vehicle spawner (cheats
/// 7-15 of the table at `+0x63b6d10` call it with a 64-bit model hash). It
/// looks the model up ([`MODEL_LOOKUP`]), asks for it to be loaded at once
/// (`+0x3b25440`) and, when the pool [`SPAWN_POOL`] has more than 4 free
/// slots and the model is loaded, has the vehicle made (`+0x7920b0`) 10 m
/// in front of the player (the ped's forward vector, +0x50, times 10) and
/// 2 m up. It starts with the cheats' per-frame notice `+0x30119a0` (an
/// interface of `[+0xa922f98]`, its vtable +0x30 then +0x180, at most once
/// a frame; what it records was not traced).
const SPAWN_VEHICLE: usize = 0x301_1d30;
/// `+0x0bf810(hash, &index, 0)`: the model registry's lookup (the hash map
/// at `+0x76d5cd0`): the model index (low 22 bits; all ones: none) and the
/// model's info (`+0x4e929d0`), or null.
const MODEL_LOOKUP: usize = 0x0b_f810;
/// A model index that names no model.
const NO_MODEL: u32 = 0x3f_ffff;
/// `[+0xabbe8c8]`: the pool the spawner checks: it spawns only while +0xc
/// minus +0x10 (u32 each) is more than 4.
const SPAWN_POOL: usize = 0xabb_e8c8;
/// A byte that, when set, stops cheats 7 and 10 (their wrappers' guard).
const SPAWN_BLOCKED: usize = 0x98f_78a9;
/// A vehicle's kind (a byte); cheats 7 and 10 do nothing while the
/// player's vehicle's is 12-14.
const VEHICLE_KIND: usize = 0xfa;

/// One of the game's cheat vehicles: its cheat number, its wrapper in the
/// cheat table (compared at load: it holds the hash), the model hash, and
/// whether the wrapper guards it ([`SPAWN_BLOCKED`], [`VEHICLE_KIND`]).
struct CheatVehicle {
    number: u8,
    wrapper: usize,
    hash: u64,
    guarded: bool,
}

/// The cheat vehicles, in the order of `feed::CHEAT_VEHICLES` (cheat 12,
/// `+0x30133e0`, spawns 7's model and is left out).
const VEHICLES: [CheatVehicle; 8] = [
    CheatVehicle { number: 7, wrapper: 0x301_1ce0, hash: 0x1d27_91ce_e56c_976b, guarded: true },
    CheatVehicle { number: 8, wrapper: 0x301_3300, hash: 0x3b9b_283a_5603_d341, guarded: false },
    CheatVehicle { number: 9, wrapper: 0x301_3330, hash: 0x4e86_41a5_68ee_2d15, guarded: false },
    CheatVehicle { number: 10, wrapper: 0x301_3360, hash: 0x71c4_65a1_4056_5342, guarded: true },
    CheatVehicle { number: 11, wrapper: 0x301_33b0, hash: 0xc39f_87f8_ecbd_a3fb, guarded: false },
    CheatVehicle { number: 13, wrapper: 0x301_3410, hash: 0x76e8_a9ba_e0c0_7d92, guarded: false },
    CheatVehicle { number: 14, wrapper: 0x301_3440, hash: 0x53b4_cee6_bf57_a0ac, guarded: false },
    CheatVehicle { number: 15, wrapper: 0x301_3470, hash: 0x10d3_23d5_55ac_74db, guarded: false },
];

/// `+0x2ede700()`: the player's inventory (`+0x4dd470(player id)`), or
/// null. Its vtable slot 1 gives its id (what `+0x3d5e030` passes on).
const PLAYER_INVENTORY: usize = 0x2ed_e700;
/// `+0x2ee6510(inventory id, area)`: how much cash (item [`CASH_ITEM`],
/// set at `+0x2ee6540`) the inventory holds in an area (`+0xb1ef00`).
const CASH_IN: usize = 0x2ee_6510;
/// The cash item (also what prices are paid in, `+0x2ee6090`).
const CASH_ITEM: u32 = 0x7c40_7083;
/// The areas the game's own payments read cash from (`+0x3d5e030`: the
/// first, then the second).
const CASH_AREAS: [u32; 2] = [0x96f2_de61, 0x545a_a73a];
/// `+0x1bdfa40(inventory, &transaction id, &request, &flags)`: hands a
/// reward-package request to the inventory as a transaction (`+0x1bdfab0`,
/// then `+0xdaac10`); how `+0x332fdd0` gives the player a package.
const GRANT_REWARD: usize = 0x1bd_fa40;
/// The reward request's vtable; its transaction (`+0x1ce8d10`) checks the
/// package and adds its outputs to the inventory.
const REWARD_REQUEST: usize = 0x670_ed20;
/// The request's reason, as `+0x332fdd0` passes it.
const REWARD_REASON: u32 = 0x43b7_248b;
/// `[+0xabb81f8]`: the reward packages: +0x18 the entries (0x70 bytes,
/// sorted by id at +0, the package at +8), +0x20 their count (u16), as
/// `+0x312600` reads them.
const REWARD_PACKAGES: usize = 0xabb_81f8;
/// `[+0xab3cd80]`: the transaction id a refused transaction gets.
const NO_TRANSACTION: usize = 0xab3_cd80;
/// What one click of Add cash aims at, and at most how many packages it
/// gives for it.
const CASH_TARGET: i64 = 100_000;
const CASH_MAX_GRANTS: i64 = 20;
/// God mode refills the health at most this often.
const GOD_EVERY: Duration = Duration::from_millis(250);
/// The closure capture of a god mode refill (no cheat's code).
const GOD_TICK: u32 = 0xffff_fffe;

/// Code of the game's, compared at load: what, where, the bytes (hex).
struct Check {
    what: &'static str,
    at: usize,
    hex: &'static str,
}

const CHECKS: [Check; 51] = [
    // Its first instructions, with the TLS index and the per-thread queues
    // (TLS slot 0 + 0x1400).
    Check {
        what: "task queue",
        at: RUN_IN_PHASE,
        hex: "41565657534883ec484889d78b059a2fb20665488b14255800000089ce488b04c280b808000000007505e8e55d2f0565488b042558000000488b08488b810014",
    },
    Check { what: "closure copy", at: COPY_U32, hex: "4885c974048b028901c3" },
    Check { what: "empty function", at: NOTHING, hex: "c3" },
    // The cheats' "cheat used" mark, which loads the player's ped global.
    Check {
        what: "player ped",
        at: 0x301_19a0,
        hex: "4883ec28488b058d54b4074885c074264883782000741f8b05cf1d93073b05150fef047411e8060b32008b05bc1d93078905020fef044883c428c3",
    },
    // The heal cheat's start: the player's ped, its id, the guard.
    Check {
        what: "heal cheat",
        at: 0x301_19e0,
        hex: "5657534883ec20488b354a54b4074885f6740f8b8e9c000000e832e0e20184c074084883c4205b5f5ec3",
    },
    Check { what: "heal guard", at: HEAL_GUARD, hex: "564883ec20e84681f7ff4885c0750e4885c00f95c020c84883c4205ec3488b48204889c6e80700000089c14889f0ebdf" },
    Check { what: "health refill", at: REFILL_HEALTH, hex: "4883ec2831d2e8255aedfe4885c0740c4889c14883c428e9046bcefe904883c428c3" },
    Check {
        what: "health component",
        at: HEALTH_OF,
        hex: "56534883ec284889ce8b899c00000089d380f301e867ff5e034885c00f95c108d974184885c0740f488b4020488b40684883c4285b5ec331c0ebf5488b0d2ed70f094889f2e8f6840000ebd7",
    },
    // The refill's start: it reads the component's +0x38 and +0x40.
    Check { what: "health values", at: 0x186_a7b0, hex: "41565657534883ec48c5f8297c2430c5f829742420c5fa107138c5fa1079404889cee8a91c07ff48" },
    Check { what: "set wanted level", at: SET_WANTED, hex: "4157415641554154565755534881ecd80100004889ce85d20f84f90000004885f60f84700200008b9e9c000000408aac" },
    // With the read of the level at +0x5f2c.
    Check {
        what: "raise wanted level",
        at: WANTED_UP,
        hex: "4157415641554154565755534883ec584885c90f84540100004889cf8b899c000000e85918c0024885c00f843d0100008b982c5f00004889f931d2e83040f8fd",
    },
    Check { what: "lower wanted level", at: WANTED_DOWN, hex: "4157415641554154565755534883ec584885c90f843e0100004889cf8b899c000000e8a90ec0024885c00f8427010000" },
    Check {
        what: "wanted component",
        at: WANTED_OF,
        hex: "89c82500003e003d00000600753a81e1ffff01000faf0d3163c505488b053663c50583c14a0fb70448483dffff00007417488b0d3063c505480faf81a8040000480381a0040000c331c0c3",
    },
    // The heal cheat's vehicle part: the global, the repair, the parts loop.
    Check {
        what: "vehicle repair cheat",
        at: 0x301_1a91,
        hex: "488b3d3046b6074885ff74444889f9e81b97d0fe8b8f9c000000e8f05704024885c0742c8b88c40000004885c97421488bb8c800000048c1e102488d1c894889f9e8a9cad1004883c7144883c3ec75ee",
    },
    Check { what: "vehicle repair", at: REPAIR_VEHICLE, hex: "564883ec204889ce8b899c000000e86de432034885c074084889c1e8e0911d044889f14883c4205ee973a7e403" },
    Check {
        what: "vehicle parts",
        at: VEHICLE_PARTS,
        hex: "89c82500003e003d00000400753a81e1ffff01000faf0d296db605488b052e6db60583c1120fb70448483dffff00007417488b0d286db605480faf812801000048038120010000c331c0c3",
    },
    Check { what: "part repair", at: REPAIR_PART, hex: "c5fa1009e9f7c331fc" },
    // All of it: it writes the weather types it reads back.
    Check {
        what: "next weather",
        at: NEXT_WEATHER,
        hex: "565753c5fa1005ed407d08c5fa100d294ec50331c04c8d1dc43d7d08c5f82ec80f96c031d231ff418b848310030000ffc0f735a93d7d08448b151e417d088b353c3e7d084189d18d4eff4589d0428d040131d2f7f64863c2420fb69418a40000004139d175114963d8420fb6941ba40000004139d1746041ffc031d2ffc74489c0f7f64189d039f776c331c0c5f82ec80f97c031d231ff4129c24101f24489d0f7f64189d031c04963d8420fb6941ba40000004139d1741341ffc0ffc04139f0440f44c739f076df4963d84401c131d289c8f7f64863c24489057e407d08420fb68418a4000000890503407d08420fb6841ba40000008905f83f7d085b5f5ec3",
    },
    // All of it: the clock's time it compares (+0xab5cdd0), the day step,
    // the set through its thunk.
    Check {
        what: "advance clock",
        at: ADVANCE_CLOCK,
        hex: "4156565755534883ec304489c689d789cb4c8d7424204c89f189da4189f84189f1e8ba7dea01488d0dc393b407e87e7eea014c89f189c5e8747eea0139e87d11488d0d9993b407ba01000000e87f96190289d989fa4189f0e8e3feffff904883c4305b5d5f5e415ec3",
    },
    Check { what: "set clock thunk", at: 0x301_3920, hex: "e9fb61aafe" },
    Check {
        what: "set clock",
        at: 0x1ab_9b20,
        hex: "5657534883ec50c5fc100591320a094589c14189d089ca488d742430488d0d8d320a09488d3d76320a09c5fc1106c744242000000000c5f877e8c21b4003c605",
    },
    // The spawner up to its read of the player: the model lookup, the
    // per-frame notice, the pool it checks ([`SPAWN_POOL`] at +0x5f).
    Check {
        what: "vehicle spawner",
        at: SPAWN_VEHICLE,
        hex: "564881ece0070000c5f829b424d0070000488d74242c4531c04889f2c706ffff3f00e8b9da0afd8b06f7d0a9ffff3f000f8420020000e835fcffff8b0dbf14a803e85aeedb014885c074144889c131d2e85b8a9dfd810da114a803ffff0100488b0532cbba078b480c2b481083f9050f82e10100008b54242c488d7424284889f1e88a36b1004889f1e80237b10084c00f84b6010000488b056b50b407",
    },
    Check {
        what: "model lookup",
        at: MODEL_LOOKUP,
        hex: "565755534885c9744b448b15b46461074d85d2743f4989d14889c831d249f7f24c8d1599646107486bd258428b44120c4885c0741f4a8d54120848c1e0034c8b",
    },
    // Each cheat vehicle's wrapper, all of it: its guard (7 and 10), the
    // hash it passes, its number.
    Check {
        what: "cheat vehicle 7",
        at: 0x301_1ce0,
        hex: "4883ec28803dbe5b8e06007518488b05d443b6074885c074118a80fa00000004f43c0373054883c428c348b96b976ce5ce91271de817000000b907000000baffffffff4883c428e934feffff",
    },
    Check { what: "cheat vehicle 8", at: 0x301_3300, hex: "4883ec2848b941d303563a289b3be81deaffffb908000000baffffffff4883c428e93ae8ffff" },
    Check { what: "cheat vehicle 9", at: 0x301_3330, hex: "4883ec2848b9152dee68a541864ee8ede9ffffb909000000baffffffff4883c428e90ae8ffff" },
    Check {
        what: "cheat vehicle 10",
        at: 0x301_3360,
        hex: "4883ec28803d3e458e06007518488b05542db6074885c074118a80fa00000004f43c0373054883c428c348b942535640a165c471e897e9ffffb90a000000baffffffff4883c428e9b4e7ffff",
    },
    Check { what: "cheat vehicle 11", at: 0x301_33b0, hex: "4883ec2848b9fba3bdecf8879fc3e86de9ffffb90b000000baffffffff4883c428e98ae7ffff" },
    Check { what: "cheat vehicle 13", at: 0x301_3410, hex: "4883ec2848b9927dc0e0baa9e876e80de9ffffb90d000000baffffffff4883c428e92ae7ffff" },
    Check { what: "cheat vehicle 14", at: 0x301_3440, hex: "4883ec2848b9aca057bfe6ceb453e8dde8ffffb90e000000baffffffff4883c428e9fae6ffff" },
    Check { what: "cheat vehicle 15", at: 0x301_3470, hex: "4883ec2848b9db74ac55d523d310e8ade8ffffb90f000000baffffffff4883c428e9cae6ffff" },
    // All of it: the player's ped, its id, the inventory lookup.
    Check { what: "player inventory", at: PLAYER_INVENTORY, hex: "488b053187c7074885c0740b8b889c000000e959ed5ffd31c0c3" },
    Check { what: "cash count", at: CASH_IN, hex: "564883ec2089d689ca488b0db8c6a307e8aba6fdff4889c189f24883c4205ee90c000000" },
    // Where the count jumps to: the cash item, then the item count.
    Check { what: "cash item", at: 0x2ee_6540, hex: "4189d0ba8370407ce9b389c3fd" },
    // All of it: the flags it adds (2), the refused id it gives.
    Check {
        what: "reward grant",
        at: GRANT_REWARD,
        hex: "41565657534883ec284d89ce4c89c74889d64889cbe886643f0384c074154889d9e8fa9754fe4883380074254883780800741e458a0e4889d94889f24989f84180c9024883c4285b5f5e415ee91f0000008b05e9d2f50889064883c4285b5f5e415ec3",
    },
    // Its start: the request copied, the reward request's vtable.
    Check {
        what: "reward transaction",
        at: 0x1bd_fab0,
        hex: "41574156415541545657534881ec80000000c5f82974247044884c242f4889cfc5c857f64889d6498b4008498b480d488944243848894c243d488d0d30f2b204",
    },
    // All of it: the packages' entries (+0x18, 0x70 bytes), count (+0x20).
    Check {
        what: "reward lookup",
        at: 0x31_2600,
        hex: "4885c9744c440fb741204d85c07442488b49184d89c24d89c14889c849d1e94d6bd97042391418730b49f7d14a8d4418704d01d14d89ca4d85c97fe04d6bc0704c01c14839c87409391075054883c008c331c0c3",
    },
    // How the game builds the request (inside `+0x332fdd0`): the table,
    // the vtable, the reason, the package at +0x18, the rest zero.
    Check {
        what: "reward request",
        at: 0x332_fe45,
        hex: "488b0dac8388074889c389ea488d05c8ee3d03c5f857c048c744243000000000c74424388b24b743c644243c004889442428896c2440c5fc11442444c744246400000000c5f877e86f27fefc4885c0",
    },
    // The package transaction's start: the package from the request +0x18,
    // looked up in the table.
    Check {
        what: "reward package",
        at: 0x1ce_8d10,
        hex: "4157415641554154565755534881ec98010000c5f829b42480010000488d05eddbec084889cf4d89ce4c89c689d548898424880000008b591889d9e870641e018b1085d274244889f1c5f828b424800100004881c4980100005b5d5f5e415c415d415e415fe986ce1c01488b0d77f4ec0889dae8789862fe4885c00f84f80600",
    },
    // The bench: the game timer's getter (the frame gate), the pools' id
    // lookups (the counts logged), the weather's persist and its release.
    Check { what: "game timer", at: 0x5f_2ef0, hex: "8b054ac05c0ac3" },
    Check { what: "ped of an id", at: 0x82_65c0, hex: "488b155103390a89c825ffff01000faf4208480302c3" },
    Check {
        what: "vehicle of an id",
        at: 0xbc_0170,
        hex: "81f9ffff0100750331c0c3488b1546e7ff0989c825ffff01004c8b4228458b0480c46238f24a3075df81e10000feff4181e00000fe074139c875cd0faf4208480302c3",
    },
    Check {
        what: "weather persist",
        at: WEATHER_SET_PERSIST,
        hex: "56574883ec28390d14407d08764f89d689cfe8c9eaffff89f289f9c70543437d080000000083e202d1eae851e8a1ffc5f057c9b9ffffffff41b001893def427d08893ded427d08893d1f437d08e8feefffff4080e601408835ef427d084883c4285f5ec3",
    },
    // No traffic's clearing: the vehicle delete (queued), the ped delete,
    // whether a ped may be deleted, an entity's script owner, a vehicle's
    // occupants not the world's, and the wanted level's most. All of each
    // first 0x22-0x4d bytes (the sites the Z-ROX trainer's tables list for
    // 1.0.2.1, checked here against our exe).
    Check {
        what: "vehicle delete",
        at: VEHICLE_DELETE,
        hex: "564883ec204889ce8b899c000000e84dbb3c044885c07412f00fbaa8a406000000730731c0e98e000000448b05f75bab098b0d015cab098d410131d241f7f089",
    },
    // A vehicle id's component (all of it): what the queue's guard reads.
    Check {
        what: "vehicle component",
        at: VEHICLE_COMPONENT,
        hex: "89c82500003e003d00000400753a81e1ffff01000faf0d897ce005488b058e7ce00583c10d0fb70448483dffff00007417488b0d887ce005480faf81d8000000480381d0000000c331c0c3",
    },
    Check { what: "ped delete", at: PED_DELETE, hex: "564883ec204889ce4885c974084889f1e8bb8725014885f60f95c04883c4205ec3" },
    Check {
        what: "ped deletable",
        at: PED_DELETABLE,
        hex: "4883ec28c5f96ec2448a5c24508a442460448a542458488d542420c4c37920c001c4c37920c102c4c37920c303c5f97e024488520488420566c742060100e87d",
    },
    Check { what: "script owner", at: SCRIPT_OWNER, hex: "4883ec28e837912b048b15cd09f6094889c1e8b9c530044885c0750731c04883c428c34889c1488b40084883c1084883c42848ff6038" },
    Check {
        what: "vehicle occupants",
        at: VEHICLE_KEPT_OCCUPANT,
        hex: "4156565755534883ec20e87189bb0431ff4885c07445488b48084889c64883c640e85ab4ab0489c341be0000380039fb400f95c574274889f189fae850b5ab04",
    },
    Check {
        what: "wanted most",
        at: WANTED_SET_MAX,
        hex: "56574883ec28890d40167f0483f9067c138b0d255c6104890d2b167f044883c4285f5ec385c9742189cee8712418fbffc689c789f1e8662418fb29f889c1c1e91f01c1d1f901f9ebce31c9ebca",
    },
    Check {
        what: "weather persist clear",
        at: WEATHER_CLEAR_PERSIST,
        hex: "4883ec28c5f057c9b9ffffffff41b001c70542537d08ffffffffe821000000c6053a537d080031c94883c428e97fffffff",
    },
];

/// `[+0xab461cc]`: the weather type held (-1: none), what `+0x2371e60`
/// sets and `+0x2370e70` clears.
const WEATHER_PERSIST: usize = 0xab4_61cc;
const WEATHER_SET_PERSIST: usize = 0x237_1e60;
const WEATHER_CLEAR_PERSIST: usize = 0x237_0e70;

/// `+0x9ea7e0(vehicle, 0)`: queues a vehicle's deletion (what the game's
/// own vehicle culling calls).
const VEHICLE_DELETE: usize = 0x9e_a7e0;
/// `+0x124d700(ped, 0)`: deletes a ped (some cleanup at once; the game's
/// deferred-delete queue calls it, `+0x138bbc5`).
const PED_DELETE: usize = 0x124_d700;
/// `+0x4c8910(ped, 0, 0, 0, 0, 0, 0)`: whether a ped may be deleted (all
/// flags 0: only the world's own, outside the player's group, no script's).
const PED_DELETABLE: usize = 0x4c_8910;
/// `+0xb82e60(entity)`: the script owning the entity, null for the world's.
const SCRIPT_OWNER: usize = 0xb8_2e60;
/// `+0x2fae00(id)`: whether a vehicle carries an occupant that is not the
/// world's own (the player, a mission ped).
const VEHICLE_KEPT_OCCUPANT: usize = 0x2f_ae00;
/// `+0x582f080(level)`: the wanted level's most (`[+0xa0206cc]`; 0: never
/// wanted) and its points' cap.
const WANTED_SET_MAX: usize = 0x582_f080;
const WANTED_MAX: usize = 0xa02_06cc;

/// The checks every cheat needs (the queue and the player).
const ALWAYS: [&str; 4] = ["task queue", "closure copy", "empty function", "player ped"];

/// The checks of each cheat besides [`ALWAYS`].
fn needs(cheat: Cheat) -> &'static [&'static str] {
    match cheat {
        Cheat::Heal => &["heal cheat", "heal guard", "health refill", "health component", "health values"],
        Cheat::ClearWanted => &["set wanted level", "wanted component", "raise wanted level"],
        Cheat::WantedUp => &["raise wanted level", "wanted component"],
        Cheat::WantedDown => &["lower wanted level", "wanted component", "raise wanted level"],
        Cheat::RepairVehicle => &["vehicle repair cheat", "vehicle repair", "vehicle parts", "part repair"],
        Cheat::NextWeather => &["next weather"],
        Cheat::SetHour(_) => &["advance clock", "set clock thunk", "set clock"],
        Cheat::SpawnVehicle(_) => &[
            "vehicle spawner",
            "model lookup",
            "cheat vehicle 7",
            "cheat vehicle 8",
            "cheat vehicle 9",
            "cheat vehicle 10",
            "cheat vehicle 11",
            "cheat vehicle 13",
            "cheat vehicle 14",
            "cheat vehicle 15",
        ],
        Cheat::AddCash => &[
            "player inventory",
            "cash count",
            "cash item",
            "reward grant",
            "reward transaction",
            "reward lookup",
            "reward request",
            "reward package",
        ],
        Cheat::GodMode(_) => &["heal cheat", "heal guard", "health refill", "health component", "health values"],
        // The natives (`title_natives::USED`), checked there.
        Cheat::NativeClock(_) => &[natives::SET_CLOCK_TIME, natives::GET_CLOCK_HOURS],
        Cheat::SaveSpot => &[natives::PLAYER_PED_ID, natives::GET_ENTITY_COORDS],
        Cheat::GoToSpot => &[natives::PLAYER_PED_ID, natives::GET_ENTITY_COORDS, natives::SET_ENTITY_COORDS],
        Cheat::GoToNamedSpot(_) => &[
            natives::PLAYER_PED_ID,
            natives::GET_ENTITY_COORDS,
            natives::SET_ENTITY_COORDS,
            natives::GET_ENTITY_HEADING,
            natives::SET_ENTITY_HEADING,
        ],
        Cheat::SaveNamedSpot => &[natives::PLAYER_PED_ID, natives::GET_ENTITY_COORDS, natives::GET_ENTITY_HEADING],
        Cheat::FreezeClock(_) => &[natives::SET_MILLISECONDS_PER_GAME_MINUTE, natives::SET_CLOCK_TIME, "game timer"],
        Cheat::WeatherClear(_) | Cheat::WeatherType(_) => &["weather persist", "weather persist clear", "game timer"],
        Cheat::CamTurn(..) => &[natives::SET_GAMEPLAY_CAM_HEADING_PITCH, natives::GET_GAMEPLAY_CAM_ROT, natives::PLAYER_PED_ID, natives::GET_ENTITY_HEADING],
        Cheat::CamRead => &[natives::GET_GAMEPLAY_CAM_ROT, natives::PLAYER_PED_ID, natives::GET_ENTITY_HEADING],
        Cheat::NoIdleCam(_) => &[natives::GET_GAMEPLAY_CAM_ROT, "game timer"],
        Cheat::IdleByte(_) => &[natives::IDLE_BYTE_CANDIDATE, "game timer"],
        Cheat::NoTraffic(_) => &[
            natives::VEHICLE_DENSITY_FRAME_1,
            natives::VEHICLE_DENSITY_FRAME_2,
            natives::VEHICLE_DENSITY_FRAME_3,
            natives::PED_DENSITY_FRAME_1,
            natives::PED_DENSITY_FRAME_2,
            natives::PED_DENSITY_FRAME_3,
            natives::SET_RANDOM_VEHICLE_DENSITY,
            natives::SET_PARKED_VEHICLE_DENSITY,
            natives::RESET_RANDOM_VEHICLE_DENSITY,
            natives::RESET_PARKED_VEHICLE_DENSITY,
            "game timer",
            "vehicle delete",
            "vehicle component",
            "ped delete",
            "ped deletable",
            "script owner",
            "vehicle occupants",
            "wanted most",
            "vehicle of an id",
            "ped of an id",
        ],
        Cheat::Invincible(_) => &[
            "game timer",
            natives::PLAYER_PED_ID,
            natives::SET_ENTITY_PROOFS_ALL,
            natives::CLEAR_PED_PROOFS,
            "set wanted level",
            "wanted component",
            "raise wanted level",
        ],
    }
}

/// `hex` as bytes.
pub(crate) fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

/// `n` bytes of our own process at `at`, if they can be read.
pub(crate) fn read(at: usize, n: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut out = vec![0u8; n];
    let mut done = 0usize;
    // SAFETY: the kernel copies at most `n` bytes into `out`, and fails
    // where there is nothing to read.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, out.as_mut_ptr().cast(), n, &mut done) };
    (ok != 0 && done == n).then_some(out)
}

/// Whether the game's code at `at` is `expected` as the loader left it:
/// its TLS-array loads (`mov r64, gs:[0x58]`) are calls to the loader's
/// thunks in memory (`victory_loader::tls`). `Err`: the first offset that
/// differs (or `None`: not readable).
pub(crate) fn same_code(at: usize, expected: &[u8]) -> Result<(), Option<usize>> {
    let live = read(at, expected.len()).ok_or(None)?;
    if victory_loader::same_code(&live, expected) {
        return Ok(());
    }
    Err(live.iter().zip(expected).position(|(a, b)| a != b))
}

/// Whether each cheat can be made in the image at `base` (`Err`: which of
/// the game's functions differ).
fn verify(base: usize) -> Vec<(Cheat, Result<(), String>)> {
    let mut differ: Vec<&str> = Vec::new();
    for c in &CHECKS {
        // The task-queue function's first instructions are our jump when
        // the loader hooked it (`victory_loader::queue_hook`, compared
        // there): the rest is compared here.
        let skip = if c.at == RUN_IN_PHASE && victory_loader::queue_hook::hooked() == Some(Ok(())) {
            victory_loader::queue_hook::PROLOGUE.len()
        } else {
            0
        };
        if let Err(at) = same_code(base + c.at + skip, &bytes(c.hex)[skip..]).map_err(|at| at.map(|o| o + skip)) {
            let first = at.map_or("not readable".to_owned(), |o| format!("first difference at +{o:#x}"));
            tracing::info!(what = c.what, at = format_args!("{:#x}", c.at), first = %first, "title cheats: the game's code differs from the expected");
            differ.push(c.what);
        }
    }
    GATE_OK.store(!differ.contains(&"game timer"), Relaxed);
    // The script natives the tab calls: each compared there, its hash
    // resolved to it.
    for (name, allowed) in natives::verify(base) {
        if allowed.is_err() {
            differ.push(name);
        }
    }
    Cheat::ALL
        .iter()
        .map(|&cheat| {
            let bad: Vec<&str> = ALWAYS.iter().chain(needs(cheat)).copied().filter(|n| differ.contains(n)).collect();
            let allowed = if bad.is_empty() {
                Ok(())
            } else {
                Err(format!("Not offered: the game's code is not the one expected ({}; another build of the game?).", bad.join(", ")))
            };
            (cheat, allowed)
        })
        .collect()
}

/// The image the cheats act on (set at start; a test's fake one).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// What [`verify`] found, once the image is there.
static ALLOWED: OnceLock<Vec<(Cheat, Result<(), String>)>> = OnceLock::new();

/// Starts the check of the image at `base` (a second after the start: the
/// image is mapped by then).
pub(crate) fn start(base: usize) {
    if base == 0 {
        return;
    }
    BASE.store(base, Relaxed);
    feed::set_cheat_thread_point(thread_point);
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("victory-title-cheats".into()).spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            let allowed = verify(base);
            let bad: Vec<String> = allowed.iter().filter_map(|(c, a)| a.as_ref().err().map(|why| format!("{}: {why}", c.label()))).collect();
            if bad.is_empty() {
                tracing::info!("title cheats: the game's functions are the ones expected (the Cheats tab, VICTORY_CHEATS, can offer them all)");
            } else {
                tracing::info!(not_offered = %bad.join(" | "), "title cheats: some are not offered");
            }
            FRAME_GATE.store(GATE_OK.load(Relaxed), Relaxed);
            feed::publish_cheats(allowed.clone());
            let _ = ALLOWED.set(allowed);
        });
    });
}

/// Whether this thread has the game's task queues, so that queue 4 takes
/// the closure for the game's update instead of running it now.
fn thread_has_queues() -> bool {
    let tls: usize;
    // SAFETY: reads the TEB's TLS array pointer (gs:[0x58] on x64 Windows).
    unsafe { std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) tls, options(nostack, readonly, preserves_flags)) };
    // The phase the game falls back to when the thread has no queue of
    // its own for the phase (`+0xab56e40[phase]`, -1: none).
    let base = BASE.load(Relaxed);
    let fallback = peek(base + PHASE_FALLBACK + PHASE as usize * 4, 4).map(|v| v as u32 as i32);
    block_has_queues(tls, victory_loader::image_tls_index(), fallback)
}

/// [`thread_has_queues`] for the TLS array `tls`, the title's block being
/// `tls[index]`: the queue function (`+0x2e5b80`) reads the block through
/// the loader's thunk (`&tls[index]`, `victory_loader::tls`; the image's
/// `_tls_index` reads 0 then), asks that it is initialised (+8), and takes
/// the queue table at +0x1400 and its entry for the phase.
fn block_has_queues(tls: usize, index: u32, fallback: Option<i32>) -> bool {
    let ready = || -> Option<bool> {
        let block = peek(tls + index as usize * 8, 8)? as usize;
        let initialised = peek(block + 8, 1)? != 0;
        let queues = peek(block + 0x1400, 8)? as usize;
        let mut queue = peek(queues + PHASE as usize * 8, 8)?;
        // No queue of its own for the phase: the one the game falls back
        // to, as its queue function does.
        if queue == 0
            && let Some(other) = fallback.filter(|&f| (0..32).contains(&f))
        {
            queue = peek(queues + other as usize * 8, 8)?;
        }
        Some(initialised && queues != 0 && queue != 0)
    };
    tls != 0 && ready().unwrap_or(false)
}

/// The title called into ours with a cheat waiting (its frame wait, its
/// input reading): on a thread of the game's with its task queues, each
/// waiting cheat goes to queue 4.
fn thread_point() {
    point(false);
}

/// The game's settings update called into ours (`title_settings`'s hook,
/// `victory_loader::settings_hook`): the game's per-frame system updates
/// run it (+0xcab240 from +0xcab0f0), on the game's update thread. With a
/// cheat waiting it goes to queue 4 if this thread has the queues, and is
/// otherwise made right here, between the game's system updates, where the
/// game's own update would run it a moment later.
///
/// Why this exists: the Cheats tab's clicks waited for good ("Asked;
/// waiting for one of the game's threads", 2026-11-28). The only call-ins
/// were the title's frame wait and input reading, and none of their threads
/// had the queues; the settings update is the one call-in known to be on
/// the game's update. `VICTORY_CHEATS_ON_UPDATE=0`: only the queue, as
/// before.
pub(crate) fn update_point() {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("VICTORY_CHEATS_ON_UPDATE").is_none_or(|v| v != "0"))
        && (feed::cheats_pending() || GOD.load(Relaxed) || !feed::cheats_enabled())
    {
        point(true);
    }
}

/// The game's task-queue function called into ours
/// (`victory_loader::queue_hook`): its callers are the threads with the
/// game's queues, so a waiting cheat is handed to queue 4 here. Only an
/// atomic load unless a cheat waits (the game calls it very often); our own
/// hand-over calls the same function, which comes back here and is let
/// through.
///
/// The bench scene rides on it too ([`frame_point`]): the game's threads
/// call it many times a frame, so No traffic's per-frame densities are
/// stored here every time (seven float stores), and the first call of a
/// new game frame (the game timer moved) on a thread with the queues hands
/// the holds' frame to queue 4.
pub(crate) fn queue_point(_phase: i32, _closure: usize) {
    if FRAME_STORES.load(Relaxed) {
        store_frame_densities(BASE.load(Relaxed));
    }
    let frame = FRAME_GATE.load(Relaxed) && new_frame();
    if !frame && !feed::cheat_wants_thread() {
        return;
    }
    thread_local! {
        static INSIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if INSIDE.with(|i| i.replace(true)) {
        return;
    }
    // (A panic must not unwind into the game's code.)
    let _ = std::panic::catch_unwind(|| {
        if frame {
            frame_point();
        }
        if feed::cheat_wants_thread() {
            point(false);
        }
    });
    INSIDE.with(|i| i.set(false));
}

/// `[+0xabbef40]`: the game timer (ms; `GET_GAME_TIMER` reads it through
/// `+0x5f2ef0`), stepped once a frame by the game's timer update
/// (`+0x22264d0`), still while the game is paused.
const GAME_TIME: usize = 0xabb_ef40;
/// The game timer last seen by [`new_frame`].
static LAST_GAME_TIME: AtomicU32 = AtomicU32::new(0);
/// Whether the frame gate may read the game timer (its code compared at
/// load).
static FRAME_GATE: AtomicBool = AtomicBool::new(false);
/// Whether the game timer's getter was the expected one at load.
static GATE_OK: AtomicBool = AtomicBool::new(false);
/// Whether No traffic's per-frame densities are stored at each call
/// ([`queue_point`]).
static FRAME_STORES: AtomicBool = AtomicBool::new(false);

/// Whether the game timer moved since the last look (a new game frame):
/// one read of it and one atomic load when it did not.
fn new_frame() -> bool {
    let base = BASE.load(Relaxed);
    // SAFETY: the game's timer global, in the image's data (its getter
    // compared at load, `FRAME_GATE`); a 4-byte read.
    let now = unsafe { std::ptr::read_volatile((base + GAME_TIME) as *const u32) };
    LAST_GAME_TIME.load(Relaxed) != now
}

/// No traffic's per-frame densities held at 0: the seven floats the game
/// puts back to 1 every frame (`natives::FRAME_DENSITIES`), stored as the
/// natives store them, whatever the order of our calls and the game's
/// population update in the frame.
fn store_frame_densities(base: usize) {
    for at in natives::FRAME_DENSITIES {
        // SAFETY: float globals of the image's data, compared at load (the
        // natives' stores and the resets name them); the game writes them
        // the same way.
        unsafe { std::ptr::write_volatile((base + at) as *mut f32, 0.0) };
    }
}

/// The first call of a game frame on a thread with the queues: the holds'
/// frame handed to queue 4 (or, the tab turned off, the holds let go), and
/// every 10 s the vehicles and peds in the world logged.
fn frame_point() {
    let base = BASE.load(Relaxed);
    if base == 0 || !thread_has_queues() {
        return;
    }
    // SAFETY: as in `new_frame`.
    let now = unsafe { std::ptr::read_volatile((base + GAME_TIME) as *const u32) };
    let last = LAST_GAME_TIME.load(Relaxed);
    if last == now || LAST_GAME_TIME.compare_exchange(last, now, Relaxed, Relaxed).is_err() {
        return;
    }
    FRAMES.fetch_add(1, Relaxed);
    if feed::cheats_enabled() {
        say_counts(base);
    }
    if !HOLDING.load(Relaxed) {
        return;
    }
    if feed::cheats_enabled() {
        hand_to_game(base, HOLD_TICK);
    } else {
        FRAME_STORES.store(false, Relaxed);
        hand_to_game(base, HOLD_RELEASE);
    }
}

/// Game frames seen by the frame gate.
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// `[+0xabbe8c8]`: the vehicle pool (`+0xbc0170`, the vehicle of an id,
/// indexes it; the cheat vehicles' spawner wants more than 4 of its slots
/// free); `[+0xabb6918]`: the ped pool (`+0x8265c0`, the ped of an id).
/// A pool: +0xc its slots (u32), +0x10 those taken (u32).
const VEHICLE_POOL: usize = 0xabb_e8c8;
const PED_POOL: usize = 0xabb_6918;

/// A pool's slots taken and slots, if it is there.
fn pool_use(base: usize, pool: usize) -> Option<(u32, u32)> {
    let pool = peek(base + pool, 8).filter(|p| *p != 0)? as usize;
    Some((peek(pool + 0x10, 4)? as u32, peek(pool + 0xc, 4)? as u32))
}

/// How many live entries of a pool have each population kind (the entity's
/// +0xe8 bits 18-21, GamingCommunityCC/gta6-offsets-dumper's layout: 1-5
/// ambient; SET_ENTITY_HEADING's command treats 6 and 7 apart, GTA V's
/// permanent and mission), as `kind:count`. Read only, for the log: what
/// a removal of ambient entities would take is to be seen live first. A
/// pool: +0 its entries, +8 their size, +0xc how many, +0x28 a word per
/// entry, +0x30 the bits a live entry's word has (as `+0xbc0170` reads it).
fn population_mix(base: usize, pool: usize) -> String {
    let mix = || -> Option<String> {
        let pool = peek(base + pool, 8).filter(|p| *p != 0)? as usize;
        let items = peek(pool, 8)? as usize;
        let size = peek(pool + 8, 4)? as u32 as usize;
        let slots = (peek(pool + 0xc, 4)? as u32 as usize).min(0x2_0000);
        let words = read(peek(pool + 0x28, 8)? as usize, slots * 4)?;
        let live = peek(pool + 0x30, 4)? as u32;
        let mut kinds = [0u32; 16];
        for (i, w) in words.chunks_exact(4).enumerate() {
            let word = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            if word & live != live || items == 0 {
                continue;
            }
            let Some(flags) = peek(items + i * size + 0xe8, 4) else { continue };
            kinds[(flags as u32 >> 18 & 0xf) as usize] += 1;
        }
        Some(kinds.iter().enumerate().filter(|(_, n)| **n > 0).map(|(k, n)| format!("{k}:{n}")).collect::<Vec<_>>().join(" "))
    };
    mix().unwrap_or_else(|| "unreadable".to_owned())
}

/// Every 10 s: the vehicles and peds in the world (the pools' taken
/// slots), the game frames since, and the holds on.
fn say_counts(base: usize) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static FRAMES_THEN: AtomicU64 = AtomicU64::new(0);
    let ms = millis_since_start();
    let last = LAST.load(Relaxed);
    if ms.saturating_sub(last) < 10_000 || LAST.compare_exchange(last, ms, Relaxed, Relaxed).is_err() {
        return;
    }
    let frames = FRAMES.load(Relaxed);
    let since = frames - FRAMES_THEN.swap(frames, Relaxed);
    let say = |u: Option<(u32, u32)>| u.map_or("unreadable".to_owned(), |(taken, slots)| format!("{taken} of {slots}"));
    let held: Vec<&str> = [
        (Cheat::FreezeClock(false), "clock"),
        (Cheat::WeatherClear(false), "weather"),
        (Cheat::NoTraffic(false), "no traffic"),
        (Cheat::Invincible(false), "invincible"),
        (Cheat::NoIdleCam(false), "no idle camera"),
        (Cheat::IdleByte(false), "idle byte (experimental)"),
    ]
    .into_iter()
    .filter(|(c, _)| feed::held(*c))
    .map(|(_, n)| n)
    .collect();
    static TYPES_SAID: AtomicBool = AtomicBool::new(false);
    if !TYPES_SAID.load(Relaxed) {
        let types = weather_types(base);
        if !types.is_empty() {
            TYPES_SAID.store(true, Relaxed);
            say_weather_types(&types);
        }
    }
    tracing::info!(
        vehicles = %say(pool_use(base, VEHICLE_POOL)),
        peds = %say(pool_use(base, PED_POOL)),
        vehicle_kinds = %population_mix(base, VEHICLE_POOL),
        ped_kinds = %population_mix(base, PED_POOL),
        frames = since,
        holds = %if held.is_empty() { "none".to_owned() } else { held.join(", ") },
        "bench: in the world (pool slots taken), every 10 s"
    );
}

/// Says once per thread (the first 8) what the queue check found there, so
/// a log tells which of the game's threads have the queues.
fn say_queues(on_update: bool, has: bool) {
    static SEEN: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
    let thread = crate::title_settings::thread_id();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.len() >= 8 || seen.contains(&thread) {
        return;
    }
    seen.push(thread);
    tracing::info!(thread, on_update, has_queues = has, "title cheats: a thread of the game's called in with a cheat waiting");
}

/// [`thread_point`] and [`update_point`]: `on_update` is the game's update
/// thread, where a cheat may be made at once.
fn point(on_update: bool) {
    if !feed::cheats_enabled() {
        feed::drop_cheat_requests("Not made: the Cheats tab was turned off.");
        if GOD.swap(false, Relaxed) {
            god_mode_set(false);
            tracing::info!("title cheats: god mode off (the Cheats tab was turned off)");
            feed::cheat_outcome(Cheat::GodMode(false), Outcome::Applied, "Off: the Cheats tab was turned off.".to_owned());
        }
        return;
    }
    let base = BASE.load(Relaxed);
    let Some(allowed) = ALLOWED.get() else { return };
    if base == 0 {
        return;
    }
    // God mode alone: nothing to do until its next refill is due (checked
    // before the TLS reads, the title calls in often).
    let god_due = GOD.load(Relaxed) && god_due();
    if !feed::cheats_pending() && !god_due {
        return;
    }
    let has_queues = thread_has_queues();
    say_queues(on_update, has_queues);
    if !has_queues && !on_update {
        static SAID: AtomicBool = AtomicBool::new(false);
        if feed::cheat_request_age().is_some_and(|age| age > Duration::from_secs(5)) && !SAID.swap(true, Relaxed) {
            tracing::info!("title cheats: a cheat waits; the game's calls into ours so far came from threads without its task queues");
        }
        return;
    }
    // Queued where the thread has the queues; made at once on the update
    // thread otherwise.
    let hand = |code: u32| {
        if has_queues {
            hand_to_game(base, code);
        } else {
            run(&code);
        }
    };
    while let Some(cheat) = feed::take_cheat_request() {
        match allowed.iter().find(|a| a.0 == cheat.kind()).map(|a| &a.1) {
            Some(Ok(())) if has_queues => queue(base, cheat),
            Some(Ok(())) => {
                tracing::info!(
                    cheat = cheat.label(),
                    thread = crate::title_settings::thread_id(),
                    "title cheats: made at once on the game's update thread (it has no task queues)"
                );
                run(&cheat.code());
            }
            Some(Err(why)) => feed::cheat_outcome(cheat, Outcome::Refused, why.clone()),
            None => {}
        }
    }
    if god_due && GOD.load(Relaxed) {
        GOD_LAST.store(millis_since_start(), Relaxed);
        hand(GOD_TICK);
    }
}

/// Whether god mode is on (what the game's update refills for).
static GOD: AtomicBool = AtomicBool::new(false);
/// When god mode's last refill was handed to the game (ms since start).
static GOD_LAST: AtomicU64 = AtomicU64::new(0);
/// How many times god mode refilled the health, and when it last logged.
static GOD_REFILLS: AtomicU64 = AtomicU64::new(0);
static GOD_LOGGED: AtomicU64 = AtomicU64::new(0);

fn millis_since_start() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1
}

/// Whether god mode's next refill is due.
fn god_due() -> bool {
    millis_since_start().saturating_sub(GOD_LAST.load(Relaxed)) >= GOD_EVERY.as_millis() as u64
}

/// God mode on or off, for the menu and the title's calls into ours.
fn god_mode_set(on: bool) {
    feed::set_god_mode(on);
    feed::set_cheat_ticking(on);
}

/// A closure as the game's task queue takes it: the capture, the function
/// called with it, the capture's copy/destroy, and one more (`ret`).
#[repr(C)]
struct Closure {
    data: *const u32,
    invoke: extern "system" fn(*const u32),
    manage: usize,
    finish: usize,
}

/// Hands `cheat` to the game's task queue 4, as its own cheat entry does.
fn queue(base: usize, cheat: Cheat) {
    tracing::info!(cheat = cheat.label(), thread = crate::title_settings::thread_id(), "title cheats: handed to the game's task queue");
    // Said before: inside the phase, the queue runs it at once.
    feed::cheat_outcome(cheat, Outcome::Waiting, "Handed to the game's update; waiting for it to run.".to_owned());
    hand_to_game(base, cheat.code());
}

/// Hands the capture `code` (a cheat's, or [`GOD_TICK`]) to the game's
/// task queue 4, for [`run`].
fn hand_to_game(base: usize, code: u32) {
    let closure = Closure { data: &code, invoke: run, manage: base + COPY_U32, finish: base + NOTHING };
    type RunInPhase = unsafe extern "system" fn(i32, *const Closure);
    // SAFETY: the game's queue function (its bytes compared at load), as its
    // cheat entry calls it, on one of its threads that has its queues; it
    // copies the closure and the capture (by the manager) before returning.
    unsafe {
        let run_in_phase = std::mem::transmute::<usize, RunInPhase>(base + RUN_IN_PHASE);
        run_in_phase(PHASE, &closure);
    }
}

/// The game's update runs a cheat handed to it ([`queue`]).
extern "system" fn run(code: *const u32) {
    // SAFETY: the capture the queue copied from ours.
    let code = unsafe { code.read() };
    let base = BASE.load(Relaxed);
    if code == GOD_TICK {
        // (A panic must not unwind into the game's code.)
        let _ = std::panic::catch_unwind(|| god_tick(base));
        return;
    }
    if code == HOLD_TICK || code == HOLD_RELEASE {
        // (As above.)
        let _ = std::panic::catch_unwind(|| if code == HOLD_TICK { hold_tick(base) } else { release_holds(base) });
        return;
    }
    let Some(cheat) = Cheat::from_code(code) else { return };
    // (A panic must not unwind into the game's code.)
    let done = std::panic::catch_unwind(|| apply(base, cheat)).unwrap_or_else(|_| Err("a panic in our code".to_owned()));
    match done {
        Ok(text) => {
            tracing::info!(cheat = cheat.label(), what = %text, "title cheats: made by the game");
            feed::cheat_outcome(cheat, Outcome::Applied, text);
        }
        Err(why) => {
            tracing::info!(cheat = cheat.label(), why = %why, "title cheats: not made");
            feed::cheat_outcome(cheat, Outcome::Refused, why);
        }
    }
}

type Entity = unsafe extern "system" fn(usize);
type EntityToComponent = unsafe extern "system" fn(u32) -> usize;

/// The game's function at `base + at` as `T`.
///
/// # Safety
/// `at` must be one of the functions compared at load, with that signature.
unsafe fn game<T: Copy>(base: usize, at: usize) -> T {
    // SAFETY: by the caller; `T` is a function pointer type.
    unsafe { std::mem::transmute_copy::<usize, T>(&(base + at)) }
}

/// The player's wanted level, as the game's raise and lower read it.
fn wanted_level(base: usize, ped: usize) -> Option<i32> {
    let id = peek(ped + ENTITY_ID, 4)? as u32;
    // SAFETY: the game's component lookup (compared at load), on its update.
    let component = unsafe { game::<EntityToComponent>(base, WANTED_OF)(id) };
    (component != 0).then(|| peek(component + WANTED_LEVEL, 4).map(|v| v as i32)).flatten()
}

/// The player's health and its most, from the health component.
fn health(base: usize, ped: usize) -> Option<(f32, f32)> {
    type HealthOf = unsafe extern "system" fn(usize, u8) -> usize;
    // SAFETY: the game's getter (compared at load), on its update.
    let component = unsafe { game::<HealthOf>(base, HEALTH_OF)(ped, 0) };
    if component == 0 {
        return None;
    }
    let f = |at: usize| peek(component + at, 4).map(|v| f32::from_bits(v as u32));
    Some((f(0x40)?, f(0x38)?))
}

/// Makes `cheat` in the image at `base`, on the game's update; what the
/// game did, read back.
fn apply(base: usize, cheat: Cheat) -> Result<String, String> {
    let ped = peek(base + PLAYER_PED, 8).unwrap_or(0) as usize;
    if ped == 0
        && !matches!(
            cheat,
            Cheat::CamRead
                | Cheat::NoIdleCam(_)
                | Cheat::IdleByte(_)
                | Cheat::NextWeather
                | Cheat::SetHour(_)
                | Cheat::GodMode(false)
                | Cheat::NativeClock(_)
                | Cheat::FreezeClock(_)
                | Cheat::WeatherClear(_)
                | Cheat::WeatherType(_)
                | Cheat::NoTraffic(_)
                | Cheat::Invincible(false)
        )
    {
        return Err("No player in the world yet (the game's player pointer is empty).".to_owned());
    }
    // SAFETY (each call below): the game's own function, its bytes compared
    // at load, with the arguments its own callers pass, on the game's
    // update (task queue 4, where its cheats run).
    match cheat {
        Cheat::Heal => {
            let id = peek(ped + ENTITY_ID, 4).ok_or("the player cannot be read")? as u32;
            type Guard = unsafe extern "system" fn(u32) -> u8;
            if unsafe { game::<Guard>(base, HEAL_GUARD)(id) } & 1 != 0 {
                return Err("The game does not heal the player now (its own heal cheat stops here too: dead, or a state it keeps).".to_owned());
            }
            let before = health(base, ped);
            unsafe { game::<Entity>(base, REFILL_HEALTH)(ped) };
            Ok(match (before, health(base, ped)) {
                (Some((was, _)), Some((now, most))) => format!("Health {was:.0} -> {now:.0} (most {most:.0})."),
                _ => "Refilled (the health could not be read back).".to_owned(),
            })
        }
        Cheat::ClearWanted => {
            let before = wanted_level(base, ped);
            type SetWanted = unsafe extern "system" fn(usize, i32, u8, u8, u8);
            unsafe { game::<SetWanted>(base, SET_WANTED)(ped, 0, 1, 1, 1) };
            match (before, wanted_level(base, ped)) {
                (Some(was), Some(0)) => Ok(format!("Wanted level {was} -> 0.")),
                (_, Some(now)) => Err(format!("The game kept wanted level {now} (it may clear it in a moment; look at the stars).")),
                _ => Ok("Cleared (the level could not be read back).".to_owned()),
            }
        }
        Cheat::WantedUp | Cheat::WantedDown => {
            let before = wanted_level(base, ped);
            let at = if cheat == Cheat::WantedUp { WANTED_UP } else { WANTED_DOWN };
            unsafe { game::<Entity>(base, at)(ped) };
            match (before, wanted_level(base, ped)) {
                (Some(was), Some(now)) if was != now => Ok(format!("Wanted level {was} -> {now}.")),
                (Some(was), Some(_)) => Err(format!("Wanted level stays {was} (the game's limit, or it changes over the next moments).")),
                _ => Ok("Done (the level could not be read back).".to_owned()),
            }
        }
        Cheat::RepairVehicle => {
            let vehicle = peek(base + PLAYER_VEHICLE, 8).unwrap_or(0) as usize;
            if vehicle == 0 {
                return Err("No vehicle: the game has no current vehicle for the player.".to_owned());
            }
            unsafe { game::<Entity>(base, REPAIR_VEHICLE)(vehicle) };
            let id = peek(vehicle + ENTITY_ID, 4).ok_or("the vehicle cannot be read")? as u32;
            let parts = unsafe { game::<EntityToComponent>(base, VEHICLE_PARTS)(id) };
            let count = if parts == 0 { 0 } else { peek(parts + 0xc4, 4).unwrap_or(0) as usize };
            let list = if count == 0 { 0 } else { peek(parts + 0xc8, 8).unwrap_or(0) as usize };
            if list != 0 {
                for i in 0..count {
                    unsafe { game::<Entity>(base, REPAIR_PART)(list + i * 0x14) };
                }
            }
            Ok(format!("Repaired by the game ({} parts).", if list != 0 { count } else { 0 }))
        }
        Cheat::NextWeather => {
            let types = || Some((peek(base + WEATHER_FROM, 4)?, peek(base + WEATHER_TO, 4)?));
            let before = types();
            type Step = unsafe extern "system" fn();
            unsafe { game::<Step>(base, NEXT_WEATHER)() };
            Ok(match (before, types()) {
                (Some(was), Some(now)) => format!("Weather types {}/{} -> {}/{} (blended from/to).", was.0, was.1, now.0, now.1),
                _ => "Changed (the weather could not be read back).".to_owned(),
            })
        }
        Cheat::SetHour(hour) => {
            let clock = || Some((peek(base + CLOCK_TIME, 4)? as u32, peek(base + CLOCK_TIME + 4, 4)? as u32));
            let before = clock();
            type Advance = unsafe extern "system" fn(u32, u32, u32);
            unsafe { game::<Advance>(base, ADVANCE_CLOCK)(u32::from(hour % 24), 0, 0) };
            match (before, clock()) {
                (Some(was), Some(now)) if now.0 == u32::from(hour % 24) => Ok(format!("Clock {:02}:{:02} -> {:02}:{:02}.", was.0, was.1, now.0, now.1)),
                (_, Some(now)) => Err(format!("The game kept the clock at {:02}:{:02}.", now.0, now.1)),
                _ => Ok("Set (the clock could not be read back).".to_owned()),
            }
        }
        Cheat::SpawnVehicle(i) => spawn_vehicle(base, i),
        Cheat::AddCash => add_cash(base),
        Cheat::GodMode(on) => {
            GOD.store(on, Relaxed);
            god_mode_set(on);
            if !on {
                return Ok(format!("Off ({} refills while on).", GOD_REFILLS.load(Relaxed)));
            }
            GOD_REFILLS.store(0, Relaxed);
            GOD_LAST.store(0, Relaxed);
            Ok(match health(base, ped) {
                Some((now, most)) => format!("On: the health ({now:.0} of {most:.0}) is refilled whenever it drops, at most every 250 ms."),
                None => "On (the health could not be read).".to_owned(),
            })
        }
        Cheat::NativeClock(hour) => native_clock(base, hour),
        Cheat::SaveSpot => {
            let at = player_position(base)?.1;
            *SPOT.lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
            Ok(format!("Saved {} (GET_ENTITY_COORDS of PLAYER_PED_ID).", place(at)))
        }
        Cheat::GoToSpot => go_to_spot(base),
        Cheat::GoToNamedSpot(i) => go_to_named_spot(base, i),
        Cheat::SaveNamedSpot => save_named_spot(base),
        Cheat::FreezeClock(on) => freeze_clock(base, on),
        Cheat::WeatherClear(on) => weather_clear(base, on),
        Cheat::WeatherType(i) => weather_type(base, i),
        Cheat::CamTurn(h, p) => cam_turn(base, h, p),
        Cheat::CamRead => Ok(format!("Camera {}.", cam_state(base)?)),
        Cheat::NoIdleCam(on) => no_idle_cam(base, on),
        Cheat::IdleByte(on) => idle_byte(base, on),
        Cheat::NoTraffic(on) => no_traffic(base, on),
        Cheat::Invincible(on) => invincible(base, on),
    }
}

/// The spot Save spot kept (x, y, z).
static SPOT: std::sync::Mutex<Option<[f32; 3]>> = std::sync::Mutex::new(None);

/// A position as the tab says it.
fn place(at: [f32; 3]) -> String {
    format!("x {:.1}, y {:.1}, z {:.1}", at[0], at[1], at[2])
}

/// The clock set by the script native `SET_CLOCK_TIME`, read back by
/// `GET_CLOCK_HOURS` and the clock itself.
fn native_clock(base: usize, hour: u8) -> Result<String, String> {
    let set = natives::handler(base, natives::SET_CLOCK_TIME)?;
    let get = natives::handler(base, natives::GET_CLOCK_HOURS)?;
    let hour = u32::from(hour % 24);
    let clock = || Some((peek(base + CLOCK_TIME, 4)? as u32, peek(base + CLOCK_TIME + 4, 4)? as u32));
    let before = clock();
    // SAFETY (both calls): the natives' handlers, compared at load with the
    // code they lead to, with the slots their code reads (hours, minutes,
    // seconds, a bool: false, no extra step; nothing), on the game's update.
    unsafe { natives::call(set, &[u64::from(hour), 0, 0, 0]) };
    let said = unsafe { natives::call(get, &[]) }[0] as i64;
    match (before, clock()) {
        (Some(was), Some(now)) if now.0 == hour => Ok(format!(
            "Clock {:02}:{:02} -> {:02}:{:02} by the script native SET_CLOCK_TIME; GET_CLOCK_HOURS says {said}.",
            was.0, was.1, now.0, now.1
        )),
        (_, Some(now)) => Err(format!("The game kept the clock at {:02}:{:02} (GET_CLOCK_HOURS says {said}).", now.0, now.1)),
        _ => Ok(format!("Set by the script native SET_CLOCK_TIME; GET_CLOCK_HOURS says {said} (the clock could not be read).")),
    }
}

/// The player's handle (`PLAYER_PED_ID`) and position (`GET_ENTITY_COORDS`,
/// its bool false: a ped in a vehicle gives the vehicle's).
fn player_position(base: usize) -> Result<([u64; 2], [f32; 3]), String> {
    let id = natives::handler(base, natives::PLAYER_PED_ID)?;
    let coords = natives::handler(base, natives::GET_ENTITY_COORDS)?;
    // SAFETY (both calls): the natives' handlers, compared at load, with the
    // slots their code reads (nothing; the handle's two and the bool), on
    // the game's update.
    let ret = unsafe { natives::call(id, &[]) };
    let handle = [ret[0], ret[1]];
    if handle == [0, 0] {
        return Err("PLAYER_PED_ID gave no ped.".to_owned());
    }
    let ret = unsafe { natives::call(coords, &[handle[0], handle[1], 0]) };
    Ok((handle, natives::unvector([ret[0], ret[1]])))
}

/// The game's world limit for x and y (`+0x5c30320` refuses beyond it).
const WORLD_LIMIT: f32 = 32_768.0;

/// The player moved to the saved spot by the native `SET_ENTITY_COORDS`.
fn go_to_spot(base: usize) -> Result<String, String> {
    let spot = (*SPOT.lock().unwrap_or_else(|e| e.into_inner())).ok_or("No spot saved yet: Save spot first.")?;
    let moved = move_player(base, spot, "the saved spot")?;
    Ok(format!("Moved from {} to {} ({:.1} m from the saved spot).", place(moved.before), place(moved.after), moved.left))
}

/// Where [`move_player`] moved the player from and to: the player's handle,
/// the positions read before and after, and how far from the spot.
struct Moved {
    handle: [u64; 2],
    before: [f32; 3],
    after: [f32; 3],
    left: f32,
}

/// The player moved to `spot` (`what` it is, for the texts) by the native
/// `SET_ENTITY_COORDS`, on foot only.
fn move_player(base: usize, spot: [f32; 3], what: &str) -> Result<Moved, String> {
    if spot[..2].iter().any(|v| !v.is_finite() || v.abs() >= WORLD_LIMIT) || !spot[2].is_finite() {
        return Err(format!("{what} ({}) is outside the game's world limits; not moved.", place(spot)));
    }
    if peek(base + PLAYER_VEHICLE, 8).unwrap_or(0) != 0 {
        return Err("Not while in a vehicle (the native would move the ped alone); get out first.".to_owned());
    }
    let set = natives::handler(base, natives::SET_ENTITY_COORDS)?;
    let (handle, before) = player_position(base)?;
    let to = natives::vector(spot);
    // SAFETY: the native's handler, compared at load with the code it leads
    // to, with the slots its code reads: the handle (two), the position
    // (two), four bools (all false), a float; on the game's update.
    unsafe { natives::call(set, &[handle[0], handle[1], to[0], to[1], 0, 0, 0, 0, natives::float(0.0)]) };
    let after = player_position(base)?.1;
    let distance = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt();
    let left = distance(after, spot);
    tracing::info!(before = %place(before), after = %place(after), spot = %place(spot), left, "title cheats: SET_ENTITY_COORDS asked of the game");
    if distance(after, before) < 0.1 && left > 1.0 {
        return Err(format!("The game did not move the player (still at {}).", place(after)));
    }
    Ok(Moved { handle, before, after, left })
}

/// The gameplay camera's rotation (`GET_GAMEPLAY_CAM_ROT`, order 2: x, y,
/// z as the game gives them) and the player's heading, as the log says them.
fn cam_state(base: usize) -> Result<String, String> {
    let rot = natives::handler(base, natives::GET_GAMEPLAY_CAM_ROT)?;
    // SAFETY: the native's handler, compared at load with the code it leads
    // to, with the slot its code reads (the order); it writes a vector into
    // the result's two slots. On the game's update.
    let ret = unsafe { natives::call(rot, &[2]) };
    let r = natives::unvector([ret[0], ret[1]]);
    let player = player_position(base).and_then(|(handle, _)| heading_of(base, handle));
    Ok(format!(
        "rotation x {:.2}, y {:.2}, z {:.2}; player heading {}",
        r[0],
        r[1],
        r[2],
        player.map_or_else(|e| format!("unreadable ({e})"), |h| format!("{h:.3} rad ({:.1}°)", h.to_degrees()))
    ))
}

/// The gameplay camera asked to `heading` and `pitch` (degrees, given in
/// radians to the native, whose heading request wraps by ±π), its rotation
/// read before and after (the camera takes the requests at its next update:
/// `cam` reads it again).
fn cam_turn(base: usize, heading: i16, pitch: i8) -> Result<String, String> {
    let set = natives::handler(base, natives::SET_GAMEPLAY_CAM_HEADING_PITCH)?;
    let before = cam_state(base)?;
    let (h, p) = (f32::from(heading).to_radians(), f32::from(pitch).to_radians());
    // SAFETY: the native's handler, compared at load with the code it leads
    // to, with the slots its code reads (two floats); on the game's update.
    unsafe { natives::call(set, &[natives::float(h), natives::float(p)]) };
    let after = cam_state(base)?;
    tracing::info!(heading, pitch, before = %before, after = %after, "title cheats: gameplay camera heading and pitch asked of the game");
    Ok(format!(
        "Asked heading {heading}° pitch {pitch}° ({h:.3}, {p:.3} rad). Before: {before}. Right after: {after} (the camera turns at its next update; `cam` reads it again)."
    ))
}

/// The gameplay camera's rotation (`GET_GAMEPLAY_CAM_ROT`, order 2).
fn cam_rotation(base: usize) -> Result<[f32; 3], String> {
    let rot = natives::handler(base, natives::GET_GAMEPLAY_CAM_ROT)?;
    // SAFETY: as in `cam_state`.
    let ret = unsafe { natives::call(rot, &[2]) };
    Ok(natives::unvector([ret[0], ret[1]]))
}

/// No idle camera on (our input layer's nudge, `gameinput::idle_nudge`) or
/// off; the camera's rotation is logged at each nudge and how far it went
/// since on.
fn no_idle_cam(base: usize, on: bool) -> Result<String, String> {
    use crate::modules::gameinput::idle_nudge;
    let mut h = holds();
    if !on {
        let was = h.idle_cam.take();
        holds_changed(&h);
        let drift = match (was, cam_rotation(base)) {
            (Some((z0, _)), Ok(r)) => format!(" (camera z moved {:.2} since on)", angle_gap(r[2], z0)),
            _ => String::new(),
        };
        return Ok(format!("Off{drift}; {} nudges, {} polls left alone for real input.", idle_nudge::NUDGES.load(Relaxed), idle_nudge::SKIPPED.load(Relaxed)));
    }
    let r = cam_rotation(base)?;
    idle_nudge::reset();
    h.idle_cam = Some((r[2], idle_nudge::NUDGES.load(Relaxed)));
    holds_changed(&h);
    tracing::info!(z = r[2], amplitude = idle_nudge::amplitude(), "title cheats: no idle camera on (a right-stick nudge every 4 s while no real input)");
    Ok(format!(
        "On: a right-stick push of {:.2} for {} ms every {} s, left and right in turn, while no pad, key or mouse is in use (VICTORY_IDLE_NUDGE sets the push). Camera z now {:.2}; the log says it at each push.",
        idle_nudge::amplitude(),
        idle_nudge::LENGTH.as_millis(),
        idle_nudge::EVERY.as_secs(),
        r[2]
    ))
}

/// The signed difference of two angles in degrees (-180..180).
fn angle_gap(a: f32, b: f32) -> f32 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// The experimental idle byte on (the candidate native each frame) or off.
fn idle_byte(base: usize, on: bool) -> Result<String, String> {
    let mut h = holds();
    if on {
        natives::handler(base, natives::IDLE_BYTE_CANDIDATE)?;
        tracing::warn!("title cheats: EXPERIMENTAL idle byte ON: the candidate native +0x3cce090 ([+0x92dfac0] = 1) is called every frame; not known to be the idle camera's");
    } else {
        tracing::warn!("title cheats: EXPERIMENTAL idle byte off");
    }
    h.idle_byte = on;
    holds_changed(&h);
    Ok(format!("{} (experimental: +0x3cce090 sets a per-frame byte, not known to be the idle camera's).", if on { "On" } else { "Off" }))
}

/// The heading (radians) of the player's entity `handle` (`GET_ENTITY_HEADING`).
fn heading_of(base: usize, handle: [u64; 2]) -> Result<f32, String> {
    let get = natives::handler(base, natives::GET_ENTITY_HEADING)?;
    // SAFETY: the native's handler, compared at load with the code it leads
    // to, with the slots its code reads (the handle's two); it writes a
    // float into the result's first slot. On the game's update.
    let ret = unsafe { natives::call(get, &[handle[0], handle[1]]) };
    Ok(f32::from_bits(ret[0] as u32))
}

/// How far apart two headings are (radians, 0..π).
fn heading_gap(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(std::f32::consts::TAU);
    d.min(std::f32::consts::TAU - d)
}

/// The player's position and heading kept in the bench's file, as the next
/// free `spotN`.
fn save_named_spot(base: usize) -> Result<String, String> {
    let (handle, at) = player_position(base)?;
    let heading = heading_of(base, handle)?;
    if !at.iter().chain([&heading]).all(|v| v.is_finite()) {
        return Err(format!("The game gave no usable position or heading ({}, heading {heading}); not saved.", place(at)));
    }
    let spots = feed::read_bench_spots();
    let spot = feed::BenchSpot { name: feed::next_spot_name(&spots), at, heading };
    let path = feed::save_bench_spot(&spot)?;
    tracing::info!(spot = %feed::format_bench_spot(&spot), file = %path.display(), "title cheats: bench spot saved");
    Ok(format!(
        "Saved {} ({}, heading {heading:.3} rad, {:.0}°) as spot {} (from 0) in {}.",
        spot.name,
        place(at),
        heading.to_degrees(),
        spots.len(),
        path.display()
    ))
}

/// The player moved to spot `i` of the bench's file and turned to its
/// heading.
fn go_to_named_spot(base: usize, i: u8) -> Result<String, String> {
    let spots = feed::read_bench_spots();
    let spot = spots.get(usize::from(i)).ok_or_else(|| format!("No spot {i} in the bench's file ({} spots, counted from 0).", spots.len()))?;
    go_to_bench_spot(base, spot)
}

/// [`go_to_named_spot`] for `spot`.
fn go_to_bench_spot(base: usize, spot: &feed::BenchSpot) -> Result<String, String> {
    if !spot.heading.is_finite() {
        return Err(format!("Spot {}'s heading is not a number; not moved.", spot.name));
    }
    let turn = natives::handler(base, natives::SET_ENTITY_HEADING)?;
    let moved = move_player(base, spot.at, &format!("Spot {}", spot.name))?;
    // SAFETY: the native's handler, compared at load with the code it leads
    // to, with the slots its code reads: the handle (two), the heading (a
    // float, radians); on the game's update.
    unsafe { natives::call(turn, &[moved.handle[0], moved.handle[1], natives::float(spot.heading)]) };
    let now = heading_of(base, moved.handle)?;
    let off = heading_gap(now, spot.heading);
    tracing::info!(spot = %spot.name, heading = spot.heading, read = now, "title cheats: SET_ENTITY_HEADING asked of the game");
    let text = format!(
        "At {}: moved to {} ({:.1} m from the spot), heading {now:.3} rad ({:.1}° from the spot's).",
        spot.name,
        place(moved.after),
        moved.left,
        off.to_degrees()
    );
    if off > 0.05 {
        return Err(format!("{text} The game did not take the heading."));
    }
    Ok(text)
}

/// The game minute's length while the clock is held (2^28 ms: three days
/// of ours a game minute).
const FROZEN_MINUTE: u32 = 1 << 28;
/// The game minute's length its reset native sets.
const DEFAULT_MINUTE: u32 = 5000;
/// The proofs' priority (1-6) Invincible sets them at: the highest, so a
/// script's own lower one does not keep them off.
const PROOF_LEVEL: u64 = 6;
/// Invincible sets the proofs again this often (ms), in case the game or a
/// script cleared them.
const PROOF_EVERY: u64 = 2000;
/// The closure captures of the holds' frame and of letting them all go.
const HOLD_TICK: u32 = 0xffff_fffd;
const HOLD_RELEASE: u32 = 0xffff_fffc;
/// The weather types Hold clear weather looks for, by `atStringHash`.
/// The clear weathers Hold clear weather tries, in order, `{}` the season
/// of the weather now (`_W`, `_Sp`, `_Su`, `_Au` of its name, none for the
/// others): the types are `feed::WEATHER_NAMES`. Bench run 20261201-064423:
/// a clear blue sky with hard sun shadows was AM_Sunny_W blending to
/// AM_HighPressure_W (52/48); the base type SUNNY (1) was cloudy and dim.
/// Held alone (2026-12-01 screenshots at the same spot), AM_Sunny_W drew
/// clouds and dimmer light, AM_Clear_W (50) and AM_HighPressure_W (48) the
/// clear sky: the season's Clear comes first.
const CLEAR_WEATHERS: [&str; 6] = ["AM_Clear{}", "AM_HighPressure{}", "AM_Sunny{}", "AM_Clear", "AM_Sunny", "SUNNY"];

/// What the bench's holds keep, on the game's update.
struct Holds {
    /// Freeze clock: the time held (hours, minutes, seconds) and the game
    /// minute's length before.
    clock: Option<([u32; 3], u32)>,
    /// Hold clear weather: the type's index.
    weather: Option<u32>,
    /// No traffic or pedestrians: the random and parked vehicles' density
    /// caps before.
    traffic: Option<(f32, f32)>,
    /// Invincible: the ped last proofed, and when (ms since start).
    invincible: Option<(usize, u64)>,
    /// No traffic: the wanted level's most before it went on, when the last
    /// clearing ran (ms), and the vehicles and peds removed so far.
    wanted_most: Option<i32>,
    cleared_at: u64,
    removed: (u64, u64),
    /// The player's last vehicle (never removed).
    last_vehicle: usize,
    /// No idle camera: the camera's rotation (z) when it went on, and the
    /// nudges seen so far.
    idle_cam: Option<(f32, u64)>,
    /// The experimental idle byte, called each frame.
    idle_byte: bool,
    /// Frames held, and when that was last logged.
    ticks: u64,
    logged: (u64, u64),
}

static HOLDS: std::sync::Mutex<Holds> =
    std::sync::Mutex::new(Holds {
        clock: None,
        weather: None,
        traffic: None,
        invincible: None,
        idle_cam: None,
        idle_byte: false,
        wanted_most: None,
        cleared_at: 0,
        removed: (0, 0),
        last_vehicle: 0,
        ticks: 0,
        logged: (0, 0),
    });
/// Whether any hold is on (one load per frame of the game's).
static HOLDING: AtomicBool = AtomicBool::new(false);

fn holds() -> std::sync::MutexGuard<'static, Holds> {
    HOLDS.lock().unwrap_or_else(|e| e.into_inner())
}

/// After a hold changed: the atomic and the menu's state.
fn holds_changed(h: &Holds) {
    feed::set_held(Cheat::FreezeClock(true), h.clock.is_some());
    feed::set_held(Cheat::WeatherClear(true), h.weather.is_some());
    feed::set_held(Cheat::NoTraffic(true), h.traffic.is_some());
    feed::set_held(Cheat::Invincible(true), h.invincible.is_some());
    feed::set_held(Cheat::NoIdleCam(true), h.idle_cam.is_some());
    feed::set_held(Cheat::IdleByte(true), h.idle_byte);
    FRAME_STORES.store(h.traffic.is_some(), Relaxed);
    crate::modules::gameinput::idle_nudge::ON.store(h.idle_cam.is_some(), Relaxed);
    HOLDING.store(
        h.clock.is_some() || h.weather.is_some() || h.traffic.is_some() || h.invincible.is_some() || h.idle_cam.is_some() || h.idle_byte,
        Relaxed,
    );
}

/// The clock's hours, minutes and seconds.
fn clock_now(base: usize) -> Option<[u32; 3]> {
    Some([peek(base + CLOCK_TIME, 4)? as u32, peek(base + CLOCK_TIME + 4, 4)? as u32, peek(base + CLOCK_TIME + 8, 4)? as u32])
}

/// The game minute's length now (ms).
fn game_minute(base: usize) -> Option<u32> {
    peek(base + natives::GAME_MINUTE, 4).map(|v| v as u32)
}

/// The game minute set to `ms` by `SET_MILLISECONDS_PER_GAME_MINUTE`.
fn set_game_minute(base: usize, ms: u32) -> Result<(), String> {
    let set = natives::handler(base, natives::SET_MILLISECONDS_PER_GAME_MINUTE)?;
    // SAFETY: the native's handler, compared at load with the code it leads
    // to, with the slot its code reads (an int); on the game's update.
    unsafe { natives::call(set, &[u64::from(ms)]) };
    Ok(())
}

/// The clock set to `t` by `SET_CLOCK_TIME` (its bool false).
fn set_clock(base: usize, t: [u32; 3]) -> Result<(), String> {
    let set = natives::handler(base, natives::SET_CLOCK_TIME)?;
    // SAFETY: as `native_clock` calls it: hours, minutes, seconds, false.
    unsafe { natives::call(set, &[u64::from(t[0]), u64::from(t[1]), u64::from(t[2]), 0]) };
    Ok(())
}

/// Freeze clock on (the time now held) or off (the game minute's length
/// set back).
fn freeze_clock(base: usize, on: bool) -> Result<String, String> {
    let mut h = holds();
    if !on {
        let Some((_, before)) = h.clock.take() else { return Ok("Off (it was not on).".to_owned()) };
        holds_changed(&h);
        let ms = if before == 0 || before == FROZEN_MINUTE { DEFAULT_MINUTE } else { before };
        set_game_minute(base, ms)?;
        return Ok(format!("Off: the clock runs again (a game minute lasts {} ms).", game_minute(base).unwrap_or(ms)));
    }
    natives::handler(base, natives::SET_CLOCK_TIME)?;
    let time = clock_now(base).ok_or("The clock cannot be read.")?;
    let before = match h.clock {
        Some((_, before)) => before,
        None => game_minute(base).ok_or("The game minute's length cannot be read.")?,
    };
    set_game_minute(base, FROZEN_MINUTE)?;
    if game_minute(base) != Some(FROZEN_MINUTE) {
        return Err(format!("The game kept its game minute at {} ms; the clock is not held.", game_minute(base).unwrap_or(0)));
    }
    h.clock = Some((time, before));
    holds_changed(&h);
    Ok(format!(
        "On: the clock is held at {:02}:{:02}:{:02} (a game minute lasts 2^28 ms instead of {before} ms; set again should it move).",
        time[0], time[1], time[2]
    ))
}

/// RAGE's `atStringHash` (Jenkins one-at-a-time over the lowercased text),
/// what the weather types are named by in GTA V.
fn string_hash(text: &str) -> u32 {
    let mut h = 0u32;
    for c in text.bytes().map(|c| c.to_ascii_lowercase()) {
        h = h.wrapping_add(u32::from(c));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The weather types' hashes, in the game's order (their index).
fn weather_types(base: usize) -> Vec<u32> {
    let count = peek(base + natives::WEATHER_TYPE_COUNT, 4).unwrap_or(0) as usize;
    let list = peek(base + natives::WEATHER_TYPES, 8).unwrap_or(0) as usize;
    if list == 0 || count == 0 || count > 256 {
        return Vec::new();
    }
    (0..count).map_while(|i| peek(list + i * natives::WEATHER_TYPE_SIZE, 4).map(|v| v as u32)).collect()
}

/// The weather blended from and to (type indices).
fn weather_now(base: usize) -> Option<(u32, u32)> {
    Some((peek(base + WEATHER_FROM, 4)? as u32, peek(base + WEATHER_TO, 4)? as u32))
}

/// The weather type held ([`WEATHER_PERSIST`]), -1: none.
fn weather_held(base: usize) -> Option<i32> {
    peek(base + WEATHER_PERSIST, 4).map(|v| v as u32 as i32)
}

/// The weather set to type `index` now and held there by the game itself
/// (`+0x2371e60`, what `SET_WEATHER_TYPE` reaches for a persisting type:
/// from, to and the held type all `index`), flags 0.
fn persist_weather(base: usize, index: u32) {
    type Persist = unsafe extern "system" fn(u32, u8);
    // SAFETY: the game's function (compared at load), with an index below
    // the types' count (it checks it again), on the game's update.
    unsafe { game::<Persist>(base, WEATHER_SET_PERSIST)(index, 0) };
}

/// The held weather let go (`+0x2370e70`: held type -1, the weather free
/// to move on).
fn release_weather(base: usize) {
    type Release = unsafe extern "system" fn();
    // SAFETY: the game's function (compared at load), on the game's update.
    unsafe { game::<Release>(base, WEATHER_CLEAR_PERSIST)() };
}

/// The name of weather type `index` if its hash is that name's (else none).
fn weather_name(types: &[u32], index: usize) -> Option<&'static str> {
    let name = *feed::WEATHER_NAMES.get(index)?;
    (types.get(index) == Some(&string_hash(name))).then_some(name)
}

/// The season suffix of a weather type's name (`_W`, `_Sp`, `_Su`, `_Au`).
fn season_of(name: &str) -> &'static str {
    ["_W", "_Sp", "_Su", "_Au"].into_iter().find(|s| name.ends_with(s)).unwrap_or("")
}

/// The clear weather to hold: the first of [`CLEAR_WEATHERS`] (the season
/// of `now`'s name filled in) whose hash is one of `types`, and its index.
fn pick_clear(types: &[u32], now: Option<usize>) -> Option<(String, usize)> {
    let season = now.and_then(|i| weather_name(types, i)).map_or("", season_of);
    CLEAR_WEATHERS
        .iter()
        .map(|w| w.replace("{}", season))
        .filter(|w| !w.ends_with('_'))
        .find_map(|w| types.iter().position(|t| *t == string_hash(&w)).map(|i| (w, i)))
}

/// Holds weather type `index` (`what`, for the texts): set now, held by
/// the game, checked each frame.
fn hold_weather(base: usize, index: u32, what: &str) -> Result<String, String> {
    let mut h = holds();
    let before = weather_now(base);
    persist_weather(base, index);
    let after = (weather_now(base), weather_held(base));
    if after != (Some((index, index)), Some(index as i32)) {
        return Err(format!("The game did not take weather type {index} ({what}): from/to {:?}, held {:?}; not held.", after.0, after.1));
    }
    h.weather = Some(index);
    holds_changed(&h);
    let types = weather_types(base);
    let name_of = |i: u32| weather_name(&types, i as usize).unwrap_or("?");
    let before = before.map_or("unreadable".to_owned(), |(from, to)| format!("{from} {} / {to} {}", name_of(from), name_of(to)));
    Ok(format!("On: weather {before} -> {index} {what}, held there by the game."))
}

/// Hold clear weather on (the clear type for the season set and held by
/// the game) or off.
fn weather_clear(base: usize, on: bool) -> Result<String, String> {
    if !on {
        let mut h = holds();
        let was = h.weather.take();
        holds_changed(&h);
        if was.is_none() {
            return Ok("Off (it was not on).".to_owned());
        }
        release_weather(base);
        return Ok("Off: the weather is the game's again (it moves on from here).".to_owned());
    }
    let types = weather_types(base);
    let now = weather_now(base).map(|w| w.0 as usize);
    let Some((name, index)) = pick_clear(&types, now) else {
        say_weather_types(&types);
        return Err(format!(
            "None of the clear weathers ({}) is one of the game's {} types by its hash; nothing changed (the log lists them).",
            CLEAR_WEATHERS.join(", "),
            types.len()
        ));
    };
    hold_weather(base, index as u32, &name)
}

/// Weather type `index` set and held (the bench pipe's `weather`).
fn weather_type(base: usize, index: u8) -> Result<String, String> {
    let types = weather_types(base);
    if usize::from(index) >= types.len() {
        return Err(format!("No weather type {index}: the game has {} (0 to {}).", types.len(), types.len().saturating_sub(1)));
    }
    let name = weather_name(&types, usize::from(index)).map_or_else(|| format!("(unnamed, hash {:#010x})", types[usize::from(index)]), str::to_owned);
    hold_weather(base, u32::from(index), &name)
}

/// The game's weather types in the log, once: index, hash, name.
fn say_weather_types(types: &[u32]) {
    let listed: Vec<String> = types
        .iter()
        .enumerate()
        .map(|(i, t)| format!("{i} {t:#010x} {}", weather_name(types, i).unwrap_or("?")))
        .collect();
    tracing::info!(count = types.len(), types = %listed.join(", "), "title cheats: the game's weather types (index hash name)");
}

/// The wanted level's most set to `level` (`+0x582f080`).
fn set_wanted_most(base: usize, level: i32) {
    type SetMost = unsafe extern "system" fn(i32);
    // SAFETY: the game's function (compared at load), with a level 0-6, on
    // the game's update.
    unsafe { game::<SetMost>(base, WANTED_SET_MAX)(level.clamp(0, 6)) };
}

/// No traffic's clearing: how often, how far, at most how many a time (ped
/// deletion does some cleanup at once).
const CLEAR_EVERY: u64 = 250;
const CLEAR_RADIUS: f32 = 500.0;
const CLEAR_VEHICLES: u32 = 30;
const CLEAR_PEDS: u32 = 10;

/// The live entities of a pool (`[+pool]`: +0 the entries, +8 their size,
/// +0xc how many, +0x28 a word each, +0x30 the bits a live one's word has).
fn pool_live(base: usize, pool: usize) -> Vec<usize> {
    let live = || -> Option<Vec<usize>> {
        let pool = peek(base + pool, 8).filter(|p| *p != 0)? as usize;
        let items = peek(pool, 8).filter(|p| *p != 0)? as usize;
        let size = peek(pool + 8, 4)? as u32 as usize;
        let slots = (peek(pool + 0xc, 4)? as u32 as usize).min(0x2_0000);
        let words = read(peek(pool + 0x28, 8)? as usize, slots * 4)?;
        let mask = peek(pool + 0x30, 4)? as u32;
        (size != 0).then(|| {
            words
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, w)| mask & !u32::from_le_bytes([w[0], w[1], w[2], w[3]]) == 0)
                .map(|(i, _)| items + i * size)
                .collect()
        })
    };
    live().unwrap_or_default()
}

/// An entity's world position: +0x70 x and y within a 32 m cell, z, the
/// cell (i16 x, y at +0x7c).
fn entity_position(entity: usize) -> Option<[f32; 3]> {
    let b = read(entity + 0x70, 16)?;
    let f = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let cell = |i: usize| f32::from(i16::from_le_bytes([b[i], b[i + 1]])) * 32.0;
    Some([f(0) + cell(12), f(4) + cell(14), f(8)])
}

/// Whether an entity is the world's own: its population kind (+0xe8 bits
/// 18-21) 1-5 and no script owns it.
fn worlds_own(base: usize, entity: usize) -> bool {
    let kind = peek(entity + 0xe8, 4).map_or(0, |v| v as u32 >> 18 & 0xf);
    type Owner = unsafe extern "system" fn(usize) -> usize;
    // SAFETY: the game's function (compared at load) on a live entity of
    // its pools, on its update.
    (1..=5).contains(&kind) && unsafe { game::<Owner>(base, SCRIPT_OWNER)(entity) } == 0
}

/// Removes the world's own vehicles and peds within [`CLEAR_RADIUS`] of the
/// player: never the player, `keep` (its vehicles), a vehicle with someone
/// not the world's in it, or a ped the game says may not be deleted (the
/// player's group, a script's). How many vehicles and peds.
/// `VICTORY_TRAFFIC_CLEAR=1`: the no-traffic hold also removes the world's
/// own vehicles and peds already there. Off by default since 2026-12-02: with
/// it on the title hung within 30 s to 3 min in three runs of three (the
/// removal runs wherever the task-queue hook is called, not at a place of the
/// title's own for deleting).
fn traffic_clear() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_TRAFFIC_CLEAR").is_ok_and(|v| v.trim() == "1"))
}

/// `+0x4db6340(id)`: a vehicle id's component (null for an id that is not
/// a vehicle's, `(id & 0x3e0000) == 0x40000`); its +0x6a4 bit 0 says the
/// vehicle is queued for deletion already (`+0x9ea7e0` sets it and queues
/// only when it was clear; without the component it queues every time).
const VEHICLE_COMPONENT: usize = 0x4db_6340;
/// `[+0xa4a0408]`: the deferred-deletion ring `+0x9ea7e0` writes: its size
/// (u32), +8 the entries, +0x10 the write index, +0x14 the read index (as
/// the game's flushes, `+0x138baf0`, read it; the game runs them itself).
const DELETE_QUEUE: usize = 0xa4a_0408;
/// A vehicle queued and still there after this long (ms) is not queued
/// again: counted as not deletable.
const QUEUED_GIVE_UP: u64 = 10_000;

/// What the clearing remembers between passes: the vehicles it queued
/// (id, when), the ids it gave up on, the peds it deleted (id) that are
/// still there, and its tallies.
#[derive(Default)]
struct Clearing {
    queued: Vec<(u32, u64)>,
    given_up: Vec<u32>,
    peds_tried: Vec<u32>,
    /// Vehicles gone after being queued, given up, skipped as not a
    /// vehicle's id or already queued by the game.
    gone: u64,
    refused: u64,
    /// The thread and the first pass logged.
    said: bool,
}

static CLEARING: std::sync::Mutex<Clearing> =
    std::sync::Mutex::new(Clearing { queued: Vec::new(), given_up: Vec::new(), peds_tried: Vec::new(), gone: 0, refused: 0, said: false });

/// The deletion ring's free entries now (`None`: not readable).
fn delete_queue_room(base: usize) -> Option<u32> {
    let size = peek(base + DELETE_QUEUE, 4)? as u32;
    let write = peek(base + DELETE_QUEUE + 0x10, 4)? as u32;
    let read = peek(base + DELETE_QUEUE + 0x14, 4)? as u32;
    (size != 0).then(|| size - (write + size - read % size) % size)
}

/// Removes the world's own vehicles and peds within [`CLEAR_RADIUS`] of the
/// player: never the player, `keep` (its vehicles), a vehicle with someone
/// not the world's in it, or a ped the game says may not be deleted (the
/// player's group, a script's). A vehicle is queued once only, and only with
/// its component (the game's own guard against queuing twice) and while
/// the ring has room for a quarter of it; one still there after
/// [`QUEUED_GIVE_UP`] is not tried again. A ped is tried once. How many
/// vehicles queued and peds deleted.
fn clear_around(base: usize, player: usize, keep: [usize; 2]) -> (u32, u32) {
    let Some(at) = entity_position(player) else { return (0, 0) };
    let near = |e: usize| entity_position(e).is_some_and(|p| (0..3).map(|i| (p[i] - at[i]) * (p[i] - at[i])).sum::<f32>() <= CLEAR_RADIUS * CLEAR_RADIUS);
    type DeleteVehicle = unsafe extern "system" fn(usize, u32);
    type KeptOccupant = unsafe extern "system" fn(u32) -> u8;
    type Component = unsafe extern "system" fn(u32) -> usize;
    type Deletable = unsafe extern "system" fn(usize, u8, u8, u8, u8, u8, u8) -> u8;
    type DeletePed = unsafe extern "system" fn(usize, u8);
    let mut c = CLEARING.lock().unwrap_or_else(|e| e.into_inner());
    if !c.said {
        c.said = true;
        tracing::info!(
            thread = crate::title_settings::thread_id(),
            "title cheats: no traffic's clearing runs here (the holds' frame on the game's task queue 4, where the game makes its own cheats)"
        );
    }
    let now = millis_since_start();
    let id_of = |e: usize| peek(e + ENTITY_ID, 4).map(|v| v as u32);
    let vehicles: Vec<(usize, u32)> = pool_live(base, VEHICLE_POOL).into_iter().filter_map(|v| Some((v, id_of(v)?))).collect();
    // The queued ones: gone, or given up on after a while.
    let alive = |id: u32| vehicles.iter().any(|(_, i)| *i == id);
    let before = c.queued.len();
    let mut give_up = Vec::new();
    c.queued.retain(|&(id, since)| {
        if !alive(id) {
            return false;
        }
        if now.saturating_sub(since) >= QUEUED_GIVE_UP {
            give_up.push(id);
            return false;
        }
        true
    });
    c.gone += (before - c.queued.len() - give_up.len()) as u64;
    if !give_up.is_empty() {
        tracing::info!(count = give_up.len(), "title cheats: vehicles queued for deletion still there after 10 s: not tried again (not deletable)");
    }
    c.given_up.extend(give_up);
    c.given_up.retain(|id| alive(*id));
    let room = delete_queue_room(base).unwrap_or(0);
    let size = peek(base + DELETE_QUEUE, 4).map_or(0, |v| v as u32);
    let mut removed = (0, 0);
    for &(v, id) in &vehicles {
        if removed.0 >= CLEAR_VEHICLES || room.saturating_sub(removed.0) <= size * 3 / 4 {
            break;
        }
        if keep.contains(&v) || c.given_up.contains(&id) || c.queued.iter().any(|q| q.0 == id) || !near(v) || !worlds_own(base, v) {
            continue;
        }
        // SAFETY (all): the game's functions (compared at load), as its own
        // culling calls them, on a live vehicle of its pool, on its update.
        let component = if id & 0x3e_0000 == 0x4_0000 { unsafe { game::<Component>(base, VEHICLE_COMPONENT)(id) } } else { 0 };
        if component == 0 || peek(component + 0x6a4, 4).is_none_or(|f| f & 1 != 0) {
            c.refused += 1;
            c.given_up.push(id);
            continue;
        }
        if unsafe { game::<KeptOccupant>(base, VEHICLE_KEPT_OCCUPANT)(id) } & 1 != 0 {
            continue;
        }
        unsafe { game::<DeleteVehicle>(base, VEHICLE_DELETE)(v, 0) };
        c.queued.push((id, now));
        removed.0 += 1;
    }
    let peds: Vec<(usize, u32)> = pool_live(base, PED_POOL).into_iter().filter_map(|p| Some((p, id_of(p)?))).collect();
    c.peds_tried.retain(|id| peds.iter().any(|(_, i)| i == id));
    for &(p, id) in &peds {
        if removed.1 >= CLEAR_PEDS {
            break;
        }
        if p == player || c.peds_tried.contains(&id) || !near(p) || !worlds_own(base, p) {
            continue;
        }
        // SAFETY (both): as above, on a live ped of its pool.
        if unsafe { game::<Deletable>(base, PED_DELETABLE)(p, 0, 0, 0, 0, 0, 0) } & 1 == 0 {
            continue;
        }
        unsafe { game::<DeletePed>(base, PED_DELETE)(p, 0) };
        c.peds_tried.push(id);
        removed.1 += 1;
    }
    removed
}

/// The clearing's tallies for the log: queued vehicles gone, queued now,
/// given up on, refused (no component, or queued by the game already).
fn clearing_said() -> String {
    let c = CLEARING.lock().unwrap_or_else(|e| e.into_inner());
    format!("gone {}, queued {}, not deletable {}, refused {}", c.gone, c.queued.len(), c.given_up.len(), c.refused)
}

/// The six per-frame density natives called with `value`.
fn set_densities(base: usize, value: f32) -> Result<(), String> {
    let all = natives::DENSITY_FRAME.map(|name| natives::handler(base, name));
    for handler in all {
        // SAFETY: each native's handler, compared at load with the code it
        // leads to (a store of a float into a global), with the slot its
        // code reads (a float); on the game's update.
        unsafe { natives::call(handler?, &[natives::float(value)]) };
    }
    Ok(())
}

/// The random and parked vehicles' density caps now.
fn vehicle_caps(base: usize) -> Option<(f32, f32)> {
    let f = |at: usize| peek(base + at, 4).map(|v| f32::from_bits(v as u32));
    Some((f(natives::RANDOM_VEHICLE_CAP)?, f(natives::PARKED_VEHICLE_CAP)?))
}

/// The random and parked vehicles' density caps set (`SET_RANDOM_VEHICLE_DENSITY`,
/// `SET_PARKED_VEHICLE_DENSITY`), or put back to 1 by their resets when
/// `caps` is `None`.
fn set_vehicle_caps(base: usize, caps: Option<(f32, f32)>) -> Result<(), String> {
    match caps {
        Some((random, parked)) => {
            let set_random = natives::handler(base, natives::SET_RANDOM_VEHICLE_DENSITY)?;
            let set_parked = natives::handler(base, natives::SET_PARKED_VEHICLE_DENSITY)?;
            // SAFETY (both): the natives' handlers, compared at load with
            // the code they lead to (a store of the float into the cap),
            // with the slot their code reads; on the game's update.
            unsafe { natives::call(set_random, &[natives::float(random)]) };
            unsafe { natives::call(set_parked, &[natives::float(parked)]) };
        }
        None => {
            let reset_random = natives::handler(base, natives::RESET_RANDOM_VEHICLE_DENSITY)?;
            let reset_parked = natives::handler(base, natives::RESET_PARKED_VEHICLE_DENSITY)?;
            // SAFETY (both): as above, with no slots.
            unsafe { natives::call(reset_random, &[]) };
            unsafe { natives::call(reset_parked, &[]) };
        }
    }
    Ok(())
}

/// The caps to put back: the ones before when they are densities, the
/// resets' 1 otherwise.
fn caps_to_restore(before: (f32, f32)) -> Option<(f32, f32)> {
    let fine = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
    (fine(before.0) && fine(before.1) && before != (1.0, 1.0)).then_some(before)
}

/// No traffic or pedestrians on (the vehicles' caps at 0, the per-frame
/// densities stored at 0 many times a frame and set by their natives each
/// frame) or off (the caps as they were; the game puts the per-frame ones
/// back to 1 itself).
fn no_traffic(base: usize, on: bool) -> Result<String, String> {
    let mut h = holds();
    if !on {
        let Some(before) = h.traffic.take() else { return Ok("Off (it was not on).".to_owned()) };
        let most = h.wanted_most.take().unwrap_or(6);
        set_wanted_most(base, most);
        let removed = h.removed;
        tracing::info!(vehicles = removed.0, peds = removed.1, wanted_most = most, "title cheats: no traffic off (removed while on; wanted level's most back)");
        holds_changed(&h);
        let restore = caps_to_restore(before);
        set_vehicle_caps(base, restore)?;
        let now = vehicle_caps(base).map_or("unreadable".to_owned(), |c| format!("{:.2}/{:.2}", c.0, c.1));
        return Ok(format!("Off: the vehicles' density caps back to {now} (random/parked); the per-frame ones are the game's from the next frame."));
    }
    let before = match h.traffic {
        Some(before) => before,
        None => vehicle_caps(base).ok_or("The vehicles' density caps cannot be read.")?,
    };
    set_vehicle_caps(base, Some((0.0, 0.0)))?;
    if vehicle_caps(base) != Some((0.0, 0.0)) {
        return Err(format!("The game kept the vehicles' density caps at {:?}; not held.", vehicle_caps(base)));
    }
    set_densities(base, 0.0)?;
    h.traffic = Some(before);
    if h.wanted_most.is_none() {
        h.wanted_most = peek(base + WANTED_MAX, 4).map(|v| v as u32 as i32).filter(|m| (0..=6).contains(m));
    }
    set_wanted_most(base, 0);
    h.removed = (0, 0);
    h.cleared_at = 0;
    holds_changed(&h);
    Ok(format!(
        "On: the vehicles' density caps 0 (random and parked, were {:.2}/{:.2}), the per-frame vehicle and ped densities 0, \
         the wanted level's most 0 (no police called); the world's own vehicles and peds within {CLEAR_RADIUS} m are removed \
         every {CLEAR_EVERY} ms (at most {CLEAR_VEHICLES} vehicles and {CLEAR_PEDS} peds a time; never the player, their vehicle, their \
         group or a script's). The log says how many are in the world every 10 s.",
        before.0, before.1
    ))
}

/// The player's proofs all set (`SET_ENTITY_PROOFS_ALL`, true) or cleared
/// (`CLEAR_PED_PROOFS`); the handle given.
fn set_proofs(base: usize, on: bool) -> Result<[u64; 2], String> {
    let id = natives::handler(base, natives::PLAYER_PED_ID)?;
    // SAFETY: as `player_position` calls it.
    let ret = unsafe { natives::call(id, &[]) };
    let handle = [ret[0], ret[1]];
    if handle == [0, 0] {
        return Err("PLAYER_PED_ID gave no ped.".to_owned());
    }
    if on {
        let set = natives::handler(base, natives::SET_ENTITY_PROOFS_ALL)?;
        // SAFETY: the native's handler, compared at load with the code it
        // leads to, with the slots its code reads: the handle (two), a bool
        // (true), the priority (1-6); on the game's update.
        unsafe { natives::call(set, &[handle[0], handle[1], 1, PROOF_LEVEL]) };
    } else {
        let clear = natives::handler(base, natives::CLEAR_PED_PROOFS)?;
        // SAFETY: as above, with the handle alone.
        unsafe { natives::call(clear, &[handle[0], handle[1]]) };
    }
    Ok(handle)
}

/// The wanted level cleared (as Clear wanted) when above 0; the level
/// before.
fn keep_unwanted(base: usize, ped: usize) -> Option<i32> {
    let level = wanted_level(base, ped)?;
    if level > 0 {
        type SetWanted = unsafe extern "system" fn(usize, i32, u8, u8, u8);
        // SAFETY: the game's set wanted level (compared at load), as Clear
        // wanted calls it, on the game's update.
        unsafe { game::<SetWanted>(base, SET_WANTED)(ped, 0, 1, 1, 1) };
    }
    Some(level)
}

/// Invincible on (proofs set, wanted kept at 0) or off (proofs cleared).
fn invincible(base: usize, on: bool) -> Result<String, String> {
    let mut h = holds();
    let ped = peek(base + PLAYER_PED, 8).unwrap_or(0) as usize;
    if !on {
        let was = h.invincible.take();
        holds_changed(&h);
        if was.is_none() {
            return Ok("Off (it was not on).".to_owned());
        }
        if ped == 0 {
            return Ok("Off (no player now: nothing to clear).".to_owned());
        }
        set_proofs(base, false)?;
        return Ok("Off: the player's proofs cleared (CLEAR_PED_PROOFS); the wanted level is the game's again.".to_owned());
    }
    set_proofs(base, true)?;
    let wanted = keep_unwanted(base, ped);
    h.invincible = Some((ped, millis_since_start()));
    holds_changed(&h);
    Ok(format!(
        "On: all the player's proofs set (SET_ENTITY_PROOFS_ALL, priority {PROOF_LEVEL}), again every 2 s; the wanted level ({}) cleared whenever above 0.",
        wanted.map_or("unreadable".to_owned(), |w| w.to_string())
    ))
}

/// The holds' frame, on the game's update: each one on made so again,
/// cheaply (reads first, a native only where needed).
fn hold_tick(base: usize) {
    if base == 0 || !HOLDING.load(Relaxed) {
        return;
    }
    // Which of the game's threads run the holds' frame (task queue 4's
    // closures): each new one logged, the first eight.
    {
        static THREADS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
        let thread = crate::title_settings::thread_id();
        let mut seen = THREADS.lock().unwrap_or_else(|e| e.into_inner());
        if seen.len() < 8 && !seen.contains(&thread) {
            seen.push(thread);
            tracing::info!(thread, threads_so_far = seen.len(), "title cheats: the holds' frame runs on this thread of the game's (task queue 4)");
        }
    }
    let mut h = holds();
    h.ticks += 1;
    let mut said: Vec<String> = Vec::new();
    if let Some((time, _)) = h.clock {
        if game_minute(base).is_some_and(|ms| ms != FROZEN_MINUTE) {
            let _ = set_game_minute(base, FROZEN_MINUTE);
            said.push("game minute set again".to_owned());
        }
        if clock_now(base).is_some_and(|now| now[..2] != time[..2]) {
            let _ = set_clock(base, time);
            said.push("clock set again".to_owned());
        }
    }
    if let Some(index) = h.weather
        && weather_held(base).is_some_and(|w| w != index as i32)
    {
        persist_weather(base, index);
        said.push("weather held again".to_owned());
    }
    if h.traffic.is_some() {
        if vehicle_caps(base).is_some_and(|c| c != (0.0, 0.0)) {
            let _ = set_vehicle_caps(base, Some((0.0, 0.0)));
            said.push("vehicle density caps set again".to_owned());
        }
        let _ = set_densities(base, 0.0);
        if peek(base + WANTED_MAX, 4).is_some_and(|m| m as u32 != 0) {
            set_wanted_most(base, 0);
            said.push("wanted level's most set to 0 again".to_owned());
        }
        let vehicle = peek(base + PLAYER_VEHICLE, 8).unwrap_or(0) as usize;
        if vehicle != 0 {
            h.last_vehicle = vehicle;
        }
        let ms = millis_since_start();
        let player = peek(base + PLAYER_PED, 8).unwrap_or(0) as usize;
        if player != 0 && traffic_clear() && ms.saturating_sub(h.cleared_at) >= CLEAR_EVERY {
            h.cleared_at = ms;
            let (v, p) = clear_around(base, player, [vehicle, h.last_vehicle]);
            h.removed.0 += u64::from(v);
            h.removed.1 += u64::from(p);
        }
    }
    if h.idle_byte
        && let Ok(byte) = natives::handler(base, natives::IDLE_BYTE_CANDIDATE)
    {
        // SAFETY: the native's handler, compared at load with the code it
        // leads to (a store of 1 into a byte the game resets each frame); no
        // slots. On the game's update.
        unsafe { natives::call(byte, &[]) };
    }
    if let Some((z0, seen)) = h.idle_cam {
        let n = crate::modules::gameinput::idle_nudge::NUDGES.load(Relaxed);
        if n != seen {
            h.idle_cam = Some((z0, n));
            if let Ok(r) = cam_rotation(base) {
                tracing::info!(
                    nudge = n,
                    x = r[0],
                    z = r[2],
                    since_on = angle_gap(r[2], z0),
                    "title cheats: idle-camera nudge (camera rotation as it starts; z since on should stay near 0)"
                );
            }
        }
    }
    if let Some((last, when)) = h.invincible {
        let ped = peek(base + PLAYER_PED, 8).unwrap_or(0) as usize;
        if ped != 0 {
            let now = millis_since_start();
            if (ped != last || now.saturating_sub(when) >= PROOF_EVERY) && set_proofs(base, true).is_ok() {
                h.invincible = Some((ped, now));
            }
            if keep_unwanted(base, ped).is_some_and(|w| w > 0) {
                said.push("wanted level cleared".to_owned());
            }
        }
    }
    // The log: what was set again at once, the frames held every 30 s.
    let ms = millis_since_start();
    if !said.is_empty() {
        tracing::info!(what = %said.join(", "), "title cheats: a bench hold was made so again");
    }
    if ms.saturating_sub(h.logged.0) >= 30_000 {
        let frames = h.ticks - h.logged.1;
        h.logged = (ms, h.ticks);
        tracing::info!(
            frames,
            clock = h.clock.is_some(),
            weather = h.weather.is_some(),
            traffic = h.traffic.is_some(),
            removed_vehicles = h.removed.0,
            clearing = %clearing_said(),
            removed_peds = h.removed.1,
            invincible = h.invincible.is_some(),
            "title cheats: bench holds kept (frames since the last such line)"
        );
    }
}

/// Every hold let go (the tab was turned off), on the game's update: the
/// game minute and the proofs set back.
fn release_holds(base: usize) {
    let (clock, invincible, weather, traffic) = {
        let mut h = holds();
        let taken = (h.clock.take(), h.invincible.take(), h.weather.take(), h.traffic.take());
        h.idle_cam = None;
        h.idle_byte = false;
        holds_changed(&h);
        taken
    };
    // (A second release handed before the first ran finds nothing.)
    if base == 0 || (clock.is_none() && invincible.is_none() && weather.is_none() && traffic.is_none()) {
        return;
    }
    if let Some((_, before)) = clock {
        let _ = set_game_minute(base, if before == 0 || before == FROZEN_MINUTE { DEFAULT_MINUTE } else { before });
    }
    if invincible.is_some() && peek(base + PLAYER_PED, 8).unwrap_or(0) != 0 {
        let _ = set_proofs(base, false);
    }
    if weather.is_some() {
        release_weather(base);
    }
    if let Some(before) = traffic {
        let _ = set_vehicle_caps(base, caps_to_restore(before));
        let most = holds().wanted_most.take().unwrap_or(6);
        set_wanted_most(base, most);
    }
    tracing::info!("title cheats: the bench holds let go (the Cheats tab was turned off)");
    for c in [Cheat::FreezeClock(false), Cheat::WeatherClear(false), Cheat::NoTraffic(false), Cheat::Invincible(false), Cheat::NoIdleCam(false), Cheat::IdleByte(false)] {
        feed::cheat_outcome(c, Outcome::Applied, "Off: the Cheats tab was turned off.".to_owned());
    }
}

/// God mode's refill, on the game's update: the heal's refill when the
/// health is below its most and the heal's guard allows it.
fn god_tick(base: usize) {
    if !GOD.load(Relaxed) {
        return;
    }
    let ped = peek(base + PLAYER_PED, 8).unwrap_or(0) as usize;
    let Some(id) = (ped != 0).then(|| peek(ped + ENTITY_ID, 4)).flatten() else { return };
    type Guard = unsafe extern "system" fn(u32) -> u8;
    // SAFETY (both calls): the heal's guard and refill (compared at load),
    // as the heal cheat calls them, on the game's update.
    if unsafe { game::<Guard>(base, HEAL_GUARD)(id as u32) } & 1 != 0 {
        return;
    }
    let Some((was, most)) = health(base, ped) else { return };
    if was >= most {
        return;
    }
    unsafe { game::<Entity>(base, REFILL_HEALTH)(ped) };
    let n = GOD_REFILLS.fetch_add(1, Relaxed) + 1;
    let now = health(base, ped).map_or(f32::NAN, |h| h.0);
    let text = format!("On: health refilled {n} times so far (the last {was:.0} -> {now:.0} of {most:.0}).");
    // The log at most every 10 s (the refills can come several a second).
    let ms = millis_since_start();
    if ms.saturating_sub(GOD_LOGGED.load(Relaxed)) >= 10_000 {
        GOD_LOGGED.store(ms, Relaxed);
        tracing::info!(refills = n, was, now, most, "title cheats: god mode refilled the player's health");
    }
    feed::cheat_outcome(Cheat::GodMode(true), Outcome::Applied, text);
}

/// The free slots of the pool the spawner checks.
fn spawn_pool_free(base: usize) -> Option<i64> {
    let pool = peek(base + SPAWN_POOL, 8)? as usize;
    Some(peek(pool + 0xc, 4)? as u32 as i64 - peek(pool + 0x10, 4)? as u32 as i64)
}

/// Names in a model's info, if any (read only for the log: what the
/// vehicle is called is not known from the code).
fn model_strings(info: usize) -> Vec<String> {
    let Some(bytes) = (info != 0).then(|| read(info, 0x600)).flatten() else { return Vec::new() };
    let mut out = Vec::new();
    for run in bytes.split(|b| *b == 0) {
        if (3..=24).contains(&run.len()) && run.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') && run.iter().any(u8::is_ascii_alphabetic) {
            out.push(String::from_utf8_lossy(run).into_owned());
            if out.len() == 8 {
                break;
            }
        }
    }
    out
}

/// Spawns cheat vehicle `i` (in [`VEHICLES`]) with the game's spawner.
fn spawn_vehicle(base: usize, i: u8) -> Result<String, String> {
    let v = VEHICLES.get(usize::from(i)).ok_or("No such cheat vehicle.")?;
    if v.guarded {
        if peek(base + SPAWN_BLOCKED, 1).unwrap_or(0) != 0 {
            return Err(format!("The game's own cheat {} does nothing now (its guard byte is set); not spawned.", v.number));
        }
        let vehicle = peek(base + PLAYER_VEHICLE, 8).unwrap_or(0) as usize;
        let kind = if vehicle == 0 { None } else { peek(vehicle + VEHICLE_KIND, 1) };
        if let Some(kind) = kind.filter(|k| (12..=14).contains(k)) {
            return Err(format!("The game's own cheat {} does nothing while you are in this kind of vehicle (kind {kind}); not spawned.", v.number));
        }
    }
    type Lookup = unsafe extern "system" fn(u64, *mut u32, u8) -> usize;
    let mut index = NO_MODEL;
    // SAFETY: the model registry's lookup (compared at load), as the
    // spawner calls it; it writes the index into ours.
    let info = unsafe { game::<Lookup>(base, MODEL_LOOKUP)(v.hash, &mut index, 0) };
    if index & NO_MODEL == NO_MODEL {
        return Err(format!("The game has no model registered for cheat {}'s hash {:#018x} now; not spawned.", v.number, v.hash));
    }
    let before = spawn_pool_free(base);
    if before.is_some_and(|free| free <= 4) {
        return Err(format!("The game's pool is full ({} free; its spawner wants more than 4); not spawned.", before.unwrap_or(0)));
    }
    tracing::info!(
        cheat = v.number,
        wrapper = format_args!("+{:#x}", v.wrapper),
        hash = format_args!("{:#018x}", v.hash),
        model_index = index & NO_MODEL,
        info = format_args!("{info:#x}"),
        strings = ?model_strings(info),
        "title cheats: the cheat vehicle's model, before the spawn"
    );
    type Spawn = unsafe extern "system" fn(u64);
    // SAFETY: the game's spawner (compared at load) with the hash its own
    // cheat passes, on the game's update, with a player (checked above).
    unsafe { game::<Spawn>(base, SPAWN_VEHICLE)(v.hash) };
    let after = spawn_pool_free(base);
    let what = format!("cheat vehicle {} (model {:#018x}, index {})", v.number, v.hash, index & NO_MODEL);
    Ok(match (before, after) {
        (Some(was), Some(now)) if now < was => format!("Spawned {what} in front of you: the pool's free slots {was} -> {now}."),
        (Some(was), Some(_)) => format!(
            "Handed {what} to the game's spawner; no slot taken yet ({was} free). If nothing appears, the model was not loaded in time: click again."
        ),
        _ => format!("Handed {what} to the game's spawner (the pool could not be read back)."),
    })
}

/// A reward package that gives cash and nothing else: its id, how much,
/// and the area the cash goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CashPackage {
    id: u32,
    amount: i64,
    area: u32,
}

/// The game's reward packages that give only cash: one output, the cash
/// item, a positive amount, no condition or modifiers on it, and no
/// inputs, removals or requirements on the package (the lists
/// `+0x1ce8d10` goes through: +0x18 outputs of 0x30 bytes, +0x28 inputs,
/// +0x38 removals, +0x48 requirements, each with a u16 count 8 bytes on).
fn cash_packages(base: usize) -> Vec<CashPackage> {
    let Some(table) = peek(base + REWARD_PACKAGES, 8).filter(|t| *t != 0) else { return Vec::new() };
    let table = table as usize;
    let (Some(entries), Some(count)) = (peek(table + 0x18, 8), peek(table + 0x20, 2)) else { return Vec::new() };
    let Some(all) = read(entries as usize, count as usize * 0x70) else { return Vec::new() };
    let u16_at = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let mut out = Vec::new();
    for entry in all.chunks_exact(0x70) {
        let id = u32::from_le_bytes(entry[..4].try_into().unwrap_or_default());
        let package = &entry[8..];
        if u16_at(package, 0x20) != 1 || u16_at(package, 0x30) != 0 || u16_at(package, 0x40) != 0 || u16_at(package, 0x50) != 0 {
            continue;
        }
        let outputs = u64::from_le_bytes(package[0x18..0x20].try_into().unwrap_or_default()) as usize;
        let Some(output) = (outputs != 0).then(|| read(outputs, 0x30)).flatten() else { continue };
        let word = |at: usize| u32::from_le_bytes(output[at..at + 4].try_into().unwrap_or_default());
        let amount = word(8) as i32;
        if word(0) == CASH_ITEM && amount > 0 && word(0xc) == 0 && word(0x14) == 0 {
            out.push(CashPackage { id, amount: i64::from(amount), area: word(4) });
        }
    }
    out
}

/// The package Add cash gives: the largest at most [`CASH_TARGET`], else
/// the smallest; and how many times.
fn pick_cash_package(packages: &[CashPackage]) -> Option<(CashPackage, i64)> {
    let best = packages
        .iter()
        .filter(|p| p.amount <= CASH_TARGET)
        .max_by_key(|p| (p.amount, std::cmp::Reverse(p.id)))
        .or_else(|| packages.iter().min_by_key(|p| (p.amount, p.id)))?;
    let times = ((CASH_TARGET + best.amount - 1) / best.amount).clamp(1, CASH_MAX_GRANTS);
    Some((*best, times))
}

/// `n` dollars, with thousands separators.
fn dollars(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("{}${out}", if n < 0 { "-" } else { "" })
}

/// A reward request as the game builds it (`+0x332fdd0`): the vtable, a
/// zero, the reason, a zero byte, the package, the rest zero (two empty
/// lists at +0x20 and +0x30).
#[repr(C)]
struct RewardRequest {
    vtable: usize,
    zero: u64,
    reason: u32,
    flag: u8,
    pad: [u8; 3],
    package: u32,
    rest: [u32; 9],
}

/// Adds cash with the game's reward transaction.
fn add_cash(base: usize) -> Result<String, String> {
    type Inventory = unsafe extern "system" fn() -> usize;
    type InventoryId = unsafe extern "system" fn(usize) -> u32;
    type CashIn = unsafe extern "system" fn(u32, u32) -> i64;
    type Grant = unsafe extern "system" fn(usize, *mut u32, *const RewardRequest, *mut u8);
    // SAFETY: the game's getter (compared at load), on its update.
    let inventory = unsafe { game::<Inventory>(base, PLAYER_INVENTORY)() };
    if inventory == 0 {
        return Err("The player has no inventory yet (the game's lookup gave none).".to_owned());
    }
    let id_fn = peek(inventory, 8).and_then(|vtable| peek(vtable as usize + 8, 8)).filter(|f| *f != 0).ok_or("The player's inventory cannot be read.")?;
    // SAFETY: the inventory's vtable slot 1, its id, as the game's own
    // payments call it (`+0x3d5e030`), on its update.
    let inventory_id = unsafe { std::mem::transmute::<usize, InventoryId>(id_fn as usize)(inventory) };
    let Some((package, times)) = pick_cash_package(&cash_packages(base)) else {
        return Err("No reward package of the game's gives cash only (or the table could not be read); nothing given.".to_owned());
    };
    let mut areas = CASH_AREAS.to_vec();
    if package.area != 0 && !areas.contains(&package.area) {
        areas.push(package.area);
    }
    // SAFETY: the game's cash count (compared at load) for the inventory's
    // id, as its payments read it, on its update.
    let cash = || areas.iter().map(|area| unsafe { game::<CashIn>(base, CASH_IN)(inventory_id, *area) }).sum::<i64>();
    let before = cash();
    let refused_id = peek(base + NO_TRANSACTION, 4).map(|v| v as u32);
    let request = RewardRequest {
        vtable: base + REWARD_REQUEST,
        zero: 0,
        reason: REWARD_REASON,
        flag: 0,
        pad: [0; 3],
        package: package.id,
        rest: [0; 9],
    };
    let mut taken = 0;
    for _ in 0..times {
        let mut transaction = 0u32;
        let mut flags = 0u8;
        // SAFETY: the game's grant (compared at load), with a request laid
        // out as its own (`+0x332fdd0`), on its update; it copies the
        // request and writes the transaction id into ours.
        unsafe { game::<Grant>(base, GRANT_REWARD)(inventory, &mut transaction, &request, &mut flags) };
        if Some(transaction) != refused_id {
            taken += 1;
        }
    }
    let after = cash();
    let what = format!("{taken} of {times} x the game's cash reward {:#010x} ({} each, area {:#010x})", package.id, dollars(package.amount), package.area);
    tracing::info!(
        before,
        after,
        package = format_args!("{:#010x}", package.id),
        amount = package.amount,
        times,
        taken,
        inventory_id = format_args!("{inventory_id:#x}"),
        "title cheats: cash asked of the game's reward transactions"
    );
    match (taken, after - before) {
        (0, _) => Err(format!("The game refused every transaction ({what}); cash stays {}.", dollars(before))),
        (_, 0) => Ok(format!("The game took {what}; cash reads {} still: it should show after the game's next update.", dollars(before))),
        (_, gained) => Ok(format!("Cash {} -> {} (+{}): {what}.", dollars(before), dollars(after), dollars(gained))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    #[test]
    fn the_checks_are_bytes() {
        for c in &CHECKS {
            assert!(!c.hex.is_empty() && c.hex.len() % 2 == 0, "{}", c.what);
            assert_eq!(bytes(c.hex).len() * 2, c.hex.len(), "{}", c.what);
        }
        for cheat in Cheat::ALL {
            for n in ALWAYS.iter().chain(needs(cheat)) {
                assert!(CHECKS.iter().any(|c| c.what == *n) || natives::USED.iter().any(|u| u.name == *n), "{n}");
            }
        }
        // The globals named are where the compared instructions say: the
        // next instruction plus the displacement in them.
        let target = |at: usize, disp_at: usize, next: usize| {
            let b = bytes(CHECKS.iter().find(|c| c.at == at).unwrap().hex);
            let disp = i32::from_le_bytes(b[disp_at..disp_at + 4].try_into().unwrap());
            (at + next).wrapping_add_signed(disp as isize)
        };
        // mov rax, [rip+d] at +4; mov rsi, [rip+d] at +7 of the heal cheat.
        assert_eq!(target(0x301_19a0, 7, 11), PLAYER_PED);
        assert_eq!(target(0x301_19e0, 10, 14), PLAYER_PED);
        // mov rdi, [rip+d] at the vehicle part's start.
        assert_eq!(target(0x301_1a91, 3, 7), PLAYER_VEHICLE);
        // mov eax, [rip+d] at +0xc of the queue function.
        // (The image's _tls_index, which reads 0 once the loader redirected
        // the TLS loads.)
        assert_eq!(target(RUN_IN_PHASE, 0xe, 0x12), 0x6e0_8b2c);
        // The weather step's last two stores.
        assert_eq!(target(NEXT_WEATHER, 0xe9, 0xed), WEATHER_FROM);
        assert_eq!(target(NEXT_WEATHER, 0xf8, 0xfc), WEATHER_TO);
        // lea rcx, [rip+d] at +0x26 of the clock's advance: its time.
        assert_eq!(target(ADVANCE_CLOCK, 0x29, 0x2d), CLOCK_TIME);
        // The spawner's pool and player; the guarded wrappers' globals.
        assert_eq!(target(SPAWN_VEHICLE, 0x62, 0x66), SPAWN_POOL);
        assert_eq!(target(SPAWN_VEHICLE, 0x99, 0x9d), PLAYER_PED);
        for wrapper in [0x301_1ce0, 0x301_3360] {
            // cmp byte [rip+d], 0 (one immediate byte after the displacement).
            assert_eq!(target(wrapper, 6, 0xb), SPAWN_BLOCKED);
            assert_eq!(target(wrapper, 0x10, 0x14), PLAYER_VEHICLE);
        }
        // Each wrapper passes its hash (mov rcx, imm64) and its number (mov
        // ecx, imm32), and is the one the table lists.
        for v in &VEHICLES {
            let b = bytes(CHECKS.iter().find(|c| c.at == v.wrapper).unwrap().hex);
            let at = b.windows(2).position(|w| w == [0x48, 0xb9]).unwrap() + 2;
            assert_eq!(u64::from_le_bytes(b[at..at + 8].try_into().unwrap()), v.hash, "{}", v.number);
            let at = b.windows(1).rposition(|w| w == [0xb9]).unwrap() + 1;
            assert_eq!(b[at], v.number);
            assert_eq!(v.guarded, b[4] == 0x80);
        }
        assert_eq!(VEHICLES.len(), feed::CHEAT_VEHICLES.len());
        for (v, (n, _)) in VEHICLES.iter().zip(feed::CHEAT_VEHICLES) {
            assert_eq!(v.number, n);
        }
        // The inventory getter's player; the grant's refused id; the reward
        // request's vtable (in the transaction and where the game builds
        // it) and the packages' table (there and in the package's start).
        assert_eq!(target(PLAYER_INVENTORY, 3, 7), PLAYER_PED);
        assert_eq!(target(GRANT_REWARD, 0x53, 0x57), NO_TRANSACTION);
        assert_eq!(target(0x1bd_fab0, 0x3c, 0x40), REWARD_REQUEST);
        assert_eq!(target(0x332_fe45, 0xf, 0x13), REWARD_REQUEST);
        assert_eq!(target(0x332_fe45, 3, 7), REWARD_PACKAGES);
        assert_eq!(target(0x1ce_8d10, 0x6d, 0x71), REWARD_PACKAGES);
        // The bench: the game timer, the pools, the held weather (`mov
        // dword [rip+d], imm32`: the immediate after the displacement).
        assert_eq!(target(0x5f_2ef0, 2, 6), GAME_TIME);
        assert_eq!(target(0x82_65c0, 3, 7), PED_POOL);
        assert_eq!(target(0xbc_0170, 0xe, 0x12), VEHICLE_POOL);
        assert_eq!(target(WEATHER_SET_PERSIST, 0x49, 0x4d), WEATHER_PERSIST);
        assert_eq!(target(WEATHER_CLEAR_PERSIST, 0x12, 0x1a), WEATHER_PERSIST);
        assert_eq!(target(WEATHER_SET_PERSIST, 0x8, 0xc), natives::WEATHER_TYPE_COUNT);
        // The reason (mov dword [rsp+38h], imm32) and the cash item.
        let request = bytes(CHECKS.iter().find(|c| c.at == 0x332_fe45).unwrap().hex);
        assert_eq!(u32::from_le_bytes(request[0x24..0x28].try_into().unwrap()), REWARD_REASON);
        let item = bytes(CHECKS.iter().find(|c| c.at == 0x2ee_6540).unwrap().hex);
        assert_eq!(u32::from_le_bytes(item[4..8].try_into().unwrap()), CASH_ITEM);
        assert_eq!(std::mem::size_of::<RewardRequest>(), 0x40);
        assert_eq!(std::mem::offset_of!(RewardRequest, package), 0x18);
    }

    #[test]
    fn dollars_have_separators() {
        assert_eq!(dollars(0), "$0");
        assert_eq!(dollars(999), "$999");
        assert_eq!(dollars(100_000), "$100,000");
        assert_eq!(dollars(-1_234_567), "-$1,234,567");
    }

    /// Add cash gives the largest cash-only package up to the target as
    /// many times as reach it (at most 20), else the smallest once.
    #[test]
    fn the_cash_package_is_the_largest_up_to_the_target() {
        let p = |id, amount| CashPackage { id, amount, area: 0 };
        assert_eq!(pick_cash_package(&[]), None);
        assert_eq!(pick_cash_package(&[p(1, 500), p(2, 5000), p(3, 250_000)]), Some((p(2, 5000), 20)));
        assert_eq!(pick_cash_package(&[p(1, 100)]), Some((p(1, 100), 20)));
        assert_eq!(pick_cash_package(&[p(1, 30_000)]), Some((p(1, 30_000), 4)));
        assert_eq!(pick_cash_package(&[p(3, 250_000), p(4, 150_000)]), Some((p(4, 150_000), 1)));
    }

    /// Memory of our own standing in for the image: reserved as large as
    /// the offsets used, the pages written committed.
    struct Fake {
        base: usize,
    }

    impl Fake {
        fn new() -> Fake {
            // SAFETY: a reservation of our own.
            let base = unsafe { VirtualAlloc(std::ptr::null(), SPAWN_POOL + 0x1000, MEM_RESERVE, PAGE_READWRITE) } as usize;
            assert_ne!(base, 0);
            Fake { base }
        }

        fn write(&self, at: usize, bytes: &[u8]) {
            let start = (self.base + at) & !0xfff;
            let end = (self.base + at + bytes.len() + 0xfff) & !0xfff;
            // SAFETY: inside our reservation; committed, then written.
            unsafe {
                assert!(!VirtualAlloc(start as *const _, end - start, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.base + at) as *mut u8, bytes.len());
            }
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            // SAFETY: our reservation.
            unsafe { VirtualFree(self.base as *mut _, 0, MEM_RELEASE) };
        }
    }

    /// Every cheat is offered where the bytes are the expected ones; one
    /// function changed takes away the cheats that need it, saying which.
    #[test]
    fn a_cheat_is_offered_only_on_the_expected_code() {
        let fake = Fake::new();
        assert!(verify(fake.base).iter().all(|(_, a)| a.is_err()));
        for c in &CHECKS {
            fake.write(c.at, &bytes(c.hex));
        }
        natives::write_fake(&|at, b| fake.write(at, b));
        assert!(verify(fake.base).iter().all(|(_, a)| a.is_ok()));
        fake.write(NEXT_WEATHER + 3, &[0x90]);
        let allowed = verify(fake.base);
        for (cheat, a) in &allowed {
            if *cheat == Cheat::NextWeather {
                assert!(a.as_ref().unwrap_err().contains("next weather"));
            } else {
                assert!(a.is_ok(), "{cheat:?}");
            }
        }
        // After the loader's TLS pass (run here on the fake image, as on the
        // title: index 12): the queue function's two TLS-array loads are
        // calls to thunks now, and every cheat is still offered.
        let n = bytes(CHECKS[0].hex).len();
        // SAFETY: committed memory of ours, written above.
        let code = unsafe { std::slice::from_raw_parts_mut((fake.base + RUN_IN_PHASE) as *mut u8, n) };
        assert_eq!(victory_loader::redirect_code(code, fake.base + RUN_IN_PHASE, 12).unwrap(), 2);
        assert_ne!(code, &bytes(CHECKS[0].hex)[..]);
        fake.write(NEXT_WEATHER + 3, &bytes(&CHECKS[17].hex[6..8]));
        assert!(verify(fake.base).iter().all(|(_, a)| a.is_ok()));
        // A byte of the patched function changed elsewhere still counts.
        fake.write(RUN_IN_PHASE + 0xc, &[0x90]);
        assert!(verify(fake.base).iter().all(|(_, a)| a.as_ref().is_err_and(|w| w.contains("task queue"))));
        fake.write(RUN_IN_PHASE, &[0x90]);
        assert!(verify(fake.base).iter().all(|(_, a)| a.as_ref().is_err_and(|w| w.contains("task queue"))));
    }

    /// The bench scene on a fake image, with fake natives taking the game's
    /// call context: a spot moved to and turned to; the clock held (its
    /// game minute and, when it moves, its time set back) and let go; the
    /// densities called each held frame; the clear weather found by its
    /// hash and set back when the game moves it on.
    #[test]
    fn the_bench_scene_moves_turns_and_holds() {
        let fake = Fake::new();
        let b = fake.base;
        let fake_native = |at: usize, name: &'static str, code: &[u8]| {
            fake.write(at, code);
            natives::set_verified(b, name, b + at);
        };
        let imm = |v: u64| v.to_le_bytes();
        // The player (0x11, 0x22), its position and heading: blocks of ours.
        let mut position = Box::new([10.0f32, 20.0, 30.0, 0.0]);
        let pos = position.as_mut_ptr() as u64;
        let mut heading = Box::new(0.5f32);
        let hp = &mut *heading as *mut f32 as u64;
        fake_native(
            0x5000,
            natives::PLAYER_PED_ID,
            &[0x48, 0x8b, 0x41, 0x08, 0x48, 0xc7, 0x00, 0x11, 0, 0, 0, 0x48, 0xc7, 0x40, 0x08, 0x22, 0, 0, 0, 0xc3],
        );
        let mut get_pos = vec![0x48, 0xb8];
        get_pos.extend(imm(pos));
        get_pos.extend([0xc5, 0xf8, 0x10, 0x00, 0x48, 0x8b, 0x41, 0x08, 0xc5, 0xf8, 0x11, 0x00, 0xc3]);
        fake_native(0x5100, natives::GET_ENTITY_COORDS, &get_pos);
        let mut set_pos = vec![0x48, 0x8b, 0x01, 0xc5, 0xf8, 0x10, 0x40, 0x10, 0x48, 0xb8];
        set_pos.extend(imm(pos));
        set_pos.extend([0xc5, 0xf8, 0x11, 0x00, 0xc3]);
        fake_native(0x5200, natives::SET_ENTITY_COORDS, &set_pos);
        // mov rax, heading ; mov eax, [rax] ; mov rdx, [rcx+8] ; mov [rdx], rax
        let mut get_heading = vec![0x48, 0xb8];
        get_heading.extend(imm(hp));
        get_heading.extend([0x8b, 0x00, 0x48, 0x8b, 0x51, 0x08, 0x48, 0x89, 0x02, 0xc3]);
        fake_native(0x5300, natives::GET_ENTITY_HEADING, &get_heading);
        // mov rax, [rcx] ; mov eax, [rax+0x10] ; mov rdx, heading ; mov [rdx], eax
        let mut set_heading = vec![0x48, 0x8b, 0x01, 0x8b, 0x40, 0x10, 0x48, 0xba];
        set_heading.extend(imm(hp));
        set_heading.extend([0x89, 0x02, 0xc3]);
        fake_native(0x5400, natives::SET_ENTITY_HEADING, &set_heading);

        fake.write(PLAYER_VEHICLE, &0u64.to_le_bytes());
        let spot = feed::BenchSpot { name: "spot1".to_owned(), at: [1.0, 2.0, 3.0], heading: 2.5 };
        let text = go_to_bench_spot(b, &spot).unwrap();
        assert!(text.starts_with("At spot1: moved to x 1.0, y 2.0, z 3.0 (0.0 m from the spot), heading 2.500 rad"), "{text}");
        // SAFETY: our boxes, which the fake natives wrote.
        unsafe {
            assert_eq!(std::ptr::read_volatile(pos as *const [f32; 3]), [1.0, 2.0, 3.0]);
            assert_eq!(std::ptr::read_volatile(hp as *const f32), 2.5);
        }
        assert!(go_to_bench_spot(b, &feed::BenchSpot { heading: f32::NAN, ..spot.clone() }).is_err());
        assert!((heading_gap(0.1, std::f32::consts::TAU - 0.1) - 0.2).abs() < 1e-5);
        assert!(heading_gap(3.0, 3.0) < 1e-6);
        assert_eq!(string_hash("CLEAR"), 0x36a8_3d84);
        assert_eq!(string_hash("extrasunny"), 0x97aa_0a79);

        // The clock: the game minute's set writes its global, the clock's
        // set the hours and minutes.
        let mut set_minute = vec![0x48, 0x8b, 0x01, 0x8b, 0x00, 0x48, 0xba];
        set_minute.extend(imm((b + natives::GAME_MINUTE) as u64));
        set_minute.extend([0x89, 0x02, 0xc3]);
        fake_native(0x5500, natives::SET_MILLISECONDS_PER_GAME_MINUTE, &set_minute);
        let mut set_clock = vec![0x48, 0x8b, 0x01, 0x8b, 0x10, 0x8b, 0x48, 0x08, 0x48, 0xb8];
        set_clock.extend(imm((b + CLOCK_TIME) as u64));
        set_clock.extend([0x89, 0x10, 0x89, 0x48, 0x04, 0xc3]);
        fake_native(0x5600, natives::SET_CLOCK_TIME, &set_clock);
        fake.write(natives::GAME_MINUTE, &5000u32.to_le_bytes());
        fake.write(CLOCK_TIME, &[8, 0, 0, 0, 30, 0, 0, 0, 0, 0, 0, 0]);
        assert!(freeze_clock(b, true).unwrap().starts_with("On: the clock is held at 08:30:00"));
        assert_eq!(game_minute(b), Some(FROZEN_MINUTE));
        assert!(HOLDING.load(Relaxed) && feed::held(Cheat::FreezeClock(false)));
        fake.write(CLOCK_TIME, &[9, 0, 0, 0, 1, 0, 0, 0]);
        fake.write(natives::GAME_MINUTE, &2000u32.to_le_bytes());
        hold_tick(b);
        assert_eq!((clock_now(b).map(|t| [t[0], t[1]]), game_minute(b)), (Some([8, 30]), Some(FROZEN_MINUTE)));
        assert_eq!(freeze_clock(b, false).unwrap(), "Off: the clock runs again (a game minute lasts 5000 ms).");
        assert!(!HOLDING.load(Relaxed) && !feed::held(Cheat::FreezeClock(false)));

        // The densities: each per-frame fake counts its calls; the caps'
        // sets store their float into the caps, the resets 1.0.
        let mut calls = Box::new([0u64; 6]);
        for (i, name) in natives::DENSITY_FRAME.into_iter().enumerate() {
            let mut count = vec![0x48, 0xb8];
            count.extend(imm(&mut calls[i] as *mut u64 as u64));
            count.extend([0x48, 0xff, 0x00, 0xc3]);
            fake_native(0x5700 + i * 0x40, name, &count);
        }
        for (i, (name, cap)) in [
            (natives::SET_RANDOM_VEHICLE_DENSITY, natives::RANDOM_VEHICLE_CAP),
            (natives::SET_PARKED_VEHICLE_DENSITY, natives::PARKED_VEHICLE_CAP),
        ]
        .into_iter()
        .enumerate()
        {
            // mov rax, [rcx] ; mov eax, [rax] ; mov rdx, cap ; mov [rdx], eax
            let mut set = vec![0x48, 0x8b, 0x01, 0x8b, 0x00, 0x48, 0xba];
            set.extend(imm((b + cap) as u64));
            set.extend([0x89, 0x02, 0xc3]);
            fake_native(0x5b00 + i * 0x40, name, &set);
        }
        for (i, (name, cap)) in [
            (natives::RESET_RANDOM_VEHICLE_DENSITY, natives::RANDOM_VEHICLE_CAP),
            (natives::RESET_PARKED_VEHICLE_DENSITY, natives::PARKED_VEHICLE_CAP),
        ]
        .into_iter()
        .enumerate()
        {
            // mov rax, cap ; mov dword [rax], 1.0
            let mut reset = vec![0x48, 0xb8];
            reset.extend(imm((b + cap) as u64));
            reset.extend([0xc7, 0x00, 0x00, 0x00, 0x80, 0x3f, 0xc3]);
            fake_native(0x5c00 + i * 0x40, name, &reset);
        }
        fake.write(natives::RANDOM_VEHICLE_CAP, &0.5f32.to_le_bytes());
        fake.write(natives::PARKED_VEHICLE_CAP, &1.0f32.to_le_bytes());
        for at in natives::FRAME_DENSITIES {
            fake.write(at, &1.0f32.to_le_bytes());
        }
        // The wanted level's most: a fake that stores its level; no player
        // here, so no clearing.
        // mov rax, most ; mov [rax], ecx ; ret
        let mut most = vec![0x48, 0xb8];
        most.extend(imm((b + WANTED_MAX) as u64));
        most.extend([0x89, 0x08, 0xc3]);
        fake.write(WANTED_SET_MAX, &most);
        fake.write(WANTED_MAX, &5u32.to_le_bytes());
        fake.write(PLAYER_PED, &0u64.to_le_bytes());
        assert!(no_traffic(b, true).unwrap().starts_with("On: the vehicles' density caps 0 (random and parked, were 0.50/1.00)"));
        assert_eq!(peek(b + WANTED_MAX, 4), Some(0));
        assert_eq!(vehicle_caps(b), Some((0.0, 0.0)));
        assert!(FRAME_STORES.load(Relaxed));
        // The per-frame stores (what the task-queue hook does at each
        // call), on this fake image.
        store_frame_densities(b);
        for at in natives::FRAME_DENSITIES {
            assert_eq!(peek(b + at, 4), Some(0), "{at:#x}");
        }
        // A script set the cap back: the frame sets it again.
        fake.write(natives::RANDOM_VEHICLE_CAP, &1.0f32.to_le_bytes());
        hold_tick(b);
        hold_tick(b);
        assert_eq!(vehicle_caps(b), Some((0.0, 0.0)));
        assert!(no_traffic(b, false).unwrap().starts_with("Off: the vehicles' density caps back to 0.50/1.00"));
        assert_eq!(peek(b + WANTED_MAX, 4), Some(5));
        assert!(!FRAME_STORES.load(Relaxed));
        hold_tick(b);
        // SAFETY: our box, which the fakes wrote.
        assert_eq!(unsafe { std::ptr::read_volatile(&*calls) }, [3; 6]);
        // Caps that were the resets' own: put back by the resets.
        assert_eq!(caps_to_restore((1.0, 1.0)), None);
        assert_eq!(caps_to_restore((f32::NAN, 1.0)), None);
        assert_eq!(caps_to_restore((0.2, 1.0)), Some((0.2, 1.0)));
        no_traffic(b, true).unwrap();
        fake.write(natives::RANDOM_VEHICLE_CAP, &0.0f32.to_le_bytes());
        no_traffic(b, false).unwrap();
        assert_eq!(vehicle_caps(b), Some((0.5, 1.0)));

        // The weather: the game's 168 types by their names' hashes; the
        // fake persist writes the type from, to and held; its release -1.
        let mut types = vec![0u8; feed::WEATHER_NAMES.len() * natives::WEATHER_TYPE_SIZE];
        for (i, name) in feed::WEATHER_NAMES.iter().enumerate() {
            types[i * natives::WEATHER_TYPE_SIZE..][..4].copy_from_slice(&string_hash(name).to_le_bytes());
        }
        fake.write(natives::WEATHER_TYPES, &imm(types.as_ptr() as u64));
        fake.write(natives::WEATHER_TYPE_COUNT, &(feed::WEATHER_NAMES.len() as u32).to_le_bytes());
        let live = weather_types(b);
        assert_eq!(live.len(), 168);
        assert_eq!((live[1], live[48], live[52]), (0x614a_1f91, 0x9387_4ce2, 0x065b_91ae));
        assert_eq!(weather_name(&live, 52), Some("AM_Sunny_W"));
        // mov rax, held ; mov [rax], ecx ; mov rax, from ; mov [rax], ecx ;
        // mov [rax+4], ecx
        let mut persist = vec![0x48, 0xb8];
        persist.extend(imm((b + WEATHER_PERSIST) as u64));
        persist.extend([0x89, 0x08, 0x48, 0xb8]);
        persist.extend(imm((b + WEATHER_FROM) as u64));
        persist.extend([0x89, 0x08, 0x89, 0x48, 0x04, 0xc3]);
        fake.write(WEATHER_SET_PERSIST, &persist);
        let mut release = vec![0x48, 0xb8];
        release.extend(imm((b + WEATHER_PERSIST) as u64));
        release.extend([0xc7, 0x00, 0xff, 0xff, 0xff, 0xff, 0xc3]);
        fake.write(WEATHER_CLEAR_PERSIST, &release);
        // Winter, blending AM_Sunny_W to AM_HighPressure_W: the winter clear sky.
        fake.write(WEATHER_FROM, &[52, 0, 0, 0, 48, 0, 0, 0]);
        fake.write(WEATHER_PERSIST, &(-1i32).to_le_bytes());
        assert_eq!(
            weather_clear(b, true).unwrap(),
            "On: weather 52 AM_Sunny_W / 48 AM_HighPressure_W -> 50 AM_Clear_W, held there by the game."
        );
        // A script let it go: the frame holds it again.
        fake.write(WEATHER_PERSIST, &(-1i32).to_le_bytes());
        hold_tick(b);
        assert_eq!(weather_held(b), Some(50));
        weather_clear(b, false).unwrap();
        assert_eq!(weather_held(b), Some(-1));
        assert!(!HOLDING.load(Relaxed));
        // Other seasons and none: their own clear sky, else the plain AM_Clear.
        assert_eq!(pick_clear(&live, Some(usize::from(feed::weather_index("AM_Rain_Sp").unwrap()))), Some(("AM_Clear_Sp".to_owned(), 66)));
        assert_eq!(pick_clear(&live, Some(usize::from(feed::weather_index("AM_Fog_Au").unwrap()))), Some(("AM_Clear_Au".to_owned(), 121)));
        assert_eq!(pick_clear(&live, Some(4)), Some(("AM_Clear".to_owned(), 19)));
        assert_eq!(pick_clear(&live, None), Some(("AM_Clear".to_owned(), 19)));
        // Any type by index, held; one past the list refused.
        assert!(weather_type(b, 48).unwrap().ends_with("-> 48 AM_HighPressure_W, held there by the game."));
        assert_eq!(weather_held(b), Some(48));
        assert!(weather_type(b, 168).is_err());
        weather_clear(b, false).unwrap();
        // No clear type at all: refused, nothing held.
        for i in 0..feed::WEATHER_NAMES.len() {
            types[i * natives::WEATHER_TYPE_SIZE..][..4].copy_from_slice(&0x3333u32.to_le_bytes());
        }
        assert!(weather_clear(b, true).is_err());
        assert!(!HOLDING.load(Relaxed));
        drop((position, heading, calls, types));
    }

    /// No traffic's clearing on fake pools: only the world's own (kind 1-5,
    /// no script owner), near the player, never the player or a kept
    /// vehicle, nor a slot that is not live.
    #[test]
    fn the_clearing_takes_only_the_worlds_own_near_the_player() {
        let fake = Fake::new();
        let b = fake.base;
        let imm = |v: u64| v.to_le_bytes();
        // An entity: +0x70 x, y, z (cells 0), +0x9c its id, +0xe8 its kind.
        let entity = |kind: u32, x: f32| {
            let mut e = vec![0u8; 0x100];
            e[0x70..0x74].copy_from_slice(&x.to_le_bytes());
            // A vehicle's id (type 2 in bits 17-21); peds ignore it here.
            e[0x9c..0xa0].copy_from_slice(&(0x4_0000u32 | kind).to_le_bytes());
            e[0xe8..0xec].copy_from_slice(&(kind << 18).to_le_bytes());
            e
        };
        // A pool of `entities` (0x100 each), the live ones' words 0x3.
        let pool = |entities: &[Vec<u8>], live: &[bool]| {
            let items: Vec<u8> = entities.concat();
            let words: Vec<u8> = live.iter().flat_map(|l| if *l { 0x3u32 } else { 0x1 }.to_le_bytes()).collect();
            let mut header = vec![0u8; 0x38];
            header[0x8..0xc].copy_from_slice(&0x100u32.to_le_bytes());
            header[0xc..0x10].copy_from_slice(&(entities.len() as u32).to_le_bytes());
            header[0x30..0x34].copy_from_slice(&0x3u32.to_le_bytes());
            (items, words, header)
        };
        let vehicles = [entity(1, 10.0), entity(7, 10.0), entity(1, 1000.0), entity(1, 10.0), entity(1, 10.0)];
        let (v_items, v_words, mut v_header) = pool(&vehicles, &[true, true, true, true, false]);
        v_header[0..8].copy_from_slice(&imm(v_items.as_ptr() as u64));
        v_header[0x28..0x30].copy_from_slice(&imm(v_words.as_ptr() as u64));
        let peds = [entity(1, 0.0), entity(3, 20.0), entity(6, 20.0)];
        let (p_items, p_words, mut p_header) = pool(&peds, &[true, true, true]);
        p_header[0..8].copy_from_slice(&imm(p_items.as_ptr() as u64));
        p_header[0x28..0x30].copy_from_slice(&imm(p_words.as_ptr() as u64));
        fake.write(VEHICLE_POOL, &imm(v_header.as_ptr() as u64));
        fake.write(PED_POOL, &imm(p_header.as_ptr() as u64));
        assert_eq!(pool_live(b, VEHICLE_POOL).len(), 4);
        // No owner, no kept occupant, every ped deletable; the deletes count.
        fake.write(SCRIPT_OWNER, &[0x31, 0xc0, 0xc3]);
        fake.write(VEHICLE_KEPT_OCCUPANT, &[0x31, 0xc0, 0xc3]);
        fake.write(PED_DELETABLE, &[0xb0, 0x01, 0xc3]);
        // Every vehicle's component: a block of ours, not queued yet; the
        // ring: 64 entries, empty.
        let component = vec![0u8; 0x700];
        let mut get = vec![0x48, 0xb8];
        get.extend(imm(component.as_ptr() as u64));
        get.push(0xc3);
        fake.write(VEHICLE_COMPONENT, &get);
        fake.write(DELETE_QUEUE, &64u32.to_le_bytes());
        fake.write(DELETE_QUEUE + 0x10, &[0; 8]);
        let mut counts = Box::new([0u64; 2]);
        for (i, at) in [VEHICLE_DELETE, PED_DELETE].into_iter().enumerate() {
            let mut count = vec![0x48, 0xb8];
            count.extend(imm(&mut counts[i] as *mut u64 as u64));
            count.extend([0x48, 0xff, 0x00, 0xc3]);
            fake.write(at, &count);
        }
        let player = p_items.as_ptr() as usize;
        let kept = v_items.as_ptr() as usize + 3 * 0x100;
        assert_eq!(delete_queue_room(b), Some(64));
        assert_eq!(clear_around(b, player, [kept, 0]), (1, 1));
        // SAFETY: our box, which the fakes wrote.
        assert_eq!(unsafe { std::ptr::read_volatile(&*counts) }, [1, 1]);
        // Again: the queued vehicle and the deleted ped (both still in the
        // fake pools) are not tried twice.
        assert_eq!(clear_around(b, player, [kept, 0]), (0, 0));
        assert_eq!(unsafe { std::ptr::read_volatile(&*counts) }, [1, 1]);
        // A full ring takes nothing more.
        fake.write(DELETE_QUEUE + 0x10, &60u32.to_le_bytes());
        assert_eq!(delete_queue_room(b), Some(4));
        assert_eq!(entity_position(player + 0x100), Some([20.0, 0.0, 0.0]));
        drop((v_items, v_words, v_header, p_items, p_words, p_header, counts, component));
    }

    /// The game's own image (`VICTORY_TITLE_EXE`), mapped read only as in
    /// `title_natives`' test: every function the tab compares is there as
    /// expected, so every cheat is offered. Run by hand:
    /// `cargo test -p victory-hle --lib the_game_image_has -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_game_image_has_the_cheats_code() {
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
        let path = std::env::var("VICTORY_TITLE_EXE").expect("VICTORY_TITLE_EXE: the path of game_scarlett_master.exe");
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // SAFETY: maps the file as a read-only image resource.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_IMAGE_RESOURCE) };
        assert!(!module.is_null());
        let base = module as usize & !0xffff;
        for (cheat, allowed) in verify(base) {
            println!("{}: {allowed:?}", cheat.label());
            assert!(allowed.is_ok(), "{cheat:?}");
        }
        assert!(GATE_OK.load(Relaxed));
        // SAFETY: our mapping.
        unsafe { FreeLibrary(module) };
    }

    /// The title's thread-local block is `tls[index]` (the loader's index,
    /// not the image's `_tls_index`): a thread has the game's queues when
    /// that block is initialised and its table at +0x1400 has queue 4.
    #[test]
    fn a_thread_has_the_games_queues_by_the_redirected_block() {
        let mut queues = [0usize; 8];
        let mut block = vec![0u8; 0x1408];
        let mut tls = [0usize; 16];
        block[8] = 1;
        block[0x1400..0x1408].copy_from_slice(&(queues.as_ptr() as usize).to_le_bytes());
        tls[12] = block.as_ptr() as usize;
        assert!(!block_has_queues(tls.as_ptr() as usize, 12, None));
        queues[PHASE as usize] = 0x1234;
        assert!(block_has_queues(std::hint::black_box(tls.as_ptr() as usize), 12, None));
        // Not the block at the image's own (zeroed) _tls_index.
        assert!(!block_has_queues(tls.as_ptr() as usize, 0, None));
        block[8] = 0;
        assert!(!block_has_queues(std::hint::black_box(tls.as_ptr() as usize), 12, None));
        std::hint::black_box((&mut queues, &mut tls));
    }

    /// A cheat goes to the game's queue function as a closure whose
    /// function, given the capture, makes it with the game's functions and
    /// says what it read back. On the fake image: a queue function that
    /// runs the closure at once (`mov rcx, [rdx] ; jmp [rdx+8]`), a "weather
    /// step" that writes the two weather types, a wanted level component.
    #[test]
    fn a_queued_cheat_runs_the_games_function_and_reads_back() {
        let fake = Fake::new();
        let b = fake.base;
        fake.write(RUN_IN_PHASE, &[0x48, 0x8b, 0x0a, 0xff, 0x62, 0x08]);
        // mov rax, imm64 ; mov dword [rax], 7 ; mov dword [rax+4], 8 ; ret
        let mut step = vec![0x48, 0xb8];
        step.extend(((b + WEATHER_FROM) as u64).to_le_bytes());
        step.extend([0xc7, 0x00, 7, 0, 0, 0, 0xc7, 0x40, 0x04, 8, 0, 0, 0, 0xc3]);
        fake.write(NEXT_WEATHER, &step);
        fake.write(WEATHER_FROM, &[3, 0, 0, 0, 3, 0, 0, 0]);
        BASE.store(b, Relaxed);
        queue(b, Cheat::NextWeather);
        let done = feed::last_cheat_outcome(Cheat::NextWeather);
        assert_eq!(done, Some((Outcome::Applied, "Weather types 3/3 -> 7/8 (blended from/to).".to_owned())));

        // The clock: a "move on" that writes the hour it is given (rcx) and
        // zero minutes; the hour goes through the closure's capture.
        let mut advance = vec![0x48, 0xb8];
        advance.extend(((b + CLOCK_TIME) as u64).to_le_bytes());
        advance.extend([0x89, 0x08, 0xc7, 0x40, 0x04, 0, 0, 0, 0, 0xc3]);
        fake.write(ADVANCE_CLOCK, &advance);
        fake.write(CLOCK_TIME, &[14, 0, 0, 0, 37, 0, 0, 0]);
        queue(b, Cheat::SetHour(21));
        assert_eq!(feed::last_cheat_outcome(Cheat::SetHour(0)), Some((Outcome::Applied, "Clock 14:37 -> 21:00.".to_owned())));

        // No player yet: the others say so and call nothing.
        fake.write(PLAYER_PED, &[0; 8]);
        queue(b, Cheat::ClearWanted);
        assert_eq!(feed::last_cheat_outcome(Cheat::ClearWanted).map(|d| d.0), Some(Outcome::Refused));

        // A player whose wanted level the "raise" moves from 2 to 3: the
        // component function returns a block of ours, the raise writes it.
        let mut component = vec![0u8; WANTED_LEVEL + 4];
        component[WANTED_LEVEL..].copy_from_slice(&2i32.to_le_bytes());
        let ped = vec![0u8; 0x100];
        fake.write(PLAYER_PED, &(ped.as_ptr() as u64).to_le_bytes());
        // mov rax, imm64 ; ret
        let mut of = vec![0x48, 0xb8];
        of.extend((component.as_ptr() as u64).to_le_bytes());
        of.push(0xc3);
        fake.write(WANTED_OF, &of);
        // mov rax, imm64 ; mov dword [rax + 0x5f2c], 3 ; ret
        let mut up = vec![0x48, 0xb8];
        up.extend((component.as_ptr() as u64).to_le_bytes());
        up.extend([0xc7, 0x80]);
        up.extend((WANTED_LEVEL as u32).to_le_bytes());
        up.extend([3, 0, 0, 0, 0xc3]);
        fake.write(WANTED_UP, &up);
        queue(b, Cheat::WantedUp);
        assert_eq!(feed::last_cheat_outcome(Cheat::WantedUp), Some((Outcome::Applied, "Wanted level 2 -> 3.".to_owned())));

        // A cheat vehicle: a "lookup" that writes model index 0x1234, a
        // "spawner" that takes one slot of the pool (+0x10 up by one).
        fake.write(MODEL_LOOKUP, &[0xc7, 0x02, 0x34, 0x12, 0, 0, 0x31, 0xc0, 0xc3]);
        let mut pool = vec![0u8; 0x20];
        pool[0xc] = 100;
        pool[0x10] = 10;
        fake.write(SPAWN_POOL, &(pool.as_ptr() as u64).to_le_bytes());
        let mut spawn = vec![0x48, 0xb8];
        spawn.extend((pool.as_ptr() as u64 + 0x10).to_le_bytes());
        spawn.extend([0xff, 0x00, 0xc3]);
        fake.write(SPAWN_VEHICLE, &spawn);
        queue(b, Cheat::SpawnVehicle(1));
        assert_eq!(
            feed::last_cheat_outcome(Cheat::SpawnVehicle(0)),
            Some((
                Outcome::Applied,
                "Spawned cheat vehicle 8 (model 0x3b9b283a5603d341, index 4660) in front of you: the pool's free slots 90 -> 89.".to_owned()
            ))
        );
        // A full pool: refused before the spawner.
        pool[0x10] = 97;
        queue(b, Cheat::SpawnVehicle(1));
        assert_eq!(feed::last_cheat_outcome(Cheat::SpawnVehicle(0)).map(|d| d.0), Some(Outcome::Refused));
        // SAFETY: our vector (the fake spawner was not called).
        assert_eq!(unsafe { std::ptr::read_volatile(&pool[0x10]) }, 97);

        // Cash: an inventory whose vtable slot 1 gives id 77; a "cash count"
        // that reads a value of ours for the first area; a "grant" that adds
        // 5000 to it and gives transaction id 1; two packages, one of them
        // cash only.
        let mut cash = Box::new(1000i64);
        let id_fn = 0x2000;
        fake.write(id_fn, &[0xb8, 77, 0, 0, 0, 0xc3]);
        let vtable = vec![0usize, b + id_fn];
        let inventory = vec![vtable.as_ptr() as usize];
        let mut get = vec![0x48, 0xb8];
        get.extend((inventory.as_ptr() as u64).to_le_bytes());
        get.push(0xc3);
        fake.write(PLAYER_INVENTORY, &get);
        let mut count = vec![0x31, 0xc0, 0x81, 0xfa];
        count.extend(CASH_AREAS[0].to_le_bytes());
        count.extend([0x75, 0x0d, 0x48, 0xb8]);
        count.extend((&*cash as *const i64 as u64).to_le_bytes());
        count.extend([0x48, 0x8b, 0x00, 0xc3]);
        fake.write(CASH_IN, &count);
        let mut grant = vec![0x48, 0xb8];
        grant.extend((&mut *cash as *mut i64 as u64).to_le_bytes());
        grant.extend([0x48, 0x81, 0x00]);
        grant.extend(5000u32.to_le_bytes());
        grant.extend([0xc7, 0x02, 1, 0, 0, 0, 0xc3]);
        fake.write(GRANT_REWARD, &grant);
        fake.write(NO_TRANSACTION, &[0; 4]);
        let output = |item: u32| {
            let mut o = vec![0u8; 0x30];
            o[..4].copy_from_slice(&item.to_le_bytes());
            o[4..8].copy_from_slice(&CASH_AREAS[0].to_le_bytes());
            o[8..12].copy_from_slice(&5000u32.to_le_bytes());
            o
        };
        let outputs = [output(CASH_ITEM), output(0x1234)];
        let mut entries = vec![0u8; 2 * 0x70];
        for (i, o) in outputs.iter().enumerate() {
            let e = &mut entries[i * 0x70..];
            e[..4].copy_from_slice(&(0x10 * (i as u32 + 1)).to_le_bytes());
            e[0x20..0x28].copy_from_slice(&(o.as_ptr() as u64).to_le_bytes());
            e[0x28] = 1;
        }
        let mut table = vec![0u8; 0x28];
        table[0x18..0x20].copy_from_slice(&(entries.as_ptr() as u64).to_le_bytes());
        table[0x20] = 2;
        fake.write(REWARD_PACKAGES, &(table.as_ptr() as u64).to_le_bytes());
        assert_eq!(cash_packages(b), vec![CashPackage { id: 0x10, amount: 5000, area: CASH_AREAS[0] }]);
        queue(b, Cheat::AddCash);
        assert_eq!(
            feed::last_cheat_outcome(Cheat::AddCash),
            Some((
                Outcome::Applied,
                "Cash $1,000 -> $101,000 (+$100,000): 20 of 20 x the game's cash reward 0x00000010 ($5,000 each, area 0x96f2de61).".to_owned()
            ))
        );
        // SAFETY: our box, written by the fake grant.
        assert_eq!(unsafe { std::ptr::read_volatile(&*cash) }, 101_000);

        // The natives, as fake handlers taking the game's call context
        // (rcx: +0 the slots, +8 the result): the clock's set writes the
        // hours and minutes of its slots, its get gives the hours; the
        // player's handle is (0x11, 0x22); the position is a block of ours
        // the set writes from its slots 2 and 3, the get gives.
        let mut position = Box::new([10.0f32, 20.0, 30.0, 0.0]);
        let pos = position.as_mut_ptr() as u64;
        let fake_native = |at: usize, name: &'static str, code: &[u8]| {
            fake.write(at, code);
            natives::set_verified(b, name, b + at);
        };
        let mut set_clock = vec![0x48, 0x8b, 0x01, 0x8b, 0x10, 0x8b, 0x48, 0x08, 0x48, 0xb8];
        set_clock.extend(((b + CLOCK_TIME) as u64).to_le_bytes());
        set_clock.extend([0x89, 0x10, 0x89, 0x48, 0x04, 0xc3]);
        fake_native(0x3000, natives::SET_CLOCK_TIME, &set_clock);
        let mut get_hours = vec![0x48, 0xb8];
        get_hours.extend(((b + CLOCK_TIME) as u64).to_le_bytes());
        get_hours.extend([0x8b, 0x00, 0x48, 0x8b, 0x51, 0x08, 0x48, 0x98, 0x48, 0x89, 0x02, 0xc3]);
        fake_native(0x3100, natives::GET_CLOCK_HOURS, &get_hours);
        fake_native(
            0x3200,
            natives::PLAYER_PED_ID,
            &[0x48, 0x8b, 0x41, 0x08, 0x48, 0xc7, 0x00, 0x11, 0, 0, 0, 0x48, 0xc7, 0x40, 0x08, 0x22, 0, 0, 0, 0xc3],
        );
        let mut get_pos = vec![0x48, 0xb8];
        get_pos.extend(pos.to_le_bytes());
        get_pos.extend([0xc5, 0xf8, 0x10, 0x00, 0x48, 0x8b, 0x41, 0x08, 0xc5, 0xf8, 0x11, 0x00, 0xc3]);
        fake_native(0x3300, natives::GET_ENTITY_COORDS, &get_pos);
        let mut set_pos = vec![0x48, 0x8b, 0x01, 0xc5, 0xf8, 0x10, 0x40, 0x10, 0x48, 0xb8];
        set_pos.extend(pos.to_le_bytes());
        set_pos.extend([0xc5, 0xf8, 0x11, 0x00, 0xc3]);
        fake_native(0x3400, natives::SET_ENTITY_COORDS, &set_pos);

        fake.write(CLOCK_TIME, &[3, 0, 0, 0, 15, 0, 0, 0]);
        queue(b, Cheat::NativeClock(19));
        assert_eq!(
            feed::last_cheat_outcome(Cheat::NativeClock(0)),
            Some((Outcome::Applied, "Clock 03:15 -> 19:00 by the script native SET_CLOCK_TIME; GET_CLOCK_HOURS says 19.".to_owned()))
        );
        queue(b, Cheat::GoToSpot);
        assert_eq!(feed::last_cheat_outcome(Cheat::GoToSpot), Some((Outcome::Refused, "No spot saved yet: Save spot first.".to_owned())));
        queue(b, Cheat::SaveSpot);
        assert_eq!(
            feed::last_cheat_outcome(Cheat::SaveSpot),
            Some((Outcome::Applied, "Saved x 10.0, y 20.0, z 30.0 (GET_ENTITY_COORDS of PLAYER_PED_ID).".to_owned()))
        );
        // Elsewhere now; in a vehicle: refused, not moved.
        // SAFETY: our box, which the fake natives read and write.
        unsafe { std::ptr::write_volatile(pos as *mut f32, 500.0) };
        fake.write(PLAYER_VEHICLE, &1u64.to_le_bytes());
        queue(b, Cheat::GoToSpot);
        assert_eq!(feed::last_cheat_outcome(Cheat::GoToSpot).map(|d| d.0), Some(Outcome::Refused));
        // SAFETY: as above.
        assert_eq!(unsafe { std::ptr::read_volatile(pos as *const f32) }, 500.0);
        fake.write(PLAYER_VEHICLE, &0u64.to_le_bytes());
        queue(b, Cheat::GoToSpot);
        assert_eq!(
            feed::last_cheat_outcome(Cheat::GoToSpot),
            Some((Outcome::Applied, "Moved from x 500.0, y 20.0, z 30.0 to x 10.0, y 20.0, z 30.0 (0.0 m from the saved spot).".to_owned()))
        );
        drop((ped, component, pool, vtable, inventory, outputs, entries, table, position));
    }
}
