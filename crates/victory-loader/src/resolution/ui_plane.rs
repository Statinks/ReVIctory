//! The interface on its own presented plane (`VICTORY_UI_PLANE=1`, off by
//! default): the title lays out its interface at 3840x2160 and presents it
//! as a second plane over the scene, as on Series S, and victory-gpu's
//! compositor (`compose`, `VICTORY_PLANES` on by default) puts it over the
//! scene. On a wide output (`VICTORY_DISPLAY_WIDE`) the compositor keeps it
//! 16:9 in a centred band (`compose::ui_band`, `VICTORY_UI_LETTERBOX`).
//!
//! Ported from avatarmanz-7900xtx (its `resolution/ui_plane.rs` at
//! ce44132e: the general form and the wide pools; its 720p-only form,
//! `VICTORY_UI_PLANE_720`, is left out).

use super::{OUTPUT, Site};
use std::ffi::OsStr;

/// Whether the plane is asked for and can be had at `output`: a 16:9 size
/// under 3840x2160, or with the wide switch (`wide`) a wide one of
/// [`super::parse_wide`]; `VICTORY_UI_PLANE=1` and the compositor not off
/// (`VICTORY_PLANES=0`).
pub(super) fn requested_any(output: (u32, u32), wide: bool, setting: Option<&OsStr>, planes: Option<&OsStr>) -> bool {
    let size = matches!(output, (1280, 720) | (1664, 936) | (1920, 1080) | (2560, 1440))
        || (wide && super::parse_wide(&format!("{}x{}", output.0, output.1)).is_some());
    size && setting == Some(OsStr::new("1")) && planes != Some(OsStr::new("0"))
}

// The display initializer chooses a 64 MiB pool for the single plane and
// an 82 MiB pool for the split display. The plane's pool must fit both
// pairs of buffers, including the interface at 3840x2160.
const SINGLE_POOL: [u8; 4] = (64u32 << 20).to_le_bytes();
pub(super) const POOL: Site = Site {
    at: 0x247ad4b,
    what: "display planes' pool",
    bytes: &SINGLE_POOL,
};

/// The pool for a scene of `output` and the interface at 3840x2160, two
/// buffers each at four bytes a pixel, with 4 MiB to spare, in whole
/// 2 MiB; never under the title's own split pool.
pub(super) fn pool_for(output: (u32, u32)) -> [u8; 4] {
    let pixels = u64::from(output.0) * u64::from(output.1) + 3840 * 2160;
    let bytes = (pixels * 8 + (4 << 20)).next_multiple_of(2 << 20);
    (bytes.max(82 << 20) as u32).to_le_bytes()
}

/// One 64 KiB-tiled RGBA8 scanout buffer of `width` x `height`, 64 KiB
/// aligned: a 64 KiB tile of four-byte texels is 128x128, so both sides go
/// up to a multiple of 128. (avatarmanz counts it with victory-formats'
/// `SW_64KB_D_X` layout, which this crate does not depend on; for an RGBA8
/// 2D texture of one mip that is the same padding.)
fn scanout_bytes(width: u32, height: u32) -> u64 {
    (u64::from(width.next_multiple_of(128)) * u64::from(height.next_multiple_of(128)) * 4).next_multiple_of(64 << 10)
}

/// [`pool_for`] for a wide scene: [`pool_for`]'s linear count leaves the
/// tiled buffers' padding to its 4 MiB of slack, which a 7680-wide scene
/// outgrows, so the tiled sizes are counted and the larger taken.
pub(super) fn wide_pool_for(output: (u32, u32)) -> [u8; 4] {
    let tiled = 2 * (scanout_bytes(output.0, output.1) + scanout_bytes(3840, 2160)) + (4 << 20);
    let tiled = tiled.next_multiple_of(2 << 20).max(82 << 20);
    (tiled.max(u64::from(u32::from_le_bytes(pool_for(output)))) as u32).to_le_bytes()
}

/// The single-plane pool for two tiled scanout buffers of a wide `output`
/// (the title's is 64 MiB, enough up to about 5600 wide).
pub(super) fn wide_single_pool_for(output: (u32, u32)) -> [u8; 4] {
    let bytes = (2 * scanout_bytes(output.0, output.1) + (4 << 20)).next_multiple_of(2 << 20);
    (bytes.max(64 << 20) as u32).to_le_bytes()
}

/// The padding after the title's last function (the code section ends at
/// +0x5f40966; its file bytes run to +0x5f40a00, all `int3`).
pub(super) const CAVE: Site = Site {
    at: 0x5f40980,
    what: "separate interface plane: the sizes' code",
    bytes: &[0xcc; 48],
};

/// How much of [`OUTPUT`] the size code replaces; the rest (screen size
/// set from eax and edi, the renderer told if the height changed) stays.
pub(super) const PREFIX: usize = 35;

/// What goes at [`OUTPUT`]: a jump to [`CAVE`], `int3` up to the part kept.
pub(super) fn jump_code() -> Vec<u8> {
    let mut code = OUTPUT.bytes.to_vec();
    code[0] = 0xe9;
    code[1..5].copy_from_slice(&((CAVE.at as i64 - (OUTPUT.at as i64 + 5)) as i32).to_le_bytes());
    code[5..PREFIX].fill(0xcc);
    code
}

