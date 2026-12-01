//! The game's script natives: the RAGE script command handlers its mission
//! scripts call (an entity's position, the clock, ...), found by their hash
//! and called by the Cheats tab (`title_cheats`) on the game's update.
//!
//! What a handler is in this build (1.0.2.1), read from the code of all of
//! them (6,821; for example `+0x3e85810`, `+0x4504480`, `+0x3c09d00`):
//!
//! - It takes one pointer (rcx), a call context: +0 the arguments, 8-byte
//!   slots; +8 where the result goes; +0x10 a signed count (i32). No handler
//!   reads anything else of it (every access through the context register in
//!   all 6,821 was at +0, +8 or +0x10).
//! - It starts with `cmp dword [rcx+0x10], 0 ; js`. With a negative count it
//!   first writes its own 64-bit hash into the first argument slot
//!   (`mov rax, [ctx] ; mov rcx, imm64 ; mov [rax], rcx`), then runs anyway:
//!   [`call`] always passes the number of slots, never a negative count.
//! - Its body takes the script command lock (`+0x4b40` on `[+0xaad44e0]`,
//!   released by its tail jump to `+0x4d9dab0`), reads its arguments, calls
//!   the command and writes the result. An integer, a bool (a dword, nonzero
//!   is true) and a float take one slot each (the low 4 bytes); an entity
//!   handle and a vector (x, y, z, w floats) take two slots, 16 bytes read
//!   with one `vmovups`. A result is written the same way at +8: an integer
//!   widened to 8 bytes (`cdqe`), a handle or a vector 16 bytes.
//! - No handler reads the thread-local block (no `gs:` load), and none of the
//!   five below reaches the script thread's context (TLS +0x1478) within four
//!   calls: they need no script thread of the game's, only its update thread
//!   (the lock reads the title's thread-local block).
//! - The hash is nowhere else in the image, and no pointer, offset or xor of
//!   a handler is either: how the game registers them was not found
//!   statically (at run time, presumably). They are found as the game's own
//!   exception table (.pdata) lists its functions: one whose first 0x44 bytes
//!   have that compare, followed (at once or after a 3-byte `mov`) by `js`,
//!   whose target loads a 64-bit constant (`mov r64, imm64`) within 0x28
//!   bytes, is a handler, the constant its hash. In this build: 6,821
//!   functions, 6,820 hashes; one hash names two functions and is left out:
//!   6,819 resolve ([`scan`]).
//!
//! The way handlers are found, and the hash/name pairs of [`NAMES`], come
//! from GamingCommunityCC/gta6-offsets-dumper (GPL-3.0-or-later,
//! `src/natives.rs`); this code is our own. The names are that project's
//! labels, not checked against the game's code unless [`USED`] says so.
//!
//! The natives the Cheats tab calls ([`USED`]) are compared at load, all of
//! their bytes (the layout of their arguments is read from them) and the
//! start of the game functions they call, as the loader left them
//! (`victory_loader::same_code`); and their hash must resolve to that very
//! function. One that differs is not offered (the tab says which).
//!
//! | native | handler | what it does (read from the code) |
//! |---|---|---|
//! | `PLAYER_PED_ID` | `+0x4504480` | the handle (16 bytes) of the player's ped `[+0xab56e38]` (`+0x5172940`, made by `+0x2a6520(&out, ped, 2)`), zero without one |
//! | `GET_ENTITY_COORDS` | `+0x3c09d00` | (handle, bool) -> the entity's position (16 bytes, x y z w) from its matrix +0x70 (`+0x350100`; the bool: when false, a ped's vehicle's) |
//! | `SET_ENTITY_COORDS` (our label) | `+0x3c13760` | (handle, vector, 4 bools, float) -> `+0x5c30260` -> `+0x5c302b0` -> `+0x5c30320`: refuses x or y beyond ±32768, finds the ground when z <= -200, keeps the heading (FLT_MAX), and moves a ped with `+0x59bf440` (by type +0x30 = 3; other types other ways) |
//! | `SET_CLOCK_TIME` | `+0x3cd69a0` | (hours, minutes, seconds, bool) -> `+0x3cde5e0` -> the set clock thunk `+0x3013920` (`title_cheats`'s Time of day sets the clock there too) |
//! | `GET_CLOCK_HOURS` | `+0x3cd0e10` | -> `+0x3ce3130`: the clock's hours `[+0xab5cdd0]` |
//!
//! The bench scene's natives (Cheats tab, "BENCH SCENE"). Names marked
//! "ours" are our labels, not the dumper's: each was found by its code, how
//! is said. None reaches the script thread's context (TLS +0x1478) within
//! four calls (the scratch `bfs.py` walk over their direct calls).
//!
//! | native | handler | what it does (read from the code), how found |
//! |---|---|---|
//! | `GET_ENTITY_HEADING` (ours) | `+0x3c09ed0` | (handle) -> float: the entity (`+0x350170`; a ped in a vehicle: the vehicle's, `+0x350210` with false) and `atan2f(m+0x44, m+0x54)` of its matrix, made 0..2π (radians). Found as the one handler whose callee calls `atan2f` on the matrix rows, next to `GET_ENTITY_COORDS` |
//! | `SET_ENTITY_HEADING` (ours) | `+0x3c13b80` | (handle, float) -> `+0x3c27550`: the heading (radians) wrapped to ±π; a ped (+0x30 = 3) turned by `+0x1a3a160`, other entities by their vtable +0x180. Found as the (handle, float) handler whose command wraps by ±π / 2π and turns peds like `SET_ENTITY_COORDS` moves them |
//! | `SET_MILLISECONDS_PER_GAME_MINUTE` | `+0x3cd7780` | (int) -> `+0x30138d0`: the game minute's length `[+0x7f028e4]` (0 ignored), which `+0x10344a0` divides by the time scale `[+0xab49e78]`; its reset native passes 5000 |
//! | `SET_CURR_WEATHER_STATE` | `+0x3e92010` | (hash, hash, float, bool) -> `+0x3e95200`: both hashes looked up in the weather types (`+0x1cd5210`: `[+0xab45eb8]`, 0x38 each, `[+0xab45e80]` of them), then `+0x2370db0` writes them as the weather blended from/to (`+0xab46190`/`+0xab46194`, what Next weather writes) and the blend |
//! | `VEHICLE_DENSITY_FRAME_1..3` (ours) | `+0x4a90fd0`, `+0x4a92940`, `+0x4a908c0` | (float) -> min of `[+0xa4a7d14]`, `[+0xa4a7d18]`, `[+0xa4a7d20]` and the value; `+0x95c700` puts all three back to 1 (per frame); `+0x513f300` multiplies `+0xa4a7d14` into the vehicle density. Found as the float natives that only clamp a global the per-frame reset restores |
//! | `PED_DENSITY_FRAME_1..3` (ours) | `+0x4bd8960`, `+0x4bdbd40`, `+0x4bdb5e0` | (float) -> `[+0x6dd5880]` = value, min of `[+0x6dd5888]`, of `[+0x6dd588c]`; `+0x62f310` puts +0x6dd5880..+0x6dd589c back to 1; `+0x4ed4f00` reads +0x6dd5880 as a ped density. Found as above, among the ped natives |
//! | `SET_ENTITY_PROOFS_ALL` | `+0x4bd82b0` | (handle, bool, level 1-6) -> `+0x4be1c20`: the ped's (`+0x526e340`) proofs, all (0x9249) or none, on layer 1 at that priority (`+0x62fb00`, kept unless a higher one is there); a ped not ready gets it later (a deferred command). The address was known (swavehub); its handler is its one caller |
//! | `SET_RANDOM_VEHICLE_DENSITY`, `RESET_RANDOM_VEHICLE_DENSITY` | `+0x4a8e170`, `+0x4a7f920` | (float) / () -> `[+0xa4a7d1c]` = value / 1.0: the cap `+0x513f300` takes the vehicle density's min with; not reset per frame. The dumper's labels, and GamingCommunityCC/gta6-offsets-dumper's table names them too |
//! | `SET_PARKED_VEHICLE_DENSITY`, `RESET_PARKED_VEHICLE_DENSITY` | `+0x4a90870`, `+0x4a7fb90` | (float) / () -> `[+0xa4a7d24]` = value / 1.0; not reset per frame. Labels as above |
//! | `SET_GAMEPLAY_CAM_HEADING_PITCH` (ours) | `+0x3cd0020` | (float, float) -> `+0x3ce3db0`: a heading request (wrapped to ±π, `+0x422ce70`) and a pitch request (`+0x422d010`) of the gameplay camera, rate 0, which its update takes. Whether the heading is the player's relative one is to be seen live (the bench pipe's `cam`) |
//! | `GET_GAMEPLAY_CAM_ROT` | `+0x3cd1fc0` | (order) -> the gameplay camera's rotation (`+0x3ce1ff0`: its frame turned into Euler angles) |
//! | `IDLE_BYTE_CANDIDATE` (ours, experimental) | `+0x3cce090` | () -> `+0x3cea980`: `[+0x92dfac0]` = 1, which `+0x3ceca30` puts back to 0 each frame and the frame's task list reads as a condition. A candidate for GTA V's per-frame INVALIDATE_IDLE_CAM, not tied to the idle camera by its code: only the bench pipe's `idle-byte` calls it |
//! | `CLEAR_PED_PROOFS` | `+0x4bd4dc0` | (handle) -> `+0x4be4460`: layer 1 back to the ped's own proofs, its priority to -1 (`+0x392ef0`). Known address, as above |
//!
//! Not found safely, left out: a gameplay camera heading/pitch native (no
//! label, and no handler could be told apart from the other camera ones by
//! its code alone), and a clock pause (the clock is held by a game minute
//! of 2^28 ms and, should it move anyway, `SET_CLOCK_TIME`).

use std::collections::HashMap;
use std::sync::Mutex;

use crate::title_cheats::{bytes, read, same_code};

/// The compare every handler starts with: `cmp dword [rcx+0x10], 0`.
const COUNT_TEST: [u8; 4] = [0x83, 0x79, 0x10, 0x00];
/// How far into a handler the compare may be (its saved registers first).
const TEST_WITHIN: usize = 0x44;
/// How far after the `js` target the hash load may be.
const HASH_WITHIN: usize = 0x28;