/// What goes at [`CAVE`] for a scene of `width` x `height`: the settings'
/// output size, the interface's size 3840x2160 and its plane on, then back
/// to the part of [`OUTPUT`] kept. RSI holds the video settings there;
/// width and height are consecutive u32 fields in both
/// `resolutionFullscreen` and `uiResolution`.
pub(super) fn cave_code(width: u32, height: u32) -> Vec<u8> {
    let pack = |w: u32, h: u32| (u64::from(w) | u64::from(h) << 32).to_le_bytes();
    let mut c = vec![0x48, 0x8d, 0x8e]; // lea rcx, [rsi + uiOverlay]
    c.extend(0x1e8u32.to_le_bytes());
    c.extend([0x48, 0xb8]); // mov rax, packed scene size
    c.extend(pack(width, height));
    c.extend([0x48, 0x89, 0x41, 0x1c]); // resolutionFullscreen = rax
    c.extend([0x48, 0xba]); // mov rdx, packed interface size
    c.extend(pack(3840, 2160));
    c.extend([0x48, 0x89, 0x51, 0x04]); // uiResolution = rdx
    c.extend([0xc6, 0x01, 0x01]); // uiOverlay = true
    c.extend([0x8b, 0x79, 0x20]); // edi = output height; eax still holds width
    c.push(0xe9); // jmp to the part of OUTPUT kept
    let next = CAVE.at + c.len() + 4;
    c.extend((((OUTPUT.at + PREFIX) as i64 - next as i64) as i32).to_le_bytes());
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_general_form_jumps_to_the_padding_and_back() {
        let on = Some(OsStr::new("1"));
        assert!(requested_any((2560, 1440), false, on, None));
        assert!(!requested_any((3840, 2160), false, on, None));
        assert!(!requested_any((2560, 1440), false, None, None));
        assert!(!requested_any((2560, 1440), false, on, Some(OsStr::new("0"))));
        let jump = jump_code();
        assert_eq!(jump.len(), OUTPUT.bytes.len());
        assert_eq!(jump[PREFIX..], OUTPUT.bytes[PREFIX..]);
        assert_eq!(jump[0], 0xe9);
        let to = (OUTPUT.at + 5) as i64 + i64::from(i32::from_le_bytes(jump[1..5].try_into().unwrap()));
        assert_eq!(to, CAVE.at as i64);
        let cave = cave_code(2560, 1440);
        assert!(cave.len() <= CAVE.bytes.len());
        let back = (CAVE.at + cave.len()) as i64 + i64::from(i32::from_le_bytes(cave[cave.len() - 4..].try_into().unwrap()));
        assert_eq!(back, (OUTPUT.at + PREFIX) as i64);
        // The part of OUTPUT kept starts with `mov ebp, [screen height]`.
        assert_eq!(OUTPUT.bytes[PREFIX..PREFIX + 2], [0x8b, 0x2d]);
        assert_eq!(u64::from_le_bytes(cave[9..17].try_into().unwrap()), 2560 | 1440 << 32);
        assert_eq!(u64::from_le_bytes(cave[23..31].try_into().unwrap()), 3840 | 2160 << 32);
    }

    #[test]
    fn the_pool_grows_with_the_scene() {
        assert_eq!(u32::from_le_bytes(pool_for((1280, 720))), 82 << 20);
        assert_eq!(u32::from_le_bytes(pool_for((2560, 1440))), 96 << 20);
        assert_eq!(u32::from_le_bytes(pool_for((1920, 1080))), 84 << 20);
    }

    /// A wide scene takes the plane only with the wide switch, and its pool
    /// holds the tiled buffers: two scenes and two 4K interfaces.
    #[test]
    fn a_wide_scene_and_its_pool() {
        let on = Some(OsStr::new("1"));
        assert!(!requested_any((3440, 1440), false, on, None));
        assert!(requested_any((3440, 1440), true, on, None));
        assert!(requested_any((5120, 1440), true, on, None));
        assert!(!requested_any((2560, 1080), true, on, None));
        assert!(!requested_any((3840, 2160), true, on, None));
        assert!(!requested_any((3440, 1440), true, None, None));
        // 3440 is padded to 3456 and 1440 to 1536 rows by the 64 KiB tiles.
        assert_eq!(scanout_bytes(3440, 1440), 3456 * 1536 * 4);
        assert_eq!(scanout_bytes(3840, 2160), 3840 * 2176 * 4);
        for w in [2560, 3440, 3840, 5120, 6880, 7680] {
            let pool = u64::from(u32::from_le_bytes(wide_pool_for((w, 1440))));
            let need = 2 * (scanout_bytes(w, 1440) + scanout_bytes(3840, 2160));
            assert!(pool >= need + (2 << 20), "{w}: {pool} for {need}");
            assert!(pool >= u64::from(u32::from_le_bytes(pool_for((w, 1440)))));
            assert_eq!(pool % (2 << 20), 0);
            let single = u64::from(u32::from_le_bytes(wide_single_pool_for((w, 1440))));
            assert!(single >= 2 * scanout_bytes(w, 1440) && single >= 64 << 20 && single % (2 << 20) == 0, "{w}");
        }
        // The title's own 64 MiB holds two 3440x1440 buffers: nothing to grow.
        assert_eq!(u32::from_le_bytes(wide_single_pool_for((3440, 1440))), 64 << 20);
        assert!(u32::from_le_bytes(wide_single_pool_for((7680, 1440))) > 64 << 20);
        let cave = cave_code(3440, 1440);
        assert!(cave.len() <= CAVE.bytes.len());
        assert_eq!(u64::from_le_bytes(cave[9..17].try_into().unwrap()), 3440 | 1440 << 32);
    }
}