/// The hash of the handler whose code starts with `code` (at `at`), and
/// where its hash load is, read from its own identification path; `more`
/// reads code elsewhere (where the `js` jumps outside `code`).
fn identify(code: &[u8], at: usize, more: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<(u64, usize)> {
    let window = &code[..code.len().min(TEST_WITHIN + COUNT_TEST.len())];
    let test = window.windows(4).position(|w| w == COUNT_TEST)?;
    let after = test + COUNT_TEST.len();
    // `js` at once, or after one 3-byte instruction (`mov rsi, rcx`).
    let target = [after, after + 3].into_iter().find_map(|k| match code.get(k..k + 6)? {
        [0x78, d, ..] => Some(at + k + 2).map(|next| next.wrapping_add_signed(*d as i8 as isize)),
        [0x0f, 0x88, d @ ..] => {
            let d = i32::from_le_bytes([d[0], d[1], d[2], d[3]]);
            Some((at + k + 6).wrapping_add_signed(d as isize))
        }
        _ => None,
    })?;
    let local = target.checked_sub(at).filter(|o| o + 10 <= code.len());
    let there = match local {
        Some(o) => code[o..code.len().min(o + HASH_WITHIN + 10)].to_vec(),
        None => more(target, HASH_WITHIN + 10)?,
    };
    (0..HASH_WITHIN.min(there.len().saturating_sub(9))).find_map(|m| {
        let load = matches!(there[m], 0x48 | 0x49) && (0xb8..=0xbf).contains(&there[m + 1]);
        load.then(|| (u64::from_le_bytes(there[m + 2..m + 10].try_into().unwrap_or_default()), target + m))
    })
}

/// The handlers of an image: hash -> offset in the image.
#[derive(Clone, Debug, Default)]
pub(crate) struct Table {
    by_hash: HashMap<u64, usize>,
    /// Functions that identify themselves as handlers.
    pub(crate) functions: usize,
    /// Hashes that name more than one function (left out).
    pub(crate) ambiguous: usize,
}

impl Table {
    /// The handler of `hash` (offset in the image).
    pub(crate) fn get(&self, hash: u64) -> Option<usize> {
        self.by_hash.get(&hash).copied()
    }

    /// How many hashes resolve.
    pub(crate) fn len(&self) -> usize {
        self.by_hash.len()
    }
}

/// A little-endian integer of `b` at `at`.
fn le(b: &[u8], at: usize, n: usize) -> Option<u64> {
    let s = b.get(at..at + n)?;
    Some(s.iter().rev().fold(0u64, |v, x| v << 8 | u64::from(*x)))
}

/// The image's exception table (begin, end offsets of each function), from
/// its headers in memory at `base`.
fn functions(base: usize) -> Result<Vec<(usize, usize)>, String> {
    let dos = read(base, 0x40).ok_or("the image's headers cannot be read")?;
    if dos[..2] != *b"MZ" {
        return Err("no image headers (MZ)".to_owned());
    }
    let pe = le(&dos, 0x3c, 4).unwrap_or(0) as usize;
    // Signature, file header (0x14), the PE32+ optional header up to and
    // including the exception directory (data directory 3).
    let head = read(base + pe, 0x18 + 0x70 + 4 * 8).ok_or("the image's PE header cannot be read")?;
    if head[..4] != *b"PE\0\0" || le(&head, 0x18, 2) != Some(0x20b) {
        return Err("not a PE32+ image".to_owned());
    }
    let dir = 0x18 + 0x70 + 3 * 8;
    let (rva, size) = (le(&head, dir, 4).unwrap_or(0) as usize, le(&head, dir + 4, 4).unwrap_or(0) as usize);
    if rva == 0 || size < 12 {
        return Err("the image has no exception table".to_owned());
    }
    let table = read(base + rva, size / 12 * 12).ok_or("the image's exception table cannot be read")?;
    Ok(table
        .chunks_exact(12)
        .map(|e| (le(e, 0, 4).unwrap_or(0) as usize, le(e, 4, 4).unwrap_or(0) as usize))
        .filter(|(begin, end)| *begin != 0 && end > begin)
        .collect())
}

/// Every handler of the image at `base`, found through its exception table
/// (its code read 1 MB at a time).
pub(crate) fn scan(base: usize) -> Result<Table, String> {
    const CHUNK: usize = 1 << 20;
    let mut all = functions(base)?;
    all.sort_unstable();
    let more = |at: usize, n: usize| read(base + at, n);
    let mut found: Vec<(u64, usize)> = Vec::new();
    let mut chunk: (usize, Vec<u8>) = (usize::MAX, Vec::new());
    for &(begin, end) in &all {
        let need = TEST_WITHIN + 0x100;
        if begin < chunk.0 || begin + need > chunk.0 + chunk.1.len() {
            // A function too near the end of what can be read comes back
            // short: read it alone (as far as it goes, if that is less).
            chunk = (
                begin,
                read(base + begin, CHUNK)
                    .or_else(|| read(base + begin, need))
                    .or_else(|| read(base + begin, (end - begin).min(need)))
                    .unwrap_or_default(),
            );
        }
        let Some(code) = chunk.1.get(begin - chunk.0..) else { continue };
        let code = &code[..code.len().min(need)];
        if let Some((hash, _)) = identify(code, begin, &more) {
            found.push((hash, begin));
        }
    }
    found.sort_unstable();
    found.dedup();
    let mut table = Table { functions: found.len(), ..Table::default() };
    for group in found.chunk_by(|a, b| a.0 == b.0) {
        if group.len() == 1 {
            table.by_hash.insert(group[0].0, group[0].1);
        } else {
            table.ambiguous += 1;
        }
    }
    Ok(table)
}

/// Code of the game's a native leads to, compared at load: what, where,
/// the bytes (hex).
pub(crate) struct Helper {
    what: &'static str,
    at: usize,
    hex: &'static str,
}

/// A native the Cheats tab calls: its name, hash, handler (offset) and the
/// handler's bytes, and the game code it leads to.
pub(crate) struct Native {
    pub(crate) name: &'static str,
    pub(crate) hash: u64,
    pub(crate) at: usize,
    hex: &'static str,
    helpers: &'static [Helper],
}

/// The script command lock every handler takes and releases.
const LOCK: [Helper; 2] = [
    Helper { what: "script command lock", at: 0x4b40, hex: "41574156565755534883ec288b691c488b1965488b0425580000004889ce488b008bb85414000083ffff0f8483000000" },
    Helper { what: "script command unlock", at: 0x4d9_dab0, hex: "488b01ff4910752a49b800000000ffffffff448d48ff4889c24d09c1f04c0fb1094839c275ecf7c2feffffff" },
];

pub(crate) const PLAYER_PED_ID: &str = "PLAYER_PED_ID";
pub(crate) const GET_ENTITY_COORDS: &str = "GET_ENTITY_COORDS";
pub(crate) const SET_ENTITY_COORDS: &str = "SET_ENTITY_COORDS";
pub(crate) const SET_CLOCK_TIME: &str = "SET_CLOCK_TIME";
pub(crate) const GET_CLOCK_HOURS: &str = "GET_CLOCK_HOURS";
pub(crate) const GET_ENTITY_HEADING: &str = "GET_ENTITY_HEADING";
pub(crate) const SET_ENTITY_HEADING: &str = "SET_ENTITY_HEADING";
pub(crate) const SET_MILLISECONDS_PER_GAME_MINUTE: &str = "SET_MILLISECONDS_PER_GAME_MINUTE";
pub(crate) const SET_CURR_WEATHER_STATE: &str = "SET_CURR_WEATHER_STATE";
pub(crate) const VEHICLE_DENSITY_FRAME_1: &str = "VEHICLE_DENSITY_FRAME_1";
pub(crate) const VEHICLE_DENSITY_FRAME_2: &str = "VEHICLE_DENSITY_FRAME_2";
pub(crate) const VEHICLE_DENSITY_FRAME_3: &str = "VEHICLE_DENSITY_FRAME_3";
pub(crate) const PED_DENSITY_FRAME_1: &str = "PED_DENSITY_FRAME_1";
pub(crate) const PED_DENSITY_FRAME_2: &str = "PED_DENSITY_FRAME_2";
pub(crate) const PED_DENSITY_FRAME_3: &str = "PED_DENSITY_FRAME_3";
pub(crate) const SET_ENTITY_PROOFS_ALL: &str = "SET_ENTITY_PROOFS_ALL";
pub(crate) const CLEAR_PED_PROOFS: &str = "CLEAR_PED_PROOFS";
pub(crate) const SET_RANDOM_VEHICLE_DENSITY: &str = "SET_RANDOM_VEHICLE_DENSITY";
pub(crate) const SET_PARKED_VEHICLE_DENSITY: &str = "SET_PARKED_VEHICLE_DENSITY";
pub(crate) const RESET_RANDOM_VEHICLE_DENSITY: &str = "RESET_RANDOM_VEHICLE_DENSITY";
pub(crate) const RESET_PARKED_VEHICLE_DENSITY: &str = "RESET_PARKED_VEHICLE_DENSITY";
pub(crate) const SET_GAMEPLAY_CAM_HEADING_PITCH: &str = "SET_GAMEPLAY_CAM_HEADING_PITCH";
pub(crate) const GET_GAMEPLAY_CAM_ROT: &str = "GET_GAMEPLAY_CAM_ROT";
pub(crate) const IDLE_BYTE_CANDIDATE: &str = "IDLE_BYTE_CANDIDATE";

/// `[+0xa4a7d1c]`: the random vehicles' density cap (`SET_RANDOM_VEHICLE_DENSITY`
/// writes it, its reset 1.0; `+0x513f300` takes the vehicle density's min
/// with it). Not reset per frame.
pub(crate) const RANDOM_VEHICLE_CAP: usize = 0xa4a_7d1c;
/// `[+0xa4a7d24]`: the parked vehicles' density (`SET_PARKED_VEHICLE_DENSITY`,
/// its reset 1.0). Not reset per frame.
pub(crate) const PARKED_VEHICLE_CAP: usize = 0xa4a_7d24;
/// The per-frame density globals (floats the game puts back to 1 every
/// frame: `+0x95c700` the vehicles', `+0x62f310` the peds' block): what the
/// `*_DENSITY_FRAME_*` natives clamp, and +0x6dd5884 and +0x6dd5894, which
/// only the reset writes: `+0xe9f40` multiplies the first into a ped
/// density, `+0x4ea8400` (the ped density with +0x6dd5880 and +0x6dd5888)
/// the second.
pub(crate) const FRAME_DENSITIES: [usize; 8] =
    [0xa4a_7d14, 0xa4a_7d18, 0xa4a_7d20, 0x6dd_5880, 0x6dd_5884, 0x6dd_5888, 0x6dd_588c, 0x6dd_5894];

/// `[+0x7f028e4]`: how many ms a game minute lasts (what
/// `SET_MILLISECONDS_PER_GAME_MINUTE` sets).
pub(crate) const GAME_MINUTE: usize = 0x7f0_28e4;
/// `[+0xab45eb8]`: the weather types (0x38 bytes each, the type's hash at
/// +0), `[+0xab45e80]` of them, as `SET_CURR_WEATHER_STATE` looks them up.
pub(crate) const WEATHER_TYPES: usize = 0xab4_5eb8;
pub(crate) const WEATHER_TYPE_COUNT: usize = 0xab4_5e80;
/// A weather type's size in the list.
pub(crate) const WEATHER_TYPE_SIZE: usize = 0x38;

/// The per-frame density natives the bench's No traffic calls each frame.
pub(crate) const DENSITY_FRAME: [&str; 6] = [
    VEHICLE_DENSITY_FRAME_1,
    VEHICLE_DENSITY_FRAME_2,
    VEHICLE_DENSITY_FRAME_3,
    PED_DENSITY_FRAME_1,
    PED_DENSITY_FRAME_2,
    PED_DENSITY_FRAME_3,
];

/// The natives the Cheats tab calls (the table in the module's notes).
pub(crate) const USED: [Native; 24] = [
    Native {
        name: PLAYER_PED_ID,
        hash: 0x6471_f11f_f69d_8a77,
        at: 0x450_4480,
        hex: "5657534883ec30837910004889ce7837488d3d49005d064889f9e8a106b0fb488d5c24204889d9e894e4c600c5f81003488b46084889f9c5f811004883c4305b5f5ee9e9958900488b0648b9778a9df61ff17164488908ebb7",
        // The handle of the player's ped global, made by `+0x2a6520`.
        helpers: &[
            Helper { what: "player ped handle", at: 0x517_2940, hex: "c5f857c04889cac5f81101488b0de6449e054885c9740b41b802000000e9be3b13fbc3" },
            Helper {
                what: "entity handle",
                at: 0x2a_6520,
                hex: "41565657534883ec38c5f857c04889d64889cfc5f8294424204183f80274204183f801751e4889f9e8f3dac404b30184c075124889f9e885dac40489c3eb0631dbeb02b3014c8d7424204889f941b8020000004c89f2e82549e804",
            },
        ],
    },
    Native {
        name: GET_ENTITY_COORDS,
        hash: 0x6c66_0bb2_5792_a0f9,
        at: 0x3c0_9d00,
        hex: "5657534883ec40837910004889ce784f488d3dc9a7ec064889f9e821ae3ffc488b06488d5c2420488d5424304889d9c5f8100083781000410f95c0c5f82902e8bc6374fcc5f82803488b46084889f9c5f811004883c4405b5f5ee9513d1901488b0648b9f9a09257b20b666c488908eb9f",
        // The handle looked up, the position copied out of the matrix.
        helpers: &[
            Helper {
                what: "entity position",
                at: 0x35_0100,
                hex: "56534883ec384889ce488b02488b4a084489c3488944242848894c24304885c0741e488d4c2428e8440000004889f14889c24189d84883c4385b5ee91000000031c0ebe8",
            },
            Helper { what: "entity position copy", at: 0x35_0150, hex: "c5f857c0c5f829014885d2740e4889c84889d14889c2e945000000c3" },
            Helper {
                what: "entity of a handle",
                at: 0x35_0170,
                hex: "564883ec20e856710e004885c0741e4889c6488b00ba149638b14889f1ff500884c074094889f04883c4205ec331f6ebf3",
            },
        ],
    },
    Native {
        name: SET_ENTITY_COORDS,
        hash: 0xf9f5_fd94_f97b_c258,
        at: 0x3c1_3760,
        hex: "56574883ec68837910004889cf7873488d356a0dec064889f1e8c2133ffc488b07488d542450488d4c2440c5f810481083782800c5fa104040448b5038448b5830410f95c183782000c5f8290ac5f81008410f95c04585d2c5f829090f954424284585dbc5fa114424300f95442420e88cca01024889f14883c4685f5ee9cea21801488b0748b958c27bf994fdf5f9488908e978ffffff",
        // Its two wrappers (the second adds the constant flags and FLT_MAX,
        // keep the heading); the set's start up to the entity lookup: the
        // world limits it checks.
        helpers: &[
            Helper {
                what: "set coords wrappers",
                at: 0x5c3_0260,
                hex: "4883ec68c5f8280a488d542450c5fa108424a00000008a842490000000448a942498000000c5f8290ac5f81009488d4c2440c5fa11442430448854242888442420c5f82909e806000000904883c468c34883ec78c5f8280a488d542460c5fa108424b00000008a8424a0000000448a9424a800000041b301c5f8290ac5f81009488d4c2450c5fa1144244044885c243844885424308844242844885c2420c7442448ffff7f7fc5f82909e811000000904883c478c3",
            },
            Helper {
                what: "set coords",
                at: 0x5c3_0320,
                hex: "4157415641554154565755534881ec68010000c57829b42450010000c57829ac2440010000c57829a42430010000c578299c2420010000c57829942410010000c578298c2400010000c578298424f0000000c5f829bc24e0000000c5f829b424d0000000c5fa1002c4e27918357f6b3900c5f857cec5f25fc8c5fa100593d95200c5f82ec10f8602010000c5fa104a044989d6c5f057d6c5ea5fc9c5f82ec10f86e80000004889cf488b01488b4908488944246048894c24684885c00f84cb000000488d4c24604489cd4489c3e83ea2b8fa4885c00f84b20000008b889c000000",
            },
        ],
    },
    Native {
        name: SET_CLOCK_TIME,
        hash: 0x04d2_1127_c5ad_3a60,
        at: 0x3cd_69a0,
        hex: "56574883ec28837910004889ce7836488d3d2adbdf064889f9e882e132fc488b0683781800448b40108b088b5008410f95c1e8097c00004889f94883c4285f5ee9cb700c01488b0648b9603aadc52711d204488908ebb8",
        // All of it: the bool's extra call, the set clock thunk, the flag.
        helpers: &[Helper {
            what: "clock time command",
            at: 0x3cd_e5e0,
            hex: "5657534883ec204584c9741389ce89d74489c3e838c095fe89f189fa4189d8e81c5333ffc605251a6005014883c4205b5f5ec3",
        }],
    },
    Native {
        name: GET_CLOCK_HOURS,
        hash: 0x3d4e_6e66_37d3_0df7,
        at: 0x3cd_0e10,
        hex: "56574883ec28837910004889ce782b488d3dba36e0064889f9e8123d33fce8fd220100488b4e0848984889014889f94883c4285f5ee966cc0c01488b0648b9f70dd337666e4e3d488908ebc3",
        helpers: &[Helper { what: "clock hours", at: 0x3ce_3130, hex: "8b059a9ce706c3" }],
    },
    Native {
        name: GET_ENTITY_HEADING,
        hash: 0x91d0_aaf8_3dcf_226a,
        at: 0x3c0_9ed0,
        hex: "564883ec30837910004889ce785f488d0dfba5ec06e856ac3ffc488b06488b08488b400848894c242048894424284885c9740f488d4c2420e8636274fc4889c1eb0231c9e887b047fe488b4608488d0dbca5ec0648c70000000000488b4608c5fa11004883c4305ee9733b1901488b0648b96a22cf3df8aad091488908eb8f",
        // The heading from the matrix: atan2f(+0x44, +0x54), made 0..2 pi.
        helpers: &[
            Helper { what: "entity heading", at: 0x208_4fa0, hex: "4883ec284885c9743d31d2e850b22cfec5fa104044c5fa104854ff1560f67004c5fa100dbc1ff403c5e057dbc5fac2db01c5fa58d1c4e3794ac230c5f82ec1770b4883c428c3c5f857c0ebf5c5fa58052c590d04ebeb" },
            Helper { what: "entity or its vehicle", at: 0x35_0200, hex: "e90b000000" },
            Helper { what: "entity or its vehicle (body)", at: 0x35_0210, hex: "564883ec20807930034889ce751684d275128b8e9c000000e8e372a8044885c0480f45f04889f04883c4205ec3" },
        ],
    },
    Native {
        name: SET_ENTITY_HEADING,
        hash: 0xba3b_9ae4_30d4_63f9,
        at: 0x3c1_3b80,
        hex: "56574883ec38837910004889ce7837488d3d4a09ec064889f9e8a20f3ffc488b06488d4c2420c5fa104810c5f81000c5f82901e8983901004889f94883c4385f5ee9ea9e1801488b0648b9f963d430e49a3bba488908ebb7",
        // All of the command: the heading wrapped to +-pi, a ped (+0x30 = 3) turned
        // by +0x1a3a160, other entities by their vtable +0x180.
        helpers: &[
            Helper { what: "set heading", at: 0x3c2_7550, hex: "5657534881ecb0000000c578299424a0000000c578298c2490000000c57829842480000000c5f8297c2470c5f829742460488b01488b4908488944242048894c24284885c00f84e2010000488d4c2420c5f828f1e88730b9fc4885c00f84cb010000c5f828c64889c6e862cef4fd84c00f84b70100004889f1e8e260e7fc807830034889c60f85e2000000c4e279180dfc255302c57a100d94f93902c4413857c0c5bac2c602c443714ad100c5fa100d80f93902c5aa58c6e8139231028bbe9c000000c5f828f889f9e8a2ab4c014885c07415488b4808488b5028e8b05e280184c00f8545010000c4c1425cc2c5fac20d9a2553020289f9c4c14ac2d102c4c3794ac110c5b258cec5bac2c902c4e3794ace10c4e3794af120e8528117014885c07439488d5c24204889c7c5f857c048b8000000000000003fc5f828ce4889d9c5f8290348894310c6431802e84f5a20014889f94889dae8545020014889f1c5f828cee8a82ae1fde994000000c5fc104640c5fc104e504889f1c5fc114c2430c5fc11442420c5f96f4670c5f969c8c5f172e110c5f85bc9c5f1c6c903c4e279980d9a255302c5f8294c2450c5f828ce488b06c5f877ff90800100000fb6463083f804743c83f80275638b8e9c000000e83b5856014885c0740d488d5424204889c1e8c9cc46feb8000038002386e80000003d0000180074084889f1e83ffee2fd8b8e9c000000e8e40f2b014885c0741c8b4854e8d7723d0184c074104889f1b20141b0014531c9e8c336e7fcc5f828742460c5f8287c2470c57828842480000000c578288c2490000000c578289424a00000004881c4b00000005b5f5ec3" },
        ],
    },
    Native {
        name: SET_MILLISECONDS_PER_GAME_MINUTE,
        hash: 0xb725_3097_fb11_24c7,
        at: 0x3cd_7780,
        hex: "56574883ec28837910004889ce7827488d3d4acddf064889f9e8a2d332fc488b068b08e8586000004889f94883c4285f5ee9fa620c01488b0648b9c72411fb973025b7488908ebc7",
        // Its thunk and the set of [+0x7f028e4] (0 ignored); the reader that
        // divides it by the time scale.
        helpers: &[
            Helper { what: "game minute thunk", at: 0x3cd_d800, hex: "e9cb6033ff" },
            Helper { what: "game minute length", at: 0x301_38d0, hex: "564883ec2085c9742689ce390d03f0ee04741c8d0436390504f0ee04760be8fdf55dfd8905f3efee048935e5efee044883c4205ec3" },
            Helper { what: "game minute reader", at: 0x103_44a0, hex: "803d41e4ec06008b0537e4ec067529c5fa1005c159b109c5f057c931c9c5fa59051be4ec06c5ea2ad0c5f82ec1c5ea5ec0c5fa2cc00f46c1c3" },
        ],
    },
    Native {
        name: SET_CURR_WEATHER_STATE,
        hash: 0x5e21_92a2_05c1_c357,
        at: 0x3e9_2010,
        hex: "56574883ec28837910004889ce7837488d3dba24c4064889f9e8122b17fc488b06c5fa105010837818008b088b5008410f95c1e8b83100004889f94883c4285f5ee95abaf000488b0648b957c3c105a292215e488908ebb7",
        // The two hashes looked up in the types (+0xab45eb8, 0x38 each), then
        // written as the weather blended from/to (+0xab46190/+0xab46194).
        helpers: &[
            Helper { what: "weather state", at: 0x3e9_5200, hex: "5657534883ec30c5f8297424204489cbc5f828f289d6e8f5ffe3fd89f189c7e8ecffe3fdc5f828d6c5f82874242089f989c24189d94883c4305b5f5ee96fbb4dfe" },
            Helper { what: "weather type of a hash", at: 0x1cd_5210, hex: "8b05be0ce7084885c0741d488b15b60ce7084531c042390cc27505428b4cc20449ffc04c39c075ed8b15420ce708b8ffffffff4885d2741b4c8b0d690ce7084531c0413909740d49ffc04983c1384c39c275efc34489c0c3" },
            Helper { what: "weather from/to", at: 0x237_0db0, hex: "890d32547d08891530547d08c5fa11152c547d0848c70525547d080000704244880dfa537d088b05a4507d0839c87606890daa537d0839d076068915a4537d08c5fa1115a0537d088b054e537d08c4e1fa2ac0c5fa59c2c5fa2cc089053f537d08c3" },
        ],
    },
    Native {
        name: VEHICLE_DENSITY_FRAME_1,
        hash: 0x6f1e_15f3_e06e_2bbb,
        at: 0x4a9_0fd0,
        hex: "56574883ec28837910004889ce7829488d3dfa3404064889f9e8523b57fb488b06c5fa1000e826f500004889f94883c4285f5ee9a8ca3000488b0648b9bb2b6ee0f3151e6f488908ebc5",
        // min(+0xa4a7d14, value); the per-frame reset (+0x95c700) puts it back to 1.
        helpers: &[
            Helper { what: "vehicle density thunk 1", at: 0x4aa_0520, hex: "e9fbc1ebfb" },
            Helper { what: "vehicle density 1", at: 0x95_c720, hex: "c5fa100decb5b409c4e279181ddfa76605c5f258150fa86605c5f25dc8c5e857dbc5e25fd2c5eac215b2a7660502c4e3714ac020c5fa1105b8b5b409c3" },
            Helper { what: "vehicle densities reset", at: 0x95_c700, hex: "c4e2791805cfa76605c7050db6b4090000803fc5f81305f9b5b409c3" },
            Helper {
                what: "vehicle density reader",
                at: 0x513_f300,
                hex: "c5fa10050c8a3605c5fa59051c8a3605c5fa5905108a3605c5fa5905ec893605c5fa5905c8893605c5fa5905cc893605c5fa5905d0893605c5fa5905f8893605c5fa5905f8893605c5fa5d05cc893605c3",
            },
        ],
    },
    Native {
        name: VEHICLE_DENSITY_FRAME_2,
        hash: 0x48e2_4b32_73b0_167d,
        at: 0x4a9_2940,
        hex: "56574883ec28837910004889ce7829488d3d8a1b04064889f9e8e22157fb488b06c5fa1000e826ba00004889f94883c4285f5ee938b13000488b0648b97d16b073324be248488908ebc5",
        // min(+0xa4a7d18, value), reset each frame as above.
        helpers: &[
            Helper { what: "vehicle density thunk 2", at: 0x4a9_e390, hex: "e92bae66fe" },
            Helper { what: "vehicle density 2", at: 0x310_91c0, hex: "c5fa100d50eb3907c4e279181d3fddeb02c5f258156fddeb02c5f25dc8c5e857dbc5e25fd2c5eac21512ddeb0202c4e3714ac020c5fa11051ceb3907c3" },
            Helper { what: "vehicle densities reset", at: 0x95_c700, hex: "c4e2791805cfa76605c7050db6b4090000803fc5f81305f9b5b409c3" },
        ],
    },
    Native {
        name: VEHICLE_DENSITY_FRAME_3,
        hash: 0xc729_e2b5_0120_5689,
        at: 0x4a9_08c0,
        hex: "56574883ec28837910004889ce7829488d3d0a3c04064889f9e8624257fb488b06c5fa1000e8960501004889f94883c4285f5ee9b8d13000488b0648b989562001b5e229c7488908ebc5",
        // min(+0xa4a7d20, value), reset each frame as above.
        helpers: &[
            Helper { what: "vehicle density thunk 3", at: 0x4aa_0e80, hex: "e9dbb8ebfb" },
            Helper { what: "vehicle density 3", at: 0x95_c760, hex: "c5fa100db8b5b409c4e279181d9fa76605c5f25815cfa76605c5f25dc8c5e857dbc5e25fd2c5eac21572a7660502c4e3714ac020c5fa110584b5b409c3" },
            Helper { what: "vehicle densities reset", at: 0x95_c700, hex: "c4e2791805cfa76605c7050db6b4090000803fc5f81305f9b5b409c3" },
        ],
    },
    Native {
        name: PED_DENSITY_FRAME_1,
        hash: 0x20e1_0293_d13a_dd21,
        at: 0x4bd_8960,
        hex: "56574883ec28837910004889ce7829488d3d6abbef054889f9e8c2c142fb488b06c5fa1000e8168c00004889f94883c4285f5ee918511c00488b0648b921dd3ad19302e120488908ebc5",
        // +0x6dd5880 = value; +0x62f310 puts +0x6dd5880..+0x6dd589c back to 1.
        helpers: &[
            Helper { what: "ped density thunk 1", at: 0x4be_15a0, hex: "e94bbff8fe" },
            Helper { what: "ped density 1", at: 0x3b6_d4f0, hex: "c5fa110588832603c3" },
            Helper { what: "ped densities reset", at: 0x62_f310, hex: "c4e27d1805bf7b9905c5fc11055f657a06c5f877c3" },
            Helper { what: "ped density reader", at: 0x4ed_4f00, hex: "c5fa10057809f001c5fa59056009f001c3" },
            Helper { what: "ped density reader 2", at: 0xe_9f40, hex: "c5fa10053cb9ce06c5fa590528b9ce06c3" },
            // In the ped density (`+0x4ea8400`): the +0x6dd5888 part, times
            // +0x6dd5894, times the +0x6dd5880 part.
            Helper { what: "ped density product", at: 0x4ea_8430, hex: "e86b010000c5fa593557d4f201e8beca0200" },
        ],
    },
    Native {
        name: PED_DENSITY_FRAME_2,
        hash: 0x1df5_91da_54f2_aac0,
        at: 0x4bd_bd40,
        hex: "56574883ec28837910004889ce7829488d3d8a87ef054889f9e8e28d42fb488b06c5fa1000e8163300004889f94883c4285f5ee9381d1c00488b0648b9c0aaf254da91f51d488908ebc5",
        // min(+0x6dd5888, value), reset as above.
        helpers: &[
            Helper { what: "ped density thunk 2", at: 0x4bd_f080, hex: "e97be4f8fe" },
            Helper { what: "ped density 2", at: 0x3b6_d500, hex: "c5fa100d80832603c5f25dc0c5fa110574832603c3" },
            Helper { what: "ped densities reset", at: 0x62_f310, hex: "c4e27d1805bf7b9905c5fc11055f657a06c5f877c3" },
        ],
    },
    Native {
        name: PED_DENSITY_FRAME_3,
        hash: 0x5e3f_c767_85aa_9ebc,
        at: 0x4bd_b5e0,
        hex: "56574883ec28837910004889ce7829488d3dea8eef054889f9e8429542fb488b06c5fa1000e8a63f00004889f94883c4285f5ee998241c00488b0648b9bc9eaa8567c73f5e488908ebc5",
        // min(+0x6dd588c, value), reset as above.
        helpers: &[
            Helper { what: "ped density thunk 3", at: 0x4bd_f5b0, hex: "e96bdff8fe" },
            Helper { what: "ped density 3", at: 0x3b6_d520, hex: "c5fa100d64832603c5f25dc0c5fa110558832603c3" },
            Helper { what: "ped densities reset", at: 0x62_f310, hex: "c4e27d1805bf7b9905c5fc11055f657a06c5f877c3" },
        ],
    },
    Native {
        name: SET_ENTITY_PROOFS_ALL,
        hash: 0xcdfa_7fdb_450d_f3ab,
        at: 0x4bd_82b0,
        hex: "56574883ec38837910004889ce785b488d0d1ac2ef05e875c842fb488b068b70188b7810488b08488b400848894c242848894424304885c9740f488d4c2428e84c6069004889c1eb0231c985ff4189f00f95c2e818990000488d0dd1c1ef054883c4385f5ee996571c00488b0648b9abf30d45db7ffacd488908eb93",
        // All of the command: the ped, its proofs (all or none) set on layer 1
        // at a priority 1-6 (`+0x62fb00`: kept when not below the layer's).
        helpers: &[
            Helper { what: "entity proofs", at: 0x4be_1c20, hex: "41574156565755534883ec684885c90f84ff0000004489c68d46ff83f8050f87f00000008ba99c0000004889cf89d389e9e80a9e430084c0745d89e9e86f483800804810014c8d7424304889c7ba49920000c5fc10806c020000c5fc10888002000031c084db4c89f10f44d04531c0c4c17c114e14c4c17c1106c5f877e8aedfa4fb4889f9ba010000004189f04d89f1e84bdea4fbeb7d488b0d7251f7054889fa41b8210002004531c9c744242805000000c644242001e8a4f7a6fb4885c074534989c6488b40704d89f74983c71f4983e7f04885c074054c89f9ffd04d85ff74110fb6c348c1e6204809f049890749897f08488d0536000000488d159fe7cefb488d0d582642fb498946604989566849894e704883c4685b5d5f5e415e415fc3" },
            Helper { what: "ped of a handle", at: 0x526_e340, hex: "564883ec20e8868f1cfb4885c0741e4889c6488b00ba591682944889f1ff500884c074094889f04883c4205ec331f6ebf3" },
            Helper { what: "proofs layer", at: 0x62_fb00, hex: "41565657534883ec284189d6463984b1d40200007f394c89cf4489c34889cee8acf9bf0442899cb6d4020000496bce34" },
            Helper { what: "proofs all", at: 0x62_fc50, hex: "81e2ffff03004180f001891144084104c3" },
        ],
    },
    Native {
        name: CLEAR_PED_PROOFS,
        hash: 0xa87e_5886_7cc7_a463,
        at: 0x4bd_4dc0,
        hex: "564883ec30837910004889ce784c488d0d0bf7ef05e866fd42fb488b06488b08488b400848894c242048894424284885c9740f488d4c2420e8439569004889c1eb0231c9e857f60000488d0dd0f6ef054883c4305ee9968c1c00488b0648b963a4c77c86587ea8488908eba2",
        // Layer 1 back to the ped's own proofs, its priority to -1.
        helpers: &[
            Helper { what: "ped proofs clear", at: 0x4be_4460, hex: "564883ec204885c974248b899c000000e85b2038004885c074144889c1ba010000004889c6e866ea7afb806610fe4883c4205ec3" },
            Helper { what: "ped of a handle", at: 0x526_e340, hex: "564883ec20e8868f1cfb4885c0741e4889c6488b00ba591682944889f1ff500884c074094889f04883c4205ec331f6ebf3" },
            Helper { what: "proofs layer clear", at: 0x39_2ef0, hex: "56574883ec2841b8ffffffff89d64889cfe8cac5e90489f2c78497d4020000ffffffff486bd234c5fc104724c5fc104f" },
        ],
    },
    Native {
        name: SET_RANDOM_VEHICLE_DENSITY,
        hash: 0xfa3f_f61b_2cbd_a50c,
        at: 0x4a8_e170,
        hex: "56574883ec28837910004889ce7829488d3d5a6304064889f9e8b26957fb488b06c5fa1000e8e65f01004889f94883c4285f5ee908f93000488b0648b90ca5bd2c1bf63ffa488908ebc5",
        // Its thunk and the store of the float into the cap.
        helpers: &[
            Helper { what: "random vehicle density thunk", at: 0x4aa_4180, hex: "e97b5066fe" },
            Helper { what: "random vehicle density", at: 0x310_9200, hex: "c5fa110514eb3907c3" },
        ],
    },
    Native {
        name: SET_PARKED_VEHICLE_DENSITY,
        hash: 0xe065_0b81_a99a_c517,
        at: 0x4a9_0870,
        hex: "56574883ec28837910004889ce7829488d3d5a3c04064889f9e8b24257fb488b06c5fa1000e8f60501004889f94883c4285f5ee908d23000488b0648b917c59aa9810b65e0488908ebc5",
        helpers: &[
            Helper { what: "parked vehicle density thunk", at: 0x4aa_0e90, hex: "e97b8366fe" },
            Helper { what: "parked vehicle density", at: 0x310_9210, hex: "c5fa11050ceb3907c3" },
        ],
    },
    Native {
        name: RESET_RANDOM_VEHICLE_DENSITY,
        hash: 0x3210_eacb_106a_cab4,
        at: 0x4a7_f920,
        hex: "564883ec20837910007821488d35ae4b05064889f1e8065258fbe8d1c103004889f14883c4205ee964e13100488b0148b9b4ca6a10cbea1032488908ebcd",
        // 1.0 into the set above.
        helpers: &[
            Helper { what: "random vehicle density reset", at: 0x4ab_bb10, hex: "c5fa1005c0b35001e9e3d664fe" },
            Helper { what: "random vehicle density", at: 0x310_9200, hex: "c5fa110514eb3907c3" },
        ],
    },
    Native {
        name: RESET_PARKED_VEHICLE_DENSITY,
        hash: 0xeddc_dddd_92a5_c845,
        at: 0x4a7_fb90,
        hex: "564883ec20837910007821488d353e4905064889f1e8964f58fbe8d1bc03004889f14883c4205ee9f4de3100488b0148b945c8a592dddddced488908ebcd",
        helpers: &[
            Helper { what: "parked vehicle density reset", at: 0x4ab_b880, hex: "c5fa100550b65001e983d964fe" },
            Helper { what: "parked vehicle density", at: 0x310_9210, hex: "c5fa11050ceb3907c3" },
        ],
    },
    Native {
        name: SET_GAMEPLAY_CAM_HEADING_PITCH,
        hash: 0x19a2_2eb7_9460_2c16,
        at: 0x3cd_0020,
        hex: "56574883ec28837910004889ce782e488d3daa44e0064889f9e8024b33fc488b06c5fa1000c5fa104808e8613d01004889f94883c4285f5ee953da0c01488b0648b9162c6094b72ea219488908ebc0",
        // (heading, pitch) -> each a request of the gameplay camera's
        // (+0x9a627b8 / +0x9a627cc, under the lock +0x9a62808), rate 0.
        helpers: &[
            Helper {
                what: "camera heading and pitch",
                at: 0x3ce_3db0,
                hex: "4883ec38c5f829742420c5f828f1c5f057c94531c0e856905400c5f828c6c5f828742420c5f057c94531c04883c438e9dc915400",
            },
            Helper {
                what: "camera heading request",
                at: 0x422_ce20,
                hex: "534883ec40c5f8297c2430c5f8297424204489c3c5f828f1c5f828f8e83f38fd00c5f828c7c5f828cec5f828742420c5f8287c24304189d84883c4405be90e000000",
            },
            Helper {
                what: "camera heading request (body)",
                at: 0x422_ce70,
                hex: "56534883ec78c57829542460c578294c2450c57829442440c5f8297c2430c5f8297424204489c3c5f828f1c5f828f8e8cca3c7fc84c00f84e3000000488d35555983054889f1e82508edfbc4e279180d1ccdf201c57a100db4a0d901c4413857c0c5bac2c702c443714ad100c5fa100da0a0d901c5aa58c7e83339d101c4c17a5cc2c5fac20de5ccf201028b055bb47206c4c142c2d102c578285424604889f1c4c3794ac110c5b258cfc578284c2450c5bac2c902c57828442440c4e3794acf10c5f8287c2430c4e3794ac120c5fa110573588305c5fa11356f58830566c705735883050100881d6c588305890562588305c5f8287424208b055a58830589057c588305c5f810053c588305c5f811055c5883054883c4785b5ee9a154",
            },
            Helper {
                what: "camera pitch request",
                at: 0x422_cfc0,
                hex: "534883ec40c5f8297c2430c5f8297424204489c3c5f828f1c5f828f8e89f36fd00c5f828c7c5f828cec5f828742420c5f8287c24304189d84883c4405be90e000000",
            },
            Helper {
                what: "camera pitch request (body)",
                at: 0x422_d010,
                hex: "56534883ec48c5f8297c2430c5f8297424204489c3c5f828f1c5f828f8e83ea2c7fc84c07479488d35cb5783054889f1e89b06edfbc5f828c7e8c27e22018b0508b37206c5fa110570578305c5fa11356c57830566c705705783050100881d69578305c5f828742420c5f8287c24304889f18905505783058b054e578305890570578305c5f8100530578305c5f81105505783054883c4485b5ee981532ffcc5f828742420c5f8287c24304883c4485b5ec3",
            },
        ],
    },
    Native {
        name: GET_GAMEPLAY_CAM_ROT,
        hash: 0xa7d6_a859_fdad_2d4a,
        at: 0x3cd_1fc0,
        hex: "5657534883ec30837910004889ce783c488d3d0925e0064889f9e8612b33fc488b06488d5c24204889d98b10e8ffff0000c5f82803488b46084889f9c5f811004883c4305b5f5ee9a4ba0c01488b0648b94a2dadfd59a8d6a7488908ebb2",
        // (rotation order) -> the gameplay camera's frame (`+0x5073c10`'s
        // director, +0x180..) as Euler angles (16 bytes).
        helpers: &[Helper {
            what: "gameplay camera rotation",
            at: 0x3ce_1ff0,
            hex: "56574883ec6889d64889cfe8101c3901c5fc108080010000c5fc108890010000488d5424204889f94189f0c5fc114a10c5fc1102c5f96f80b0010000c5f969c8c5f172e110c5f85bc9c5f1c6c903c4e279980d497c4702c5f8294a30c5f877e87cd1e6fd904883c4685f5ec3",
        }],
    },
    Native {
        name: IDLE_BYTE_CANDIDATE,
        hash: 0xddc1_7215_3612_9101,
        at: 0x3cc_e090,
        hex: "564883ec20837910007821488d353e64e0064889f1e8966a33fce8d1c801004889f14883c4205ee9f4f90c01488b0148b9019112361572c1dd488908ebcd",
        // The store of 1, and the per-frame reset to 0.
        helpers: &[
            Helper { what: "frame byte set", at: 0x3ce_a980, hex: "c60539515f0501c3" },
            Helper { what: "frame byte reset", at: 0x3ce_ca30, hex: "4883ec28e8a7f18200c60580305f05004883c428c3" },
        ],
    },
];

/// The natives verified in the image at a base: name -> handler address
/// (one image in the game; a test's fakes besides).
static VERIFIED: Mutex<Vec<(usize, HashMap<&'static str, usize>)>> = Mutex::new(Vec::new());
/// The handlers found in the image at a base ([`resolve`]).
static TABLE: Mutex<Vec<(usize, Table)>> = Mutex::new(Vec::new());

/// Keeps `value` for `base` in `list` (the last few bases).
fn keep<T>(list: &Mutex<Vec<(usize, T)>>, base: usize, value: T) {
    let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(b, _)| *b != base);
    if list.len() >= 4 {
        list.remove(0);
    }
    list.push((base, value));
}

/// Whether each native of [`USED`] can be called in the image at `base`
/// (`Err`: why not); also keeps the handlers found for [`resolve`].
pub(crate) fn verify(base: usize) -> Vec<(&'static str, Result<(), String>)> {
    let table = scan(base);
    match &table {
        Ok(t) => tracing::info!(
            handlers = t.len(),
            functions = t.functions,
            ambiguous = t.ambiguous,
            "title natives: the game's script command handlers found by their own identification"
        ),
        Err(why) => tracing::info!(why = %why, "title natives: the game's script command handlers cannot be found"),
    }
    let mut ok = HashMap::new();
    let out = USED
        .iter()
        .map(|n| {
            let allowed = check(base, table.as_ref().map_err(String::clone), n);
            match &allowed {
                Ok(()) => {
                    ok.insert(n.name, base + n.at);
                }
                Err(why) => tracing::info!(native = n.name, why = %why, "title natives: not offered"),
            }
            (n.name, allowed)
        })
        .collect();
    keep(&VERIFIED, base, ok);
    if let Ok(t) = table {
        keep(&TABLE, base, t);
    }
    out
}

/// Whether native `n` is what this build's is in the image at `base`.
fn check(base: usize, table: Result<&Table, String>, n: &Native) -> Result<(), String> {
    match table?.get(n.hash) {
        Some(at) if at == n.at => {}
        Some(at) => return Err(format!("{}'s hash {:#018x} is the handler at +{at:#x}, not +{:#x}", n.name, n.hash, n.at)),
        None => return Err(format!("no handler identifies itself as {} ({:#018x})", n.name, n.hash)),
    }
    let differs = |what: &str, at: usize, hex: &str| {
        same_code(base + at, &bytes(hex)).map_err(|first| {
            let first = first.map_or("not readable".to_owned(), |o| format!("first difference at +{o:#x}"));
            format!("{what} (+{at:#x}) differs: {first}")
        })
    };
    differs(n.name, n.at, n.hex)?;
    for h in n.helpers.iter().chain(&LOCK) {
        differs(h.what, h.at, h.hex)?;
    }
    Ok(())
}

/// The handler (address) of a native of [`USED`] verified in the image at
/// `base`.
pub(crate) fn handler(base: usize, name: &str) -> Result<usize, String> {
    let verified = VERIFIED.lock().unwrap_or_else(|e| e.into_inner());
    match verified.iter().find(|(b, _)| *b == base) {
        Some((_, ok)) => ok.get(name).copied().ok_or_else(|| format!("the native {name} is not the one expected")),
        None => Err("the game's natives are not checked yet".to_owned()),
    }
}

/// The handler (address) of any native of the image at `base` by its hash,
/// as found at load (identified by its own code; its arguments are not
/// known from here: read them from its code before calling it).
#[allow(dead_code)]
pub(crate) fn resolve(base: usize, hash: u64) -> Option<usize> {
    let table = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    table.iter().find(|(b, _)| *b == base).and_then(|(_, t)| t.get(hash)).map(|at| base + at)
}

/// A native's hash by the name [`NAMES`] gives it.
#[allow(dead_code)]
pub(crate) fn hash_of(name: &str) -> Option<u64> {
    USED.iter().map(|n| (n.hash, n.name)).chain(NAMES).find(|(_, n)| *n == name).map(|(h, _)| h)
}

/// What a handler takes: the arguments, where the result goes, the count
/// (negative: the handler writes its hash into the first slot first).
#[repr(C)]
struct Context {
    args: *mut u64,
    ret: *mut u64,
    count: i32,
    /// Never read by a handler; zero.
    spare: [u32; 7],
}

/// At most this many argument slots.
pub(crate) const MAX_ARGS: usize = 32;

/// Calls the handler at `handler` with `args` (8-byte slots) and gives the
/// result's four slots (zero where it writes nothing). The slots are copied
/// into a zeroed block of [`MAX_ARGS`], the count is `args.len()`.
///
/// # Safety
/// `handler` is a native's handler (verified at load), `args` laid out as
/// its code reads them, and this runs on the game's update thread (the
/// handler takes the game's script command lock through its thread-local
/// block).
pub(crate) unsafe fn call(handler: usize, args: &[u64]) -> [u64; 4] {
    assert!(args.len() <= MAX_ARGS, "too many arguments for a native");
    let mut slots = [0u64; MAX_ARGS];
    slots[..args.len()].copy_from_slice(args);
    let mut ret = [0u64; 4];
    let mut context = Context { args: slots.as_mut_ptr(), ret: ret.as_mut_ptr(), count: args.len() as i32, spare: [0; 7] };
    type Handler = unsafe extern "system" fn(*mut Context);
    // SAFETY: by the caller; the context and both blocks outlive the call.
    unsafe { std::mem::transmute::<usize, Handler>(handler)(&mut context) };
    ret
}

/// A float in an argument slot.
pub(crate) fn float(f: f32) -> u64 {
    u64::from(f.to_bits())
}

/// A vector's two slots (x, y, z; w zero).
pub(crate) fn vector(v: [f32; 3]) -> [u64; 2] {
    [u64::from(v[0].to_bits()) | u64::from(v[1].to_bits()) << 32, u64::from(v[2].to_bits())]
}

/// The vector in two slots.
pub(crate) fn unvector(s: [u64; 2]) -> [f32; 3] {
    [f32::from_bits(s[0] as u32), f32::from_bits((s[0] >> 32) as u32), f32::from_bits(s[1] as u32)]
}

/// Native names: GamingCommunityCC/gta6-offsets-dumper's labels
/// (`src/natives.rs`, GPL-3.0-or-later), each resolving to a handler in
/// this build. Not checked against the game's code, except those in
/// [`USED`] (`SET_ENTITY_COORDS` is our own label, not in this list).
pub(crate) const NAMES: [(u64, &str); 205] = [
    (0x582c_0998_b098_1713, "GET_GAME_TIMER"),
    (0xeb31_c3c7_a18d_fdd6, "GET_FRAME_TIME"),
    (0x6471_f11f_f69d_8a77, "PLAYER_PED_ID"),
    (0x6c66_0bb2_5792_a0f9, "GET_ENTITY_COORDS"),
    (0x158c_3f08_7dc9_7878, "GET_ENTITY_HEALTH"),
    (0x3d4e_6e66_37d3_0df7, "GET_CLOCK_HOURS"),
    (0x47dc_2440_b1e9_ddce, "GET_CLOCK_MINUTES"),
    (0x04d2_1127_c5ad_3a60, "SET_CLOCK_TIME"),
    (0xd218_24f5_cab0_9d98, "IS_MODEL_A_VEHICLE"),
    (0x292e_8225_3c0f_6216, "IS_MODEL_A_PED"),
    (0xf848_f103_c6d3_7271, "IS_MODEL_VALID"),
    (0x4449_261f_c410_2397, "VDIST"),
    (0x4696_a1e6_56b0_c1f5, "GET_PLAYER_VEHICLE"),
    (0x5ce1_aa79_c886_f927, "START_SHAPE_TEST_LOS_PROBE_SYNC"),
    (0xaef7_04e2_1217_5383, "GET_SHAPE_TEST_RESULT"),
    (0xccc0_f63b_0ea1_70a2, "APPLY_FORCE_TO_ENTITY"),
    (0x0f1d_f8cf_8efc_ee52, "ACTIVATE_PHYSICS"),
    (0xe261_8458_f208_96d4, "SET_ENTITY_ALPHA"),
    (0xb050_d415_e44a_fe9d, "GET_ENTITY_ALPHA"),
    (0xb886_2654_8bb4_610b, "RESET_ENTITY_ALPHA"),
    (0x5d9d_3fc0_230c_96f5, "GET_WATER_HEIGHT"),
    (0x7420_54ea_53d8_9812, "SET_ENTITY_HEALTH"),
    (0x17cd_b10c_b8ff_5be9, "GET_PED_MAX_HEALTH"),
    (0xb0cb_e62c_0a09_c873, "SET_PED_MAX_HEALTH"),
    (0x7463_9fca_8e43_717c, "RESURRECT_PED"),
    (0x29c0_e72b_968e_a831, "APPLY_DAMAGE_TO_PED"),
    (0x7b47_46ad_264e_f619, "GET_PED_DEATH_STATE"),
    (0x376d_4aec_811a_cee7, "GET_PED_CONFIG_FLAG"),
    (0x40be_3b9c_e6ec_01b3, "SET_PED_CONFIG_FLAG"),
    (0xf86a_1fe6_6088_6b8c, "SET_PED_COMBAT_ATTRIBUTES"),
    (0xe2b6_2149_8510_47a3, "SET_PED_ACCURACY"),
    (0x3e81_cfc1_c023_3e07, "SET_PED_DAMAGE_TYPE_MULTIPLIER"),
    (0x8f49_ac99_44bf_22dd, "VEHICLE_SEAT_OCCUPANT"),
    (0x355b_131b_1fad_3e4e, "IS_VEHICLE_SEAT_FREE"),
    (0xea19_d1f9_563a_a0e3, "GET_VEHICLE_MAX_PASSENGERS"),
    (0x3465_d187_49b3_05eb, "SET_VEHICLE_ENGINE_ON"),
    (0xd336_13cf_e552_cf8a, "IS_VEHICLE_ENGINE_ON"),
    (0xa89b_909e_4be8_9767, "GET_INTERIOR_FROM_ENTITY"),
    (0xff80_3f19_df75_e777, "REMOVE_WEAPON_FROM_PED"),
    (0xab68_83f3_5209_6d4d, "SET_CURRENT_PED_WEAPON"),
    (0x465f_e2ab_c578_1bb4, "GET_CURRENT_PED_WEAPON"),
    (0xf5c1_568e_3496_f097, "IS_PED_ARMED"),
    (0xde0a_e69b_b7dc_0ec5, "GET_AMMO_IN_PED_WEAPON"),
    (0x767f_0ae9_9870_ff7a, "GET_AMMO_IN_CLIP"),
    (0x29a3_4b68_232d_56cb, "SET_AMMO_IN_CLIP"),
    (0xbac7_810a_17f0_fd26, "FILL_CLIP"),
    (0xa9a9_2959_5062_e985, "GET_PED_AMMO_TYPE_FROM_WEAPON"),
    (0xee18_9281_a02e_1e0f, "SET_PED_AMMO_BY_TYPE"),
    (0x85df_36cc_23e9_edd3, "GET_MAX_AMMO"),
    (0x1acc_eb7b_c3d6_19f5, "DROP_PED_WEAPON"),
    (0x6a8d_a5b5_0c5d_e432, "IS_CONTROL_PRESSED"),
    (0x0c77_8822_9b71_1c18, "IS_CONTROL_RELEASED"),
    (0xe224_b6d0_a7fb_e8ef, "IS_CONTROL_JUST_PRESSED"),
    (0x62c7_be19_af06_bfda, "IS_CONTROL_JUST_RELEASED"),
    (0xacd8_4a9c_13c3_6472, "GET_CONTROL_NORMAL"),
    (0x13ad_f63a_a47b_2f63, "GET_CONTROL_UNBOUND_NORMAL"),
    (0x9792_d3d8_26a1_8617, "GET_CONTROL_VALUE"),
    (0xf863_0943_0166_4992, "DISABLE_CONTROL_ACTION"),
    (0xa29b_3eaa_caed_dfda, "ENABLE_CONTROL_ACTION"),
    (0x0ab7_68c9_0340_657c, "CHANGE_PLAYER_PED"),
    (0xec4b_37be_93c4_b292, "SET_PED_CAN_RAGDOLL"),
    (0x8b35_3295_ca52_6c73, "MODIFY_VEHICLE_TOP_SPEED"),
    (0xab0e_ae71_bc51_83fc, "SET_VEHICLE_DIRT_LEVEL"),
    (0x187c_6817_1888_220c, "GET_VEHICLE_DOOR_COUNT"),
    (0x098a_5d55_219f_ebd4, "GET_VEHICLE_DOOR_ANGLE_RATIO"),
    (0x3ffe_ba81_9f9f_d60a, "GET_VEHICLE_WHEEL_COUNT"),
    (0xdf6b_189f_ebc2_f881, "SET_TIMECYCLE_MODIFIER"),
    (0x3ab3_c0c8_0248_b363, "SET_TIMECYCLE_MODIFIER_STRENGTH"),
    (0x29cb_6e04_f1c0_b50d, "CLEAR_TIMECYCLE_MODIFIER"),
    (0x6c1d_4c2c_58fa_c6bd, "GET_TIMECYCLE_MODIFIER_INDEX"),
    (0x3abb_7f5a_20d0_2869, "GET_CLOCK_DAY_OF_MONTH"),
    (0x804c_ff89_b22f_d2b3, "GET_CLOCK_DAY_OF_WEEK"),
    (0x8615_4e53_d2bb_1703, "GET_CLOCK_MONTH"),
    (0x73b5_b745_1ec9_235d, "GET_CLOCK_YEAR"),
    (0x9d4a_0f7f_49ef_e541, "GET_CLOCK_SECONDS"),
    (0xa9d6_be1d_fd52_cf6d, "SET_CLOCK_DATE"),
    (0x88fe_2cc9_5483_dae3, "ADD_TO_CLOCK_TIME"),
    (0xb725_3097_fb11_24c7, "SET_MILLISECONDS_PER_GAME_MINUTE"),
    (0xd20e_6baf_34f4_cf18, "RESET_MILLISECONDS_PER_GAME_MINUTE"),
    (0x01f6_a4a5_a6e8_b0e5, "SET_WEATHER_TYPE"),
    (0xb271_e5bc_174b_ba1f, "SET_WEATHER_TYPE_OVERTIME"),
    (0x5e21_92a2_05c1_c357, "SET_CURR_WEATHER_STATE"),
    (0xcbd0_eb0d_f539_864d, "GET_CURR_WEATHER_STATE"),
    (0xa0a8_2dd5_d52b_bf6e, "SET_RAIN_LEVEL"),
    (0xa117_af47_cf2c_2e11, "CLEAR_RAIN_LEVEL"),
    (0x6a9f_030d_8d98_4d25, "SET_SNOW_LEVEL"),
    (0x3a56_d3fe_817f_f82f, "CLEAR_SNOW_LEVEL"),
    (0xc598_5661_ac45_da60, "ADD_EXPLOSION"),
    (0x27d3_446f_29d2_27b9, "IS_EXPLOSION_IN_SPHERE"),
    (0xfa3f_f61b_2cbd_a50c, "SET_RANDOM_VEHICLE_DENSITY"),
    (0xe065_0b81_a99a_c517, "SET_PARKED_VEHICLE_DENSITY"),
    (0x3210_eacb_106a_cab4, "RESET_RANDOM_VEHICLE_DENSITY"),
    (0xeddc_dddd_92a5_c845, "RESET_PARKED_VEHICLE_DENSITY"),
    (0xaef0_5f7f_c962_4a4d, "FORCE_LIGHTNING_FLASH"),
    (0xabbc_7bd3_b206_0572, "GET_INTERIOR_FROM_NAME"),
    (0xc3d4_fd79_7bae_1782, "GET_INTERIOR_LOCATION_AND_NAME"),
    (0x2ba2_4037_6bea_9f2d, "IS_INTERIOR_READY"),
    (0x26fa_619e_ce2c_18f9, "ACTIVATE_INTERIOR_ENTITY_SET"),
    (0x7a34_40de_25f0_38b4, "DEACTIVATE_INTERIOR_ENTITY_SET"),
    (0xab6e_5c88_ee52_0cac, "IS_INTERIOR_ENTITY_SET_ACTIVE"),
    (0x3f95_236c_1750_883b, "PLAYER_RADIO_STATION_INDEX"),
    (0x0329_d4db_2fc4_c2d5, "PLAYER_RADIO_STATION_NAME"),
    (0xfb93_5746_4d71_35ea, "RADIO_STATION_NAME"),
    (0xaf1f_e218_0e9d_f134, "UNLOCKED_RADIO_STATION_COUNT"),
    (0x4f4a_39ad_d16b_f546, "LOCK_RADIO_STATION"),
    (0xee3c_b3e2_d33e_d8e3, "UNLOCK_RADIO_STATION"),
    (0xe368_bc00_3b70_1e68, "STAT_IS_VALID"),
    (0x37fd_10c1_8980_43d5, "STAT_GET_INT"),
    (0x6395_3ab2_2851_9363, "STAT_GET_FLOAT"),
    (0x518c_0b70_ee4a_192d, "STAT_GET_BOOL"),
    (0xc558_fb94_2845_f764, "DO_AUTOSAVE"),
    (0xf5b0_5e48_c919_637e, "IS_AUTOSAVE_IN_PROGRESS"),
    (0xf3c8_7e2f_9f2f_f6b1, "OUTFIT_CREATE"),
    (0x8d7f_c247_5110_7432, "OUTFIT_RELEASE"),
    (0xb50c_7619_ae6b_8700, "OUTFIT_CAPTURE_PED"),
    (0x7022_29c7_0178_11f7, "OUTFIT_ADD_ITEM"),
    (0x0154_5934_1c6a_1f83, "OUTFIT_REMOVE_ITEM"),
    (0xe06c_2f16_1ac9_8a65, "OUTFIT_SET_ITEM_VARIANT"),
    (0xafa0_9f8b_eeee_7fb7, "OUTFIT_REQUEST_ID"),
    (0xfcb8_dfe9_6657_55db, "OUTFIT_REQUEST_IS_LOADED"),
    (0x33e8_0177_b03d_a5b6, "PED_APPLY_OUTFIT_REQUEST"),
    (0xd91a_a37e_72b9_1618, "PED_STRIP_ITEM"),
    (0xb954_8c32_bd16_dc09, "PED_IS_WEARING"),
    (0xf467_a691_a6ac_dfdf, "GET_GAMEPLAY_CAM_COORD"),
    (0xa7d6_a859_fdad_2d4a, "GET_GAMEPLAY_CAM_ROT"),
    (0x3113_91af_0956_91a5, "GET_GAMEPLAY_CAM_FOV"),
    (0x13d4_be90_acad_1fda, "GET_FINAL_RENDERED_CAM_COORD"),
    (0x7a22_d935_9fd9_7a42, "GET_FINAL_RENDERED_CAM_ROT"),
    (0xe1af_7095_fb50_8868, "GET_FINAL_RENDERED_CAM_FOV"),
    (0x5c1a_a3df_0cd6_0c71, "GET_FINAL_RENDERED_CAM_NEAR_CLIP"),
    (0x8f2a_f590_9d14_2522, "GET_FINAL_RENDERED_CAM_FAR_CLIP"),
    (0x46f6_1f88_9670_ba90, "IS_AIM_CAM_ACTIVE"),
    (0x89b0_28fb_eac5_2ba8, "DOES_CAM_EXIST"),
    (0x9ec7_ff37_78d6_a435, "SET_CAM_ACTIVE"),
    (0xe7ef_4719_9c10_3381, "IS_CAM_ACTIVE"),
    (0x3ac9_2c60_bbea_0759, "IS_CAM_RENDERING"),
    (0x55e8_42d4_a870_70e3, "IS_CAM_INTERPOLATING"),
    (0x611b_6219_0611_82be, "SET_CAM_COORD"),
    (0xf528_78e6_9c20_597e, "SET_CAM_ROT"),
    (0x7726_2bd6_d899_91a6, "SET_CAM_FOV"),
    (0x8d59_ec9b_56db_fd7d, "SET_CAM_NEAR_CLIP"),
    (0x09cf_deee_a1cd_7e84, "SET_CAM_FAR_CLIP"),
    (0x47c2_b2f5_5b84_4000, "SET_CAM_PARAMS"),
    (0x783e_5370_74ea_51d6, "SET_CAM_ACTIVE_WITH_INTERP"),
    (0x904f_5a6d_023f_2080, "ATTACH_CAM_TO_ENTITY"),
    (0xf8b2_c59e_03d7_9819, "POINT_CAM_AT_ENTITY"),
    (0x14aa_6aa9_fa4b_e224, "DETACH_CAM"),
    (0xca83_8e0e_35e4_cf5c, "STOP_CAM_POINTING"),
    (0x2faf_2b18_0658_430a, "SHAKE_CAM"),
    (0x8f99_eb4f_4873_3b4b, "STOP_CAM_SHAKING"),
    (0x28cd_fea6_d114_bfd4, "IS_CAM_SHAKING"),
    (0x3ae9_0dd3_1506_f196, "SHAKE_SCRIPT_GLOBAL"),
    (0xcd53_fc84_3770_2511, "STOP_SCRIPT_GLOBAL_SHAKING"),
    (0xafad_fad6_264c_e4b9, "SHAKE_GAMEPLAY_CAM"),
    (0x3b5b_b7c7_a8f1_ca0a, "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE"),
    (0x6f04_9a06_1f21_bc2d, "STOP_GAMEPLAY_CAM_SHAKING"),
    (0x5f5b_2410_15b3_a0b5, "IS_GAMEPLAY_CAM_SHAKING"),
    (0xd560_fcbb_94ed_0ee3, "GET_CAM_COORD"),
    (0xdab1_8776_6406_94a8, "GET_CAM_ROT"),
    (0xf594_f09f_7efe_2cd5, "GET_CAM_FOV"),
    (0xa26e_8711_4765_9f51, "GET_CAM_FAR_CLIP"),
    (0x70b4_2cf6_6aa5_122a, "SET_FOCUS_ENTITY"),
    (0x81bf_65ac_657c_d72e, "IS_FOCUS_OVERRIDDEN"),
    (0x7d62_226d_37f5_8b53, "SET_PED_RELATIONSHIP_GROUP"),
    (0xae78_6617_524c_0df9, "SET_PED_DEFAULT_RELATIONSHIP_GROUP"),
    (0xc8a5_c852_40da_1476, "SET_RELATIONSHIP_BETWEEN_GROUPS"),
    (0x79cd_772a_880e_4147, "GET_SCRIPT_TASK_STATUS"),
    (0x73b0_8edd_443f_0130, "CLEAR_PED_TASKS_EX"),
    (0xa270_090d_76b2_6a72, "CLEAR_SCRIPT_TASK"),
    (0xe289_0029_cd45_bc3a, "TASK_NAV_TO_COORD"),
    (0x42df_04cf_8f2d_2b40, "TASK_NAV_TO_ENTITY"),
    (0x1fbf_2ed1_9e1c_9f48, "TASK_FOLLOW_OFFSET"),
    (0x5038_59e2_5f49_3741, "TASK_WANDER"),
    (0x6794_53dc_5eb4_a040, "TASK_STAND_STILL"),
    (0x6780_e0c2_6c46_c5c8, "TASK_ACHIEVE_HEADING"),
    (0xeeac_ac53_a52d_c2bf, "TASK_TURN_TO_FACE_ENTITY"),
    (0x9202_8316_02ba_e8a5, "TASK_FLEE_ENTITY"),
    (0x40b4_9b1b_a7bd_7db7, "TASK_FLEE_COORD"),
    (0xf845_3b7b_0e99_1b7b, "TASK_COMBAT_PED"),
    (0x5d64_2a68_7e7d_4a9e, "TASK_COMBAT_AREA"),
    (0x7c83_4083_1ac2_e852, "TASK_ENTER_VEHICLE"),
    (0x4cc6_1ed6_3bd6_2311, "TASK_LEAVE_VEHICLE"),
    (0xc310_1d11_e6a5_114e, "TASK_DRIVE_TO_COORD"),
    (0x62cc_82ff_b7fe_bd6a, "TASK_CRUISE"),
    (0x59fe_b2b0_05d1_3387, "START_WORLD_FIRE"),
    (0x8a54_2395_08f7_d679, "START_WORLD_FIRE_EX"),
    (0x0c14_16c0_2031_7316, "START_PED_FIRE"),
    (0x9105_b6b4_3cb6_11e1, "START_PED_FIRE_EX"),
    (0xf572_d40e_6e37_c972, "SET_VEHICLE_TINT_RGB"),
    (0x67ab_7a08_3869_3a63, "GET_VEHICLE_PART_STATE"),
    (0xbaf4_5734_dd93_7c4e, "ADD_VEHICLE_CUSTOM_ITEM"),
    (0xf8d9_720a_b963_3c40, "REMOVE_VEHICLE_CUSTOM_ITEM"),
    (0x0522_993d_5719_2214, "IS_VEHICLE_TYRE_BURST"),
    (0x7ebe_f0d1_e7e8_8c8d, "SET_VEHICLE_TYRE_BURST"),
    (0xe96d_f8fd_94b9_3678, "SET_VEHICLE_TYRE_FIXED"),
    (0xcaef_901a_142f_5b16, "SET_VEHICLE_TYRES_CAN_BURST"),
    (0x04a1_1805_2839_f2cc, "GET_VEHICLE_TYRES_CAN_BURST"),
    (0x079c_c8ac_d422_f8fd, "GET_RELATIONSHIP_TIER"),
    (0x3f29_bc09_7139_e9e0, "SET_RELATIONSHIP_TIER"),
    (0xd91f_18c8_268d_cf73, "IS_RELATIONSHIP_BROKEN"),
    (0x7fde_211b_f54d_8dd8, "IS_RELATIONSHIP_LOCKED"),
    (0x6fd0_83ff_cf8d_1155, "GET_TEMPERAMENT_TIER"),
    (0xdbc5_fd94_e329_b1b7, "GET_TEMPERAMENT_SCORE"),
    (0x4fa3_a918_d3a6_2600, "SET_TEMPERAMENT_SCORE"),
    (0xb99b_a0e3_611e_ffbb, "SET_IRREDEEMABLE_STATE"),
];

/// Writes the natives of [`USED`] into a fake image (`write(offset, bytes)`):
/// its headers with an exception table listing them, their handlers, the
/// code they lead to, the lock.
#[cfg(test)]
pub(crate) fn write_fake(write: &dyn Fn(usize, &[u8])) {
    write_headers(write, &USED.iter().map(|n| (n.at, n.at + bytes(n.hex).len())).collect::<Vec<_>>());
    for n in &USED {
        write(n.at, &bytes(n.hex));
        for h in n.helpers.iter().chain(&LOCK) {
            write(h.at, &bytes(h.hex));
        }
    }
}

/// Where a fake image's exception table goes.
#[cfg(test)]
const FAKE_PDATA: usize = 0x10_0000;

/// A fake image's headers: MZ, PE32+, its exception table at
/// [`FAKE_PDATA`] listing `functions` (begin, end).
#[cfg(test)]
fn write_headers(write: &dyn Fn(usize, &[u8]), functions: &[(usize, usize)]) {
    let mut head = vec![0u8; 0x200];
    head[..2].copy_from_slice(b"MZ");
    head[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    head[0x80..0x84].copy_from_slice(b"PE\0\0");
    head[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
    head[0x120..0x124].copy_from_slice(&(FAKE_PDATA as u32).to_le_bytes());
    head[0x124..0x128].copy_from_slice(&(functions.len() as u32 * 12).to_le_bytes());
    write(0, &head);
    let mut table = Vec::new();
    for (begin, end) in functions {
        table.extend((*begin as u32).to_le_bytes());
        table.extend((*end as u32).to_le_bytes());
        table.extend(0u32.to_le_bytes());
    }
    write(FAKE_PDATA, &table);
}

/// Takes `address` as the verified handler of `name` in the image at
/// `base` (a test's fake handler).
#[cfg(test)]
pub(crate) fn set_verified(base: usize, name: &'static str, address: usize) {
    let mut verified = VERIFIED.lock().unwrap_or_else(|e| e.into_inner());
    match verified.iter_mut().find(|(b, _)| *b == base) {
        Some((_, ok)) => {
            ok.insert(name, address);
        }
        None => verified.push((base, HashMap::from([(name, address)]))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    /// Where the `e8`/`e9` (call/jmp rel32) bytes of `hex` at `at` lead
    /// (every such byte taken as an instruction: enough to find a target).
    fn targets(at: usize, hex: &str) -> Vec<usize> {
        let b = bytes(hex);
        (0..b.len().saturating_sub(4))
            .filter(|&p| matches!(b[p], 0xe8 | 0xe9))
            .map(|p| (at + p + 5).wrapping_add_signed(i32::from_le_bytes(b[p + 1..p + 5].try_into().unwrap()) as isize))
            .collect()
    }

    /// Where a rip-relative operand of `hex` at `at` points: its
    /// displacement at `disp`, the instruction ending at `next`.
    fn global(at: usize, hex: &str, disp: usize, next: usize) -> usize {
        let b = bytes(hex);
        (at + next).wrapping_add_signed(i32::from_le_bytes(b[disp..disp + 4].try_into().unwrap()) as isize)
    }

    fn native(name: &str) -> &'static Native {
        USED.iter().find(|n| n.name == name).unwrap()
    }

    fn helper(at: usize) -> &'static Helper {
        USED.iter().flat_map(|n| n.helpers.iter()).chain(&LOCK).find(|h| h.at == at).unwrap()
    }

    /// Each native used names itself (its identification path loads its
    /// hash), takes and releases the script command lock, and leads to the
    /// game code the module's notes say.
    #[test]
    fn the_used_natives_are_the_ones_described() {
        let none = |_: usize, _: usize| None;
        for n in &USED {
            let code = bytes(n.hex);
            let (hash, load) = identify(&code, n.at, &none).unwrap_or_else(|| panic!("{}", n.name));
            assert_eq!(hash, n.hash, "{}", n.name);
            assert!(load > n.at && load < n.at + code.len());
            assert!(targets(n.at, n.hex).contains(&LOCK[0].at), "{}", n.name);
            assert!(targets(n.at, n.hex).contains(&LOCK[1].at), "{}", n.name);
            for h in n.helpers.iter().chain(&LOCK) {
                assert_eq!(bytes(h.hex).len() * 2, h.hex.len(), "{}", h.what);
            }
            assert_eq!(hash_of(n.name), Some(n.hash));
        }
        // The player's ped handle: the handler calls it; it reads the
        // player's ped global (`mov rcx, [rip+d]` at +0xb) and jumps to the
        // handle maker.
        let ped = native(PLAYER_PED_ID);
        assert!(targets(ped.at, ped.hex).contains(&0x517_2940));
        assert_eq!(global(0x517_2940, helper(0x517_2940).hex, 0xe, 0x12), 0xab5_6e38);
        assert!(targets(0x517_2940, helper(0x517_2940).hex).contains(&0x2a_6520));
        // The position: the handler, the lookup, the copy.
        assert!(targets(0x3c0_9d00, native(GET_ENTITY_COORDS).hex).contains(&0x35_0100));
        assert!(targets(0x35_0100, helper(0x35_0100).hex).contains(&0x35_0170));
        assert!(targets(0x35_0100, helper(0x35_0100).hex).contains(&0x35_0150));
        // The set: handler -> first wrapper -> second -> the set.
        assert!(targets(0x3c1_3760, native(SET_ENTITY_COORDS).hex).contains(&0x5c3_0260));
        let wrappers = targets(0x5c3_0260, helper(0x5c3_0260).hex);
        assert!(wrappers.contains(&0x5c3_02b0) && wrappers.contains(&0x5c3_0320));
        // The clock: the handler -> its command -> the set clock thunk that
        // `title_cheats` compares; the hours getter reads the clock.
        assert!(targets(0x3cd_69a0, native(SET_CLOCK_TIME).hex).contains(&0x3cd_e5e0));
        assert!(targets(0x3cd_e5e0, helper(0x3cd_e5e0).hex).contains(&0x301_3920));
        assert!(targets(0x3cd_0e10, native(GET_CLOCK_HOURS).hex).contains(&0x3ce_3130));
        assert_eq!(global(0x3ce_3130, helper(0x3ce_3130).hex, 2, 6), 0xab5_cdd0);
        // The heading: handler -> its getter, which takes the entity (or
        // its vehicle) and calls atan2f through the import (`ff 15`).
        assert!(targets(0x3c0_9ed0, native(GET_ENTITY_HEADING).hex).contains(&0x35_0170));
        assert!(targets(0x3c0_9ed0, native(GET_ENTITY_HEADING).hex).contains(&0x208_4fa0));
        assert!(targets(0x208_4fa0, helper(0x208_4fa0).hex).contains(&0x35_0200));
        assert!(bytes(helper(0x208_4fa0).hex).windows(2).any(|w| w == [0xff, 0x15]));
        assert!(targets(0x3c1_3b80, native(SET_ENTITY_HEADING).hex).contains(&0x3c2_7550));
        // The game minute: handler -> thunk -> the set of its global, which
        // the reader reads too.
        assert!(targets(0x3cd_7780, native(SET_MILLISECONDS_PER_GAME_MINUTE).hex).contains(&0x3cd_d800));
        assert!(targets(0x3cd_d800, helper(0x3cd_d800).hex).contains(&0x301_38d0));
        assert_eq!(global(0x301_38d0, helper(0x301_38d0).hex, 0x0d, 0x11), GAME_MINUTE);
        assert_eq!(global(0x103_44a0, helper(0x103_44a0).hex, 0x9, 0xd), GAME_MINUTE);
        // The weather: handler -> state -> lookup and from/to.
        assert!(targets(0x3e9_2010, native(SET_CURR_WEATHER_STATE).hex).contains(&0x3e9_5200));
        let state = targets(0x3e9_5200, helper(0x3e9_5200).hex);
        assert!(state.contains(&0x1cd_5210) && state.contains(&0x237_0db0));
        assert_eq!(global(0x1cd_5210, helper(0x1cd_5210).hex, 0x3b, 0x3f), WEATHER_TYPES);
        assert_eq!(global(0x1cd_5210, helper(0x1cd_5210).hex, 0x2a, 0x2e), WEATHER_TYPE_COUNT);
        // The densities: handler -> thunk -> the clamp of its global, which
        // the per-frame reset writes back to 1.
        for (name, thunk, clamp, at, reset) in [
            (VEHICLE_DENSITY_FRAME_1, 0x4aa_0520, 0x95_c720, 0xa4a_7d14, 0x95_c700),
            (VEHICLE_DENSITY_FRAME_2, 0x4a9_e390, 0x310_91c0, 0xa4a_7d18, 0x95_c700),
            (VEHICLE_DENSITY_FRAME_3, 0x4aa_0e80, 0x95_c760, 0xa4a_7d20, 0x95_c700),
            (PED_DENSITY_FRAME_1, 0x4be_15a0, 0x3b6_d4f0, 0x6dd_5880, 0x62_f310),
            (PED_DENSITY_FRAME_2, 0x4bd_f080, 0x3b6_d500, 0x6dd_5888, 0x62_f310),
            (PED_DENSITY_FRAME_3, 0x4bd_f5b0, 0x3b6_d520, 0x6dd_588c, 0x62_f310),
        ] {
            let n = native(name);
            assert!(targets(n.at, n.hex).contains(&thunk), "{name}");
            assert!(targets(thunk, helper(thunk).hex).contains(&clamp), "{name}");
            let c = bytes(helper(clamp).hex);
            // The last instruction before `ret`: a store to the global.
            assert_eq!(global(clamp, helper(clamp).hex, c.len() - 5, c.len() - 1), at, "{name}");
            assert!(n.helpers.iter().any(|h| h.at == reset), "{name}");
        }
        // The resets: `mov dword [+0xa4a7d20], 1.0` and `vmovlps
        // [+0xa4a7d14]` (+0xa4a7d14 and +0xa4a7d18); a 32-byte store of 1.0
        // at +0x6dd5880.
        assert_eq!(global(0x95_c700, helper(0x95_c700).hex, 0xb, 0x13), 0xa4a_7d20);
        assert_eq!(global(0x95_c700, helper(0x95_c700).hex, 0x17, 0x1b), 0xa4a_7d14);
        assert_eq!(global(0x62_f310, helper(0x62_f310).hex, 0xd, 0x11), 0x6dd_5880);
        // The persistent vehicle densities: handler -> thunk -> the store
        // into the cap (reset: 1.0 into the same store); the cap is what the
        // vehicle density reader takes its min with.
        for (name, thunk, store, cap) in [
            (SET_RANDOM_VEHICLE_DENSITY, 0x4aa_4180, 0x310_9200, RANDOM_VEHICLE_CAP),
            (SET_PARKED_VEHICLE_DENSITY, 0x4aa_0e90, 0x310_9210, PARKED_VEHICLE_CAP),
            (RESET_RANDOM_VEHICLE_DENSITY, 0x4ab_bb10, 0x310_9200, RANDOM_VEHICLE_CAP),
            (RESET_PARKED_VEHICLE_DENSITY, 0x4ab_b880, 0x310_9210, PARKED_VEHICLE_CAP),
        ] {
            let n = native(name);
            assert!(targets(n.at, n.hex).contains(&thunk), "{name}");
            assert!(targets(thunk, helper(thunk).hex).contains(&store), "{name}");
            assert_eq!(global(store, helper(store).hex, 4, 8), cap, "{name}");
        }
        let reader = bytes(helper(0x513_f300).hex);
        assert_eq!(global(0x513_f300, helper(0x513_f300).hex, reader.len() - 5, reader.len() - 1), RANDOM_VEHICLE_CAP);
        assert_eq!(global(0x513_f300, helper(0x513_f300).hex, 4, 8), FRAME_DENSITIES[0]);
        assert_eq!(global(0x4ed_4f00, helper(0x4ed_4f00).hex, 4, 8), FRAME_DENSITIES[3]);
        assert_eq!(global(0xe_9f40, helper(0xe_9f40).hex, 4, 8), FRAME_DENSITIES[4]);
        assert_eq!(global(0x4ea_8430, helper(0x4ea_8430).hex, 9, 0xd), FRAME_DENSITIES[7]);
        let product = targets(0x4ea_8430, helper(0x4ea_8430).hex);
        assert!(product.contains(&0x4ea_85a0) && product.contains(&0x4ed_4f00));
        // The proofs: handler -> the ped -> the command; clear likewise.
        let proofs = targets(0x4bd_82b0, native(SET_ENTITY_PROOFS_ALL).hex);
        assert!(proofs.contains(&0x526_e340) && proofs.contains(&0x4be_1c20));
        let set = targets(0x4be_1c20, helper(0x4be_1c20).hex);
        assert!(set.contains(&0x62_fc50) && set.contains(&0x62_fb00));
        let clear = targets(0x4bd_4dc0, native(CLEAR_PED_PROOFS).hex);
        assert!(clear.contains(&0x526_e340) && clear.contains(&0x4be_4460));
        assert!(targets(0x4be_4460, helper(0x4be_4460).hex).contains(&0x39_2ef0));
        // The names' hashes are distinct.
        let mut hashes: Vec<u64> = NAMES.iter().map(|n| n.0).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), NAMES.len());
        assert_eq!(hash_of("GET_GAME_TIMER"), Some(0x582c_0998_b098_1713));
        assert_eq!(hash_of("NO_SUCH_NATIVE"), None);
    }

    /// Slots: a vector is x and y in the first, z in the second.
    #[test]
    fn a_vector_takes_two_slots() {
        let s = vector([1.5, -2.0, 300.25]);
        assert_eq!(s[0] as u32, 1.5f32.to_bits());
        assert_eq!((s[0] >> 32) as u32, (-2.0f32).to_bits());
        assert_eq!(s[1], u64::from(300.25f32.to_bits()));
        assert_eq!(unvector(s), [1.5, -2.0, 300.25]);
        assert_eq!(float(1.0), 0x3f80_0000);
    }

    /// Memory of our own standing in for the image.
    struct Fake {
        base: usize,
    }

    impl Fake {
        fn new(size: usize) -> Fake {
            // SAFETY: a reservation of our own.
            let base = unsafe { VirtualAlloc(std::ptr::null(), size, MEM_RESERVE, PAGE_READWRITE) } as usize;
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

    /// A fake handler: `cmp dword [rcx+0x10], 0 ; js identify`, then the
    /// first argument and the count as the result's two slots; its
    /// identification path writes `hash` into the first slot. `mov_first`:
    /// a `mov rsi, rcx` between the compare and the `js`, and a `js rel32`.
    fn fake_handler(hash: u64, mov_first: bool) -> Vec<u8> {
        // mov rax,[rcx] ; mov rax,[rax] ; mov rdx,[rcx+8] ; mov [rdx],rax ;
        // movsxd rax,dword [rcx+0x10] ; mov [rdx+8],rax ; ret
        let body = [
            0x48, 0x8b, 0x01, 0x48, 0x8b, 0x00, 0x48, 0x8b, 0x51, 0x08, 0x48, 0x89, 0x02, 0x48, 0x63, 0x41, 0x10, 0x48, 0x89, 0x42, 0x08, 0xc3,
        ];
        let mut code = vec![0x83, 0x79, 0x10, 0x00];
        if mov_first {
            code.extend([0x48, 0x89, 0xce, 0x0f, 0x88]);
            code.extend((body.len() as i32).to_le_bytes());
        } else {
            code.extend([0x78, body.len() as u8]);
        }
        code.extend(body);
        // mov rax,[rcx] ; mov rdx, hash ; mov [rax],rdx ; ret
        code.extend([0x48, 0x8b, 0x01, 0x48, 0xba]);
        code.extend(hash.to_le_bytes());
        code.extend([0x48, 0x89, 0x10, 0xc3]);
        code
    }

    /// The handlers of a fake image are found through its exception table:
    /// both forms of the `js`, a function that is no handler left out, a
    /// hash two functions give left out; a call passes the slots, the count
    /// and gets the result.
    #[test]
    fn a_fake_images_handlers_resolve_and_are_called() {
        let fake = Fake::new(0x20_0000);
        assert!(scan(fake.base).is_err());
        let (a, b, c, d, e) = (0x1000, 0x1100, 0x1200, 0x1300, 0x1400);
        fake.write(a, &fake_handler(0x1111, false));
        fake.write(b, &fake_handler(0x2222, true));
        fake.write(c, &[0x31, 0xc0, 0xc3]);
        fake.write(d, &fake_handler(0x3333, false));
        fake.write(e, &fake_handler(0x3333, true));
        write_headers(&|at, b| fake.write(at, b), &[(a, a + 0x60), (b, b + 0x60), (c, c + 3), (d, d + 0x60), (e, e + 0x60)]);
        let table = scan(fake.base).unwrap();
        assert_eq!((table.len(), table.functions, table.ambiguous), (2, 4, 1));
        assert_eq!(table.get(0x1111), Some(a));
        assert_eq!(table.get(0x2222), Some(b));
        assert_eq!(table.get(0x3333), None);
        // SAFETY: our fake handler, which reads one slot and writes two.
        let ret = unsafe { call(fake.base + a, &[77, 5]) };
        assert_eq!(ret, [77, 2, 0, 0]);
        // SAFETY: as above (it reads the zeroed first slot).
        let ret = unsafe { call(fake.base + b, &[]) };
        assert_eq!(ret, [0, 0, 0, 0]);
    }

    /// The natives used are offered where all their bytes are the expected
    /// ones and their hash resolves to them; one byte of the code one leads
    /// to takes that one away, saying why.
    #[test]
    fn a_used_native_is_offered_only_on_the_expected_code() {
        let fake = Fake::new(0x600_0000);
        assert!(verify(fake.base).iter().all(|(_, a)| a.is_err()));
        assert!(handler(fake.base, GET_CLOCK_HOURS).is_err());
        write_fake(&|at, b| fake.write(at, b));
        assert!(verify(fake.base).iter().all(|(_, a)| a.is_ok()));
        assert_eq!(handler(fake.base, GET_CLOCK_HOURS), Ok(fake.base + 0x3cd_0e10));
        assert_eq!(resolve(fake.base, native(SET_CLOCK_TIME).hash), Some(fake.base + 0x3cd_69a0));
        fake.write(0x3ce_3131, &[0x0d]);
        for (name, allowed) in verify(fake.base) {
            if name == GET_CLOCK_HOURS {
                assert!(allowed.unwrap_err().contains("clock hours (+0x3ce3130) differs"));
            } else {
                assert!(allowed.is_ok(), "{name}");
            }
        }
        assert!(handler(fake.base, GET_CLOCK_HOURS).is_err());
        assert!(handler(fake.base, SET_CLOCK_TIME).is_ok());
    }

    /// The game's own image (`VICTORY_TITLE_EXE`, its path), mapped as an
    /// image resource (read only, nothing run, not relocated): its handlers
    /// resolve and the natives used are offered. Run by hand:
    /// `cargo test -p victory-hle --lib the_game_image -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn the_game_image_resolves() {
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW};
        let path = std::env::var("VICTORY_TITLE_EXE").expect("VICTORY_TITLE_EXE: the path of game_scarlett_master.exe");
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // SAFETY: maps the file as a read-only image resource.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_IMAGE_RESOURCE) };
        assert!(!module.is_null());
        // (The low bits of a resource mapping's handle are flags.)
        let base = module as usize & !0xffff;
        let started = std::time::Instant::now();
        let table = scan(base).unwrap();
        println!("{} handlers resolve ({} functions, {} hashes ambiguous) in {:?}", table.len(), table.functions, table.ambiguous, started.elapsed());
        let named = NAMES.iter().filter(|(h, _)| table.get(*h).is_some()).count();
        println!("{named} of {} names resolve", NAMES.len());
        let verified = verify(base);
        for (name, allowed) in &verified {
            println!("{name}: {allowed:?}");
            assert!(allowed.is_ok(), "{name}");
        }
        // The bench scene's natives among them, each its hash's handler.
        for name in [
            GET_ENTITY_HEADING,
            SET_ENTITY_HEADING,
            SET_MILLISECONDS_PER_GAME_MINUTE,
            SET_CURR_WEATHER_STATE,
            SET_ENTITY_PROOFS_ALL,
            CLEAR_PED_PROOFS,
            SET_RANDOM_VEHICLE_DENSITY,
            SET_PARKED_VEHICLE_DENSITY,
            RESET_RANDOM_VEHICLE_DENSITY,
            RESET_PARKED_VEHICLE_DENSITY,
            SET_GAMEPLAY_CAM_HEADING_PITCH,
            GET_GAMEPLAY_CAM_ROT,
            IDLE_BYTE_CANDIDATE,
        ]
        .into_iter()
        .chain(DENSITY_FRAME)
        {
            let n = native(name);
            assert!(verified.iter().any(|(v, a)| *v == name && a.is_ok()), "{name}");
            assert_eq!(table.get(n.hash), Some(n.at), "{name}");
            assert_eq!(handler(base, name), Ok(base + n.at), "{name}");
            println!("{name}: {:#018x} at +{:#x}", n.hash, n.at);
        }
        // SAFETY: our mapping.
        unsafe { FreeLibrary(module) };
    }
}
