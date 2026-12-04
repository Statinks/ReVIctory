//! The title's output size and render scale (`VICTORY_OUTPUT`,
//! `VICTORY_RENDER_SCALE`, `VICTORY_FFX_SCALE`, `VICTORY_UPSCALER`; each off
//! without it): places
//! in the title's code changed at load, each compared byte for byte first
//! and left alone, said so, if it differs (another build of the title).
//!
//! What the title does (game_scarlett_master.exe 1.0.2.1, image offsets):
//!
//! - **Output size.** Its settings (`settings.xml` in its storage,
//!   `video/resolutionFullscreen`, 3840x2160 as a Series X wrote it; read
//!   into the live settings at +0x204/+0x208, the defaults' 1920x1080 at
//!   +0x5b37a20 overwritten) are applied by +0x22434a0: from +0x224352b it
//!   hands them to +0x2478130, the one writer of the screen size
//!   (+0xa9438cc/+0xa9438d0), and when the height changes calls +0xd8c3a0.
//!   The back buffers (+0x247ad10, by +0x501f4a0 and +0xcc2780) take that
//!   size through the copy +0x5eb24f0 makes (+0x75e6fe0). The display mode
//!   list it matches against is its own (+0x5a38910: 1280x720, 1664x936,
//!   1920x1080, 2560x1440, 3840x2160 at 60 Hz, table +0x615c0c0), not the
//!   DXGI output's, which is why `VICTORY_DISPLAY_MODE` changes nothing.
//!   Here that block becomes: write the size asked for into the settings
//!   (+0x204/+0x208), then the title's own else-path (screen size set,
//!   +0xd8c3a0 if the height changed). Everything that reads the settings
//!   after it (the device parameters +0x1e0fb30, the render size +0x7b4e10)
//!   sees the same size. The back buffers' pool (64 MB on Series X) is
//!   checked to be used up but for 2 MB (+0x247af25, an `int3`); for another
//!   size that check is jumped over.
//! - **Render scale.** The upscaler the title picks (+0x7e93f0: 6, its own,
//!   except on Series S with a flag, 7, AMD FidelityFX) gives the render
//!   size from the output size (+0x7e92f0 → the upscaler's +0x50 method):
//!   its own (+0x7e9440) multiplies by a scale at +0x90 of it, set to 2/3 at
//!   +0x28f1e78 (so 2560x1440 for 4K, 1280x720 for 1080p);
//!   `VICTORY_RENDER_SCALE` replaces that constant (Series X; run res-4 at
//!   1.0). FidelityFX's (+0x28ef680, Series S) multiplies by 1.0 on Series X,
//!   2/3 on Series S; `VICTORY_FFX_SCALE` points its two loads at a constant
//!   in its padding (as pull request #53 did). That one is not safe: at 0.5
//!   on Series S (run res-6) FidelityFX's jitter phase count came back 0 and
//!   the title divided by it (+0x28f03e8) 49 s in.
//! - **Upscaler.** `VICTORY_UPSCALER=<kind>` makes the picker return
//!   `kind` (pull request #53): 6 the title's own, 7 FidelityFX.

use crate::frame_rate::Patched;

mod ui_plane;

/// Sizes the title has a display mode for (its own list, +0x615c0c0).
pub const MODES: [(u32, u32); 5] = [(1280, 720), (1664, 936), (1920, 1080), (2560, 1440), (3840, 2160)];

/// `VICTORY_OUTPUT=<w>x<h>`: one of [`MODES`], or with the wide switch on
/// ([`wide_on`]) a wide size ([`parse_wide`]). `None` if unset or not one
/// (said why).
pub fn asked_output() -> Option<(u32, u32)> {
    let spec = std::env::var("VICTORY_OUTPUT").ok()?;
    let wide = wide_on();
    let size = if wide { parse_wide(&spec) } else { parse_output(&spec) };
    if size.is_none() {
        let why = if wide {
            format!("VICTORY_OUTPUT={spec} refused by the wide display patch (VICTORY_DISPLAY_WIDE): {WIDE_SIZES}")
        } else if parse_wide(&spec).is_some() {
            format!("VICTORY_OUTPUT={spec}: a wide size; set VICTORY_DISPLAY_WIDE=1 for it")
        } else {
            format!("VICTORY_OUTPUT={spec}: expected one of the title's modes: 1920x1080, 2560x1440, 1280x720, 1664x936, 3840x2160")
        };
        tracing::warn!("resolution: {why}");
        eprintln!("VIctory: {why}");
    }
    size
}

pub fn parse_output(spec: &str) -> Option<(u32, u32)> {
    let size = parse_size(spec)?;
    MODES.contains(&size).then_some(size)
}

fn parse_size(spec: &str) -> Option<(u32, u32)> {
    let (w, h) = spec.trim().split_once(['x', 'X'])?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

/// The wide display patch (`VICTORY_DISPLAY_WIDE`; ported from the
/// avatarmanz fork 28bac9ab/ce44132e, itself after Kemerd/VIctory-NVIDIA-RT
/// 685f4c08, 3786a805): an output wider than 16:9 at 1440 high, 3440x1440
/// (21:9) or 5120x1440 (32:9), so that the title's own camera, culling and
/// motion vectors are made for the wide picture. The interface stays 16:9
/// only on its own plane (`VICTORY_UI_PLANE=1`, [`ui_plane`]), composed into
/// a centred band (victory-gpu's `compose::ui_band`); else it is stretched.
///
/// Only 1440 high, as Kemerd's patch: 2560x1080 or 16:10 are refused.
pub const WIDE_HEIGHT: u32 = 1440;
/// What [`parse_wide`] takes, for the refusals' log lines.
pub const WIDE_SIZES: &str = "a wide output is 1440 high and 2560 to 7680 wide in steps of 8 (3440x1440, 5120x1440); 2560x1080 and 16:10 are not possible";

/// A wide size: `<w>x1440`, `w` from 2560 to 7680 and a multiple of 8.
pub fn parse_wide(spec: &str) -> Option<(u32, u32)> {
    let (w, h) = parse_size(spec)?;
    (h == WIDE_HEIGHT && (2560..=7680).contains(&w) && w % 8 == 0).then_some((w, h))
}

/// The output the wide switch asks for, from the values of
/// `VICTORY_DISPLAY_WIDE` and `VICTORY_OUTPUT`: `Ok(None)` when the switch
/// is off (unset, empty or `0`); `1` takes `VICTORY_OUTPUT`'s size, a size
/// (Kemerd's form, `5120x1440`) is the output and must agree with
/// `VICTORY_OUTPUT` if that is set. An error says what is refused.
pub fn wide_output(wide: Option<&str>, output: Option<&str>) -> Result<Option<(u32, u32)>, String> {
    let Some(wide) = wide.map(str::trim).filter(|w| !w.is_empty() && *w != "0") else {
        return Ok(None);
    };
    let checked = |name: &str, spec: &str| {
        parse_wide(spec).ok_or_else(|| format!("{name}={spec} refused by the wide display patch: {WIDE_SIZES}"))
    };
    match (wide, output) {
        ("1", Some(output)) => checked("VICTORY_OUTPUT", output).map(Some),
        ("1", None) => Err(format!("VICTORY_DISPLAY_WIDE=1 needs VICTORY_OUTPUT=<width>x1440 ({WIDE_SIZES})")),
        (size, output) => {
            let size = checked("VICTORY_DISPLAY_WIDE", size)?;
            match output.map(|o| (o, parse_size(o))) {
                Some((o, found)) if found != Some(size) => Err(format!(
                    "VICTORY_DISPLAY_WIDE={}x{} and VICTORY_OUTPUT={o} disagree",
                    size.0, size.1
                )),
                _ => Ok(Some(size)),
            }
        }
    }
}

/// The title's own display mode list (+0x615c0c0, 16 bytes a mode: width,
/// height, refresh 60/1), its 2560x1440 entry. The title sizes its display
/// planes and its window from the mode of this list it matches the
/// settings' size to, not from the settings' size itself: the first wide
/// run (3440x1440, without this) drew the scene at 2/3 of 3440x1440 but its
/// window and presented planes stayed 2560x1440. With the wide switch this
/// entry becomes the wide size, so the list's 1440-high mode is the output
/// and display and scene agree. The 3840x2160 entry (+0x615c100, which the
/// PC FSR profile compares, `fsr_4k::STOCK_SDR_MODE`) stays as it is.
pub const WIDE_MODE: Site = Site {
    at: 0x615c0f0,
    what: "the title's 2560x1440 display mode",
    bytes: &[0x00, 0x0a, 0, 0, 0xa0, 0x05, 0, 0, 60, 0, 0, 0, 1, 0, 0, 0],
};

/// What goes at [`WIDE_MODE`] for a wide output: its width and height (the
/// refresh rate stays).
pub fn wide_mode_code(width: u32, height: u32) -> Vec<u8> {
    let mut c = width.to_le_bytes().to_vec();
    c.extend(height.to_le_bytes());
    c
}

/// The scene sizes of a `width` x `height` output whose sides are both even
/// and of the output's exact shape, from the smallest height up to `height`,
/// with the scale that gives each: the title (its own upscaler, +0x7e9440,
/// and FidelityFX's render size, +0x28ef680) multiplies in f32 and truncates
/// (`vcvttss2si`), so the scale is a tenth of a row above the exact ratio
/// and each size is checked to come out of that arithmetic. For 3440x1440
/// the heights are the multiples of 36 (the width 43/18 of it).
///
/// Odd sides are what this avoids: at 2/3 a 3440-wide output gives a
/// 2293.3-wide scene, truncated to 2293, and the title's half-size targets
/// came out 1146 and 1147 wide in the same run, with a white picture.
pub fn even_scenes(width: u32, height: u32) -> impl Iterator<Item = (f32, (u32, u32))> {
    (2..=height).step_by(2).filter_map(move |h| {
        let w = u64::from(width) * u64::from(h);
        if w % u64::from(height) != 0 || (w / u64::from(height)) % 2 != 0 {
            return None;
        }
        let w = (w / u64::from(height)) as u32;
        let scale = if h == height { 1.0 } else { (h as f32 + 0.1) / height as f32 };
        let scene = ((width as f32 * scale) as u32, (height as f32 * scale) as u32);
        (scene == (w, h)).then_some((scale, scene))
    })
}

/// The title's own render scale for a wide output when
/// `VICTORY_RENDER_SCALE` does not say: the smallest scale from 2/3 up of
/// [`even_scenes`] (2322x972 for 3440x1440). Not under 2/3: the title's
/// largest render size is max(2/3, scale) (+0x94), which would stay 2293
/// wide. `None` for a width that has no such scale before 1.0 (none of
/// [`parse_wide`]'s).
pub fn wide_render_scale(width: u32, height: u32) -> Option<(f32, (u32, u32))> {
    let first = (height * 2).div_ceil(3);
    even_scenes(width, height).find(|&(scale, (_, h))| h >= first && scale < 1.0)
}

/// The scene for the PC FSR upscaler on a wide output at a preset's
/// `ratio` (2/3 quality, 1/1.7 balanced, 1/2 performance): of
/// [`even_scenes`] under the output, the one whose height is nearest
/// `height * ratio` (the larger on a tie). For 3440x1440: quality 2322x972,
/// balanced 2064x864, performance 1720x720.
pub fn wide_fsr_scene(width: u32, height: u32, ratio: f32) -> Option<(f32, (u32, u32))> {
    let want = f64::from(height) * f64::from(ratio);
    even_scenes(width, height)
        .filter(|&(scale, _)| scale < 1.0)
        .min_by(|a, b| {
            let off = |s: &(f32, (u32, u32))| (f64::from(s.1.1) - want).abs();
            off(a).total_cmp(&off(b)).then(b.1.1.cmp(&a.1.1))
        })
}

/// Whether the wide switch is on in this process. The runner checks it
/// first (`wide_output`) and then leaves `VICTORY_DISPLAY_WIDE` set to the
/// size, or removes it, so here and in victory-gpu set means on.
pub fn wide_on() -> bool {
    std::env::var_os("VICTORY_DISPLAY_WIDE").is_some()
}

/// `VICTORY_RENDER_SCALE=<s>`, 0.5 to 1.0 (0.5: half the output's width and
/// height): the title's own upscaler's scale (Series X; 2/3 without it).
/// Tested at 1.0 (run res-4); below 2/3 the title's largest render size
/// (+0x94, max(2/3, scale)) stays at 2/3. `None` if unset or out of range
/// (said why).
pub fn asked_render_scale() -> Option<f32> {
    let spec = std::env::var("VICTORY_RENDER_SCALE").ok()?;
    let scale = parse_render_scale(&spec);
    if scale.is_none() {
        eprintln!("VIctory: VICTORY_RENDER_SCALE={spec}: expected 0.5 to 1.0");
    }
    scale
}

pub fn parse_render_scale(spec: &str) -> Option<f32> {
    spec.trim().parse::<f32>().ok().filter(|s| (0.5..=1.0).contains(s))
}

/// `VICTORY_FFX_SCALE=<s>`, 0.5 to 1.0: FidelityFX's render scale (Series
/// S). Crashed at 0.5 (run res-6); see the module's notes.
pub fn asked_ffx_scale() -> Option<f32> {
    let spec = std::env::var("VICTORY_FFX_SCALE").ok()?;
    let scale = parse_render_scale(&spec);
    if scale.is_none() {
        eprintln!("VIctory: VICTORY_FFX_SCALE={spec}: expected 0.5 to 1.0");
    }
    scale
}

/// `VICTORY_UPSCALER=<kind>`: 6 (the title's own) or 7 (FidelityFX).
pub fn asked_upscaler() -> Option<u32> {
    let spec = std::env::var("VICTORY_UPSCALER").ok()?;
    let kind = spec.trim().parse::<u32>().ok().filter(|k| matches!(k, 6 | 7));
    if kind.is_none() {
        eprintln!("VIctory: VICTORY_UPSCALER={spec}: expected 6 (the title's own) or 7 (FidelityFX)");
    }
    kind
}

/// A place to change: its offset in the image and the bytes there
/// (compared first; the replacement is at most as long).
pub struct Site {
    pub at: usize,
    pub what: &'static str,
    pub bytes: &'static [u8],
}

/// The screen size setter, its screen height, and what +0x22434a0 calls when
/// the height changed.
pub const SET_SCREEN_SIZE: usize = 0x2478130;
pub const SCREEN_HEIGHT: usize = 0xa9438d0;
pub const HEIGHT_CHANGED: usize = 0xd8c3a0;

/// +0x22434a0 from +0x224352b to +0x2243568: the settings' size handed to
/// the screen size.
pub const OUTPUT: Site = Site {
    at: 0x224352b,
    what: "settings' output size applied",
    bytes: &[
        0x8b, 0x0d, 0x9b, 0x03, 0x70, 0x08, // mov ecx, [+0xa9438cc]
        0x8b, 0x86, 0x04, 0x02, 0x00, 0x00, // mov eax, [rsi+204h]
        0x39, 0xc1, 0x75, 0x0d, // cmp ecx, eax ; jne
        0x8b, 0x96, 0x08, 0x02, 0x00, 0x00, // mov edx, [rsi+208h]
        0xe8, 0xea, 0x4b, 0x23, 0x00, 0xeb, 0x20, // call +0x2478130 ; jmp +0x2243568
        0x8b, 0xbe, 0x08, 0x02, 0x00, 0x00, // mov edi, [rsi+208h]
        0x8b, 0x2d, 0x7c, 0x03, 0x70, 0x08, // mov ebp, [+0xa9438d0]
        0x89, 0xc1, 0x89, 0xfa, // mov ecx, eax ; mov edx, edi
        0xe8, 0xd3, 0x4b, 0x23, 0x00, // call +0x2478130
        0x39, 0xfd, 0x74, 0x07, 0xb1, 0x01, // cmp ebp, edi ; je ; mov cl, 1
        0xe8, 0x38, 0x8e, 0xb4, 0xfe, // call +0xd8c3a0
    ],
};

/// +0x247ad10, after the back buffers are made in their pool (64 MB on
/// Series X, 82 MB on Series S, from +0x247ad45): `int3` unless less than
/// 2 MB of the pool is left over. Sized for 3840x2160; at 1920x1080 49 MB
/// are left (run res-1 stopped here). With another output size the check
/// becomes a jump over the `int3`; the pool stays as large.
pub const POOL_CHECK: Site = Site {
    at: 0x247af25,
    what: "back buffer pool's left-over check",
    bytes: &[0x48, 0x3d, 0xff, 0xff, 0x1f, 0x00, 0x76, 0x01, 0xcc], // cmp rax, 1FFFFFh ; jbe +1 ; int3
};

/// What goes at [`POOL_CHECK`]: `jmp +1` in place of `jbe +1`.
pub fn pool_check_code() -> Vec<u8> {
    let mut c = POOL_CHECK.bytes[..8].to_vec();
    c[6] = 0xeb;
    c
}

/// +0x1d488b1 in +0x1d488a0: `mov esi, 0x2c60`, the Series X pool of 64 KiB
/// units the title's transient (aliased) render targets are placed in:
/// 11,360 units, 710 MiB, sized for the console's 2560x1440 scene. Its
/// array of one 8-byte entry a unit (+0x75eaee0) has room for 0x4000. The
/// check at +0x2473e7f (`shl rcx, 10h; cmp rax, rcx; jbe +1; int3`) stops
/// the title when a frame's plan asks for more: run 20261204-070415 (21:9,
/// 3440x1440 output) asked 0x2c6e0000 bytes, 896 KiB over, and ended in
/// that `int3` after 76 minutes. From ReTerryDavis/ReVIctory
/// (`RT_ALIAS_POOL`, there for outputs over 4K; TrustNo1/Darner names the
/// same pool and check, `DARNER_SCENE_POOL_MB`). Grown to 0x4000 units
/// (1,024 MiB, the array's own size, nothing written past it) for any output
/// wider or taller than 2560x1440; `VICTORY_RT_ALIAS_POOL=0` leaves it.
pub const RT_ALIAS_POOL: Site = Site {
    at: 0x1d488b1,
    what: "Series X render-target alias pool size",
    bytes: &[0xbe, 0x60, 0x2c, 0x00, 0x00], // mov esi, 0x2c60
};

/// What goes at [`RT_ALIAS_POOL`] for `units` of 64 KiB (at most 0x4000).
pub fn rt_alias_pool_code(units: u32) -> Vec<u8> {
    let mut c = vec![0xbe];
    c.extend(units.min(0x4000).to_le_bytes());
    c
}

/// Whether an output of `w`x`h` gets the larger alias pool ([`RT_ALIAS_POOL`]).
pub fn rt_alias_pool_wanted(w: u32, h: u32, asked: Option<&std::ffi::OsStr>) -> bool {
    asked.is_none_or(|v| v != "0") && (w > 2560 || h > 1440)
}

/// The title's own upscaler, its method +0x28f1e70: `mov dword [rcx+90h],
/// 2/3` (the scale +0x7e9440 renders at).
pub const OWN_SCALE: Site = Site {
    at: 0x28f1e78,
    what: "the title's own upscaler's render scale",
    bytes: &[0xc7, 0x81, 0x90, 0x00, 0x00, 0x00, 0xab, 0xaa, 0x2a, 0x3f],
};

/// FidelityFX's render size method, +0x28ef680, and its padding: the scale
/// is 1.0 (+0x5fc6ed8) or, on Series S, 2/3 (+0x615d95c), loaded at +0x28
/// and +0x32.
pub const FFX_SCALE: Site = Site {
    at: 0x28ef680,
    what: "FidelityFX's render scale",
    bytes: &[
        0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28, 0x44, 0x89, 0xcb, 0x4c, 0x89, 0xc6, 0x48, 0x89, 0xd7, 0x49, 0x89,
        0xce, 0xe8, 0xa6, 0x5a, 0x78, 0xfd, 0x0f, 0xb6, 0xc0, 0x41, 0x89, 0x86, 0x90, 0x00, 0x00, 0x00, 0x84, 0xc0, 0x75, 0x0a,
        0xc5, 0xfa, 0x10, 0x05, 0x28, 0x78, 0x6d, 0x03, 0xeb, 0x08, 0xc5, 0xfa, 0x10, 0x05, 0xa2, 0xe2, 0x86, 0x03, 0xc5, 0xf2,
        0x2a, 0x54, 0x24, 0x70, 0xc5, 0xf2, 0x2a, 0xcb, 0xc5, 0xfa, 0x59, 0xc9, 0xc5, 0xfa, 0x2c, 0xc1, 0x89, 0x07, 0xc5, 0xfa,
        0x59, 0xc2, 0xc5, 0xfa, 0x2c, 0xc0, 0x89, 0x06, 0x48, 0x83, 0xc4, 0x28, 0x5b, 0x5f, 0x5e, 0x41, 0x5e, 0xc3, 0xcc, 0xcc,
        0xcc, 0xcc, 0xcc, 0xcc,
    ],
};

/// The upscaler picker, +0x7e93f0, to its first `ret`.
pub const PICKER: Site = Site {
    at: 0x7e93f0,
    what: "upscaler picker",
    bytes: &[
        0x48, 0x83, 0xec, 0x28, 0x80, 0x3d, 0x6d, 0xf0, 0x3a, 0x07, 0x00, 0x75, 0x09, 0x83, 0x3d, 0x68, 0xf0, 0x3a, 0x07, 0x00,
        0x74, 0x28, 0xe8, 0x35, 0xbd, 0x88, 0xff, 0x8a, 0x0d, 0x5b, 0xf0, 0x3a, 0x07, 0x80, 0xe1, 0x40, 0x80, 0xf9, 0x01, 0xb9,
        0x07, 0x00, 0x00, 0x00, 0x83, 0xd9, 0x00, 0x84, 0xc0, 0xb8, 0x06, 0x00, 0x00, 0x00, 0x0f, 0x45, 0xc1, 0x48, 0x83, 0xc4,
        0x28, 0xc3,
    ],
};

/// `rel32` from the end of an instruction at image offset `next` to `to`.
fn rel(to: usize, next: usize) -> [u8; 4] {
    ((to as i64 - next as i64) as i32).to_le_bytes()
}

/// What goes at [`OUTPUT`] for `width` x `height` (the same length).
pub fn output_code(width: u32, height: u32) -> Vec<u8> {
    let at = OUTPUT.at;
    let mut c = Vec::with_capacity(OUTPUT.bytes.len());
    c.push(0xb8); // mov eax, width
    c.extend(width.to_le_bytes());
    c.extend([0x89, 0x86, 0x04, 0x02, 0x00, 0x00]); // mov [rsi+204h], eax
    c.push(0xbf); // mov edi, height
    c.extend(height.to_le_bytes());
    c.extend([0x89, 0xbe, 0x08, 0x02, 0x00, 0x00]); // mov [rsi+208h], edi
    c.extend([0x8b, 0x2d]); // mov ebp, [screen height]
    c.extend(rel(SCREEN_HEIGHT, at + c.len() + 4));
    c.extend([0x89, 0xc1, 0x89, 0xfa]); // mov ecx, eax ; mov edx, edi
    c.push(0xe8); // call the setter
    c.extend(rel(SET_SCREEN_SIZE, at + c.len() + 4));
    let end = OUTPUT.bytes.len();
    c.extend([0x39, 0xfd, 0x74, (end - (c.len() + 4)) as u8]); // cmp ebp, edi ; je end
    c.extend([0xb1, 0x01, 0xe8]); // mov cl, 1 ; call
    c.extend(rel(HEIGHT_CHANGED, at + c.len() + 4));
    c.extend([0xeb, (end - (c.len() + 2)) as u8]); // jmp end
    c.resize(end, 0xcc);
    c
}

/// What goes at [`OWN_SCALE`] for `scale`.
pub fn own_scale_code(scale: f32) -> Vec<u8> {
    let mut c = OWN_SCALE.bytes[..6].to_vec();
    c.extend(scale.to_le_bytes());
    c
}

/// What goes at [`FFX_SCALE`] for `scale`: both loads read `scale`, written
/// into the padding at +0x64.
pub fn ffx_scale_code(scale: f32) -> Vec<u8> {
    const LOADS: [usize; 2] = [0x28, 0x32];
    const SLOT: usize = 0x64;
    let mut c = FFX_SCALE.bytes.to_vec();
    c[SLOT..SLOT + 4].copy_from_slice(&scale.to_le_bytes());
    for l in LOADS {
        c[l + 4..l + 8].copy_from_slice(&((SLOT - (l + 8)) as i32).to_le_bytes());
    }
    c
}

/// `mov eax, kind ; ret`.
pub fn picker_code(kind: u32) -> Vec<u8> {
    let mut c = vec![0xb8];
    c.extend(kind.to_le_bytes());
    c.push(0xc3);
    c
}

/// Compares `site`'s bytes in the image of `size` bytes at `base`.
///
/// # Safety
/// The image is mapped.
pub unsafe fn matches(base: usize, size: usize, site: &Site) -> Patched {
    if site.at.checked_add(site.bytes.len()).is_none_or(|end| end > size) {
        return Patched::Failed("outside the image");
    }
    // SAFETY: inside the mapped image (checked above).
    let there = unsafe { std::slice::from_raw_parts((base + site.at) as *const u8, site.bytes.len()) };
    if there == site.bytes { Patched::Done } else { Patched::Differs }
}

/// Writes `code` over `site` if its bytes are the expected ones.
///
/// # Safety
/// The image stays mapped and no thread runs its code yet.
#[cfg(windows)]
pub unsafe fn write(base: usize, size: usize, site: &Site, code: &[u8]) -> Patched {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if code.len() > site.bytes.len() {
        return Patched::Failed("replacement longer than the bytes compared");
    }
    // SAFETY: the caller's promise.
    let found = unsafe { matches(base, size, site) };
    if found != Patched::Done {
        return found;
    }
    let at = base + site.at;
    let mut old = 0;
    // SAFETY: inside the image (checked); made writable for this and put
    // back; nothing runs it yet.
    unsafe {
        if VirtualProtect(at as *const _, code.len(), PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Patched::Failed("Windows would not make it writable");
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
        VirtualProtect(at as *const _, code.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, code.len());
    }
    Patched::Done
}

/// Applies what the switches ask for; a line each in the log and on
/// standard output.
///
/// `pc_fsr`: the image was patched for the PC FSR upscaler
/// (`VICTORY_FSR_4K`, the runner's `fsr_4k`), which picks renderer 7 and
/// sets the scene's scale itself. Then only an output other than the stock
/// 4K (the wide display's, or a title mode by `VICTORY_OUTPUT`) is applied
/// here, nothing without one, and none
/// of the scale or upscaler switches (they would undo or fight its patch).
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and no thread runs its
/// code yet.
#[cfg(windows)]
pub unsafe fn apply_asked(base: usize, size: usize, pc_fsr: bool) {
    let wide = wide_on();
    // With the PC FSR only an output other than the stock 4K is ours to set
    // (a wide one, or another of the title's modes): the FSR patch made the
    // scene's scale for it.
    if pc_fsr && !wide && asked_output().is_none_or(|size| size == (3840, 2160)) {
        return;
    }
    let mut asked: Vec<(&Site, Vec<u8>, String)> = Vec::new();
    let output = asked_output();
    // The wide output's own mode in the title's list, and a scene scale of
    // even sides (see `WIDE_MODE`, `wide_render_scale`; with the PC FSR the
    // runner put the scale in the image).
    let mut wide_scale = None;
    if let Some((w, h)) = output.filter(|_| wide) {
        asked.push((&WIDE_MODE, wide_mode_code(w, h), format!("{w}x{h}")));
        if !pc_fsr && std::env::var_os("VICTORY_RENDER_SCALE").is_none() {
            wide_scale = wide_render_scale(w, h);
            if let Some((scale, (sw, sh))) = wide_scale {
                tracing::info!(scale, scene = ?(sw, sh), "resolution: wide output: the scene at even sides near 2/3 (VICTORY_RENDER_SCALE sets another)");
            }
        }
    }
    if let Some((w, h)) = output {
        // The interface on its own plane (VICTORY_UI_PLANE=1, `ui_plane`):
        // the pool grows with the scene (for a wide one, counted in tiled
        // scanout buffers), and the sizes' code goes to the padding. Only
        // when every site is the title's.
        let pool = if wide { ui_plane::wide_pool_for((w, h)) } else { ui_plane::pool_for((w, h)) };
        let wanted = std::env::var_os("VICTORY_UI_PLANE").is_some_and(|v| v == "1");
        let separate = ui_plane::requested_any(
            (w, h),
            wide,
            std::env::var_os("VICTORY_UI_PLANE").as_deref(),
            std::env::var_os("VICTORY_PLANES").as_deref(),
        ) && {
            // SAFETY: the caller's promise.
            unsafe {
                [&OUTPUT, &POOL_CHECK, &ui_plane::POOL, &ui_plane::CAVE]
                    .iter()
                    .all(|site| matches(base, size, site) == Patched::Done)
                    && write(base, size, &POOL_CHECK, &pool_check_code()) == Patched::Done
                    && write(base, size, &ui_plane::POOL, &pool) == Patched::Done
                    && write(base, size, &ui_plane::CAVE, &ui_plane::cave_code(w, h)) == Patched::Done
            }
        };
        if wanted && !separate {
            tracing::warn!(output = ?(w, h), wide, "resolution: VICTORY_UI_PLANE=1 not applied (not a 16:9 size under 3840x2160 nor a wide one with VICTORY_DISPLAY_WIDE, VICTORY_PLANES=0, or the title's bytes differ)");
            println!("resolution: VICTORY_UI_PLANE=1 not applied at {w}x{h}");
        }
        if wide && !separate {
            // The title's interface is drawn into the scene's picture: it
            // is stretched over the whole width.
            tracing::warn!(output = ?(w, h), "resolution: a wide output without the interface plane: the interface is stretched over the whole width (VICTORY_UI_PLANE=1 keeps it 16:9 in the middle)");
            println!("resolution: wide {w}x{h} without VICTORY_UI_PLANE=1: the interface is stretched");
            let single = ui_plane::wide_single_pool_for((w, h));
            if u32::from_le_bytes(single) > 64 << 20 {
                asked.push((&ui_plane::POOL, single.to_vec(), format!("{} MiB for two {w}x{h} buffers", u32::from_le_bytes(single) >> 20)));
            }
        }
        if separate {
            let pool = u32::from_le_bytes(pool) >> 20;
            let wide = if wide { ", wide display" } else { "" };
            asked.push((&OUTPUT, ui_plane::jump_code(), format!("{w}x{h} scene, 3840x2160 interface, {pool} MiB pool{wide}")));
        } else {
            asked.push((&OUTPUT, output_code(w, h), format!("{w}x{h}")));
            if (w, h) != (3840, 2160) {
                asked.push((&POOL_CHECK, pool_check_code(), format!("{w}x{h}")));
            }
        }
        if rt_alias_pool_wanted(w, h, std::env::var_os("VICTORY_RT_ALIAS_POOL").as_deref()) {
            asked.push((&RT_ALIAS_POOL, rt_alias_pool_code(0x4000), format!("1024 MiB for {w}x{h} (VICTORY_RT_ALIAS_POOL=0 leaves 710)")));
        }
    }
    if !pc_fsr {
        if let Some(s) = asked_render_scale() {
            asked.push((&OWN_SCALE, own_scale_code(s), format!("{s}")));
        } else if let Some((s, (sw, sh))) = wide_scale {
            asked.push((&OWN_SCALE, own_scale_code(s), format!("{s}: a {sw}x{sh} scene, wide display")));
        }
        if let Some(s) = asked_ffx_scale() {
            asked.push((&FFX_SCALE, ffx_scale_code(s), format!("{s}")));
        }
        if let Some(kind) = asked_upscaler() {
            asked.push((&PICKER, picker_code(kind), format!("returns {kind}")));
        }
    }
    for (site, code, value) in asked {
        // SAFETY: the caller's promise.
        let done = unsafe { write(base, size, site, &code) };
        let offset = format!("{:#x}", site.at);
        match done {
            Patched::Done => tracing::info!(site = %offset, what = site.what, value, "resolution: patched"),
            Patched::Differs => tracing::warn!(site = %offset, what = site.what, "resolution: not patched, the title's bytes there are not the ones expected (another build?)"),
            Patched::Failed(why) => tracing::warn!(site = %offset, what = site.what, why, "resolution: not patched"),
        }
        println!("resolution: {} ({value}) at title+{offset}: {done:?}", site.what);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alias_pool_grows_past_2560x1440_up_to_its_array() {
        assert_eq!(rt_alias_pool_code(0x4000), vec![0xbe, 0x00, 0x40, 0x00, 0x00]);
        assert_eq!(rt_alias_pool_code(0x9000), rt_alias_pool_code(0x4000));
        assert_eq!(RT_ALIAS_POOL.bytes.len(), rt_alias_pool_code(0x4000).len());
        assert!(rt_alias_pool_wanted(3440, 1440, None));
        assert!(rt_alias_pool_wanted(3840, 2160, None));
        assert!(!rt_alias_pool_wanted(2560, 1440, None));
        assert!(!rt_alias_pool_wanted(1920, 1080, None));
        assert!(!rt_alias_pool_wanted(3440, 1440, Some(std::ffi::OsStr::new("0"))));
        assert!(rt_alias_pool_wanted(3440, 1440, Some(std::ffi::OsStr::new("1"))));
    }

    #[test]
    fn switches_parse() {
        assert_eq!(parse_output("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_output(" 2560X1440 "), Some((2560, 1440)));
        assert_eq!(parse_output("1600x900"), None);
        assert_eq!(parse_output("1080p"), None);
        assert_eq!(parse_render_scale("0.67"), Some(0.67));
        assert_eq!(parse_render_scale("0.5"), Some(0.5));
        assert_eq!(parse_render_scale("1"), Some(1.0));
        assert_eq!(parse_render_scale("0.4"), None);
        assert_eq!(parse_render_scale("1.5"), None);
    }

    /// Kemerd's sizes: 1440 high, 2560 to 7680 wide in steps of 8.
    #[test]
    fn wide_sizes() {
        assert_eq!(parse_wide("3440x1440"), Some((3440, 1440)));
        assert_eq!(parse_wide(" 5120 X 1440 "), Some((5120, 1440)));
        assert_eq!(parse_wide("2560x1440"), Some((2560, 1440)));
        assert_eq!(parse_wide("7680x1440"), Some((7680, 1440)));
        for bad in ["", "3440", "2560x1080", "3440x1080", "1920x1440", "3441x1440", "7688x1440", "3840x2400", "widex1440", "3440x1440x2"] {
            assert_eq!(parse_wide(bad), None, "{bad}");
        }
        // Without the switch a wide size is not one of the title's modes.
        assert_eq!(parse_output("3440x1440"), None);
    }

    /// The wide mode replaces the title's 2560x1440 entry, nothing else,
    /// and lies before the 3840x2160 entry the PC FSR profile compares.
    #[test]
    fn the_wide_mode_entry() {
        let b = WIDE_MODE.bytes;
        assert_eq!(b[..4], 2560u32.to_le_bytes());
        assert_eq!(b[4..8], 1440u32.to_le_bytes());
        assert_eq!(b[8..12], 60u32.to_le_bytes());
        assert_eq!(b[12..], 1u32.to_le_bytes());
        let c = wide_mode_code(3440, 1440);
        assert_eq!(c.len(), 8);
        assert_eq!(c[..4], 3440u32.to_le_bytes());
        assert_eq!(c[4..], 1440u32.to_le_bytes());
        assert_eq!(WIDE_MODE.at + WIDE_MODE.bytes.len(), 0x615c100, "the 4K entry follows untouched");
        assert_eq!((WIDE_MODE.at - 0x615c0c0) / 16, 3, "the fourth of MODES");
        assert_eq!(MODES[3], (2560, 1440));
    }

    /// The PC FSR on the title's own 2560x1440 mode (borderless 1:1 on a
    /// 1440-high screen): the presets' scenes of even sides.
    #[test]
    fn fsr_scenes_at_1440p() {
        let at = |ratio: f32| wide_fsr_scene(2560, 1440, ratio).map(|s| s.1);
        assert_eq!(at(2.0 / 3.0), Some((1696, 954)));
        assert_eq!(at(1.0 / 1.7), Some((1504, 846)));
        assert_eq!(at(0.5), Some((1280, 720)));
    }

    /// Even scene sides from 2/3 up, as the title truncates them in f32.
    #[test]
    fn the_wide_scene_scale() {
        assert_eq!(wide_render_scale(3440, 1440).map(|s| s.1), Some((2322, 972)));
        assert_eq!(wide_render_scale(5120, 1440).map(|s| s.1), Some((3456, 972)));
        for w in (2560..=7680).step_by(8) {
            let (scale, (sw, sh)) = wide_render_scale(w, 1440).unwrap_or_else(|| panic!("{w}"));
            assert!(scale >= 2.0 / 3.0 && scale < 1.0, "{w}: {scale}");
            assert_eq!(((w as f32 * scale) as u32, (1440f32 * scale) as u32), (sw, sh), "{w}");
            assert!(sw % 2 == 0 && sh % 2 == 0, "{w}: {sw}x{sh}");
            assert_eq!(u64::from(sw) * 1440, u64::from(w) * u64::from(sh), "{w}: the output's shape");
        }
        assert_eq!(wide_render_scale(2560, 1440).map(|s| s.1), Some((1728, 972)));
        // Native: 1.0 exactly, the output itself.
        assert_eq!(even_scenes(3440, 1440).last(), Some((1.0, (3440, 1440))));
        // For 3440x1440 the even heights are the multiples of 36.
        assert!(even_scenes(3440, 1440).all(|(_, (w, h))| h % 36 == 0 && w == h / 18 * 43));
    }

    /// The PC FSR presets' scenes on a wide output: even sides nearest the
    /// preset's ratio, out of the title's f32 multiply-and-truncate.
    #[test]
    fn the_wide_fsr_scenes() {
        let scene = |r: f32| wide_fsr_scene(3440, 1440, r).map(|s| s.1);
        assert_eq!(scene(2.0 / 3.0), Some((2322, 972)));
        assert_eq!(scene(1.0 / 1.7), Some((2064, 864)));
        assert_eq!(scene(0.5), Some((1720, 720)));
        assert_eq!(wide_fsr_scene(5120, 1440, 0.5).map(|s| s.1), Some((2560, 720)));
        for w in (2560..=7680).step_by(8) {
            for r in [2.0 / 3.0, 1.0 / 1.7, 0.5] {
                let (scale, (sw, sh)) = wide_fsr_scene(w, 1440, r).unwrap_or_else(|| panic!("{w} {r}"));
                assert!(scale < 1.0);
                assert_eq!(((w as f32 * scale) as u32, (1440f32 * scale) as u32), (sw, sh), "{w} {r}");
                assert!(sw % 2 == 0 && sh % 2 == 0, "{w}: {sw}x{sh}");
                assert!((f64::from(sh) - 1440.0 * f64::from(r)).abs() <= 180.0, "{w} {r}: {sh}");
            }
        }
    }

    #[test]
    fn the_wide_switch_and_the_output_agree() {
        assert_eq!(wide_output(None, Some("2560x1440")), Ok(None));
        assert_eq!(wide_output(Some("0"), Some("3440x1440")), Ok(None));
        assert_eq!(wide_output(Some(""), None), Ok(None));
        assert_eq!(wide_output(Some("1"), Some("3440x1440")), Ok(Some((3440, 1440))));
        assert_eq!(wide_output(Some("5120x1440"), None), Ok(Some((5120, 1440))));
        assert_eq!(wide_output(Some("3440x1440"), Some("3440X1440")), Ok(Some((3440, 1440))));
        assert!(wide_output(Some("1"), None).is_err());
        assert!(wide_output(Some("1"), Some("2560x1080")).unwrap_err().contains("2560x1080 refused"));
        assert!(wide_output(Some("2560x1080"), None).is_err());
        assert!(wide_output(Some("3440x1440"), Some("2560x1440")).unwrap_err().contains("disagree"));
        assert!(wide_output(Some("on"), Some("3440x1440")).is_err());
    }

    /// The calls and loads in the bytes compared are the ones the
    /// replacement keeps.
    #[test]
    fn the_output_block_is_the_titles() {
        let b = OUTPUT.bytes;
        assert_eq!(b.len(), 61);
        let target = |op_end: usize| (OUTPUT.at + op_end) as i64 + i64::from(i32::from_le_bytes(b[op_end - 4..op_end].try_into().unwrap()));
        assert_eq!(target(27), SET_SCREEN_SIZE as i64);
        assert_eq!(target(50), SET_SCREEN_SIZE as i64);
        assert_eq!(target(61), HEIGHT_CHANGED as i64);
        assert_eq!(target(41), SCREEN_HEIGHT as i64);
        assert_eq!(target(6), (SCREEN_HEIGHT - 4) as i64, "the width before it");
        // jne to the else path at 29; jmp +0x20 and je +7 both land at the end.
        assert_eq!((b[14], 16 + b[15] as usize), (0x75, 29));
        assert_eq!((b[27], 29 + b[28] as usize), (0xeb, 61));
        assert_eq!((b[52], 54 + b[53] as usize), (0x74, 61));
    }

    #[test]
    fn the_output_code_keeps_the_titles_else_path() {
        let c = output_code(1920, 1080);
        assert_eq!(c.len(), OUTPUT.bytes.len());
        assert_eq!(c[0], 0xb8);
        assert_eq!(c[1..5], 1920u32.to_le_bytes());
        assert_eq!(c[5..11], [0x89, 0x86, 0x04, 0x02, 0x00, 0x00]);
        assert_eq!(c[12..16], 1080u32.to_le_bytes());
        assert_eq!(c[16..22], [0x89, 0xbe, 0x08, 0x02, 0x00, 0x00]);
        let target = |op_end: usize| (OUTPUT.at + op_end) as i64 + i64::from(i32::from_le_bytes(c[op_end - 4..op_end].try_into().unwrap()));
        assert_eq!(c[22..24], [0x8b, 0x2d]);
        assert_eq!(target(28), SCREEN_HEIGHT as i64);
        assert_eq!(c[32], 0xe8);
        assert_eq!(target(37), SET_SCREEN_SIZE as i64);
        assert_eq!(c[37..40], [0x39, 0xfd, 0x74]);
        assert_eq!(41 + c[40] as usize, 61, "je lands at the end");
        assert_eq!(c[43], 0xe8);
        assert_eq!(target(48), HEIGHT_CHANGED as i64);
        assert_eq!(c[48], 0xeb);
        assert_eq!(50 + c[49] as usize, 61, "jmp lands at the end");
        assert!(c[50..].iter().all(|&x| x == 0xcc));
    }

    #[test]
    fn the_scale_codes() {
        let own = own_scale_code(0.5);
        assert_eq!(own[..6], OWN_SCALE.bytes[..6]);
        assert_eq!(own[6..], 0.5f32.to_le_bytes());
        assert_eq!(OWN_SCALE.bytes[6..], (2.0f32 / 3.0).to_le_bytes());
        let ffx = ffx_scale_code(0.75);
        assert_eq!(ffx.len(), FFX_SCALE.bytes.len());
        assert_eq!(ffx[0x64..0x68], 0.75f32.to_le_bytes());
        for at in [0x28, 0x32] {
            assert_eq!(ffx[at..at + 4], [0xc5, 0xfa, 0x10, 0x05], "vmovss xmm0, [rip+d]");
            let disp = i32::from_le_bytes(ffx[at + 4..at + 8].try_into().unwrap());
            assert_eq!(at as i32 + 8 + disp, 0x64);
        }
        // Only the two displacements and the padding change.
        let changed: Vec<usize> = (0..ffx.len()).filter(|&i| ffx[i] != FFX_SCALE.bytes[i]).collect();
        assert!(changed.iter().all(|&i| (0x2c..0x30).contains(&i) || (0x36..0x3a).contains(&i) || (0x64..0x68).contains(&i)));
        assert_eq!(picker_code(7), [0xb8, 7, 0, 0, 0, 0xc3]);
        assert_eq!(pool_check_code(), [0x48, 0x3d, 0xff, 0xff, 0x1f, 0x00, 0xeb, 0x01]);
    }

    #[cfg(windows)]
    #[test]
    fn a_site_is_written_only_over_its_bytes() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, VirtualAlloc, VirtualFree};
        // SAFETY: fresh memory of our own, read-only to code as the image's is.
        unsafe {
            let place = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, 0x40) as *mut u8;
            assert!(!place.is_null());
            let site = Site { at: 0x100, what: "test", bytes: OWN_SCALE.bytes };
            std::ptr::copy_nonoverlapping(site.bytes.as_ptr(), place.add(0x100), site.bytes.len());
            let mut old = 0;
            windows_sys::Win32::System::Memory::VirtualProtect(place.cast(), 0x1000, PAGE_EXECUTE_READ, &mut old);
            assert_eq!(write(place as usize, 0x1000, &site, &own_scale_code(0.5)), Patched::Done);
            assert_eq!(std::slice::from_raw_parts(place.add(0x106), 4), 0.5f32.to_le_bytes());
            // Already changed: its bytes differ now, nothing is written again.
            assert_eq!(write(place as usize, 0x1000, &site, &own_scale_code(0.75)), Patched::Differs);
            assert_eq!(std::slice::from_raw_parts(place.add(0x106), 4), 0.5f32.to_le_bytes());
            let far = Site { at: 0xffa, what: "test", bytes: OWN_SCALE.bytes };
            assert!(matches!(write(place as usize, 0x1000, &far, &own_scale_code(0.5)), Patched::Failed(_)));
            VirtualFree(place.cast(), 0, MEM_RELEASE);
        }
    }
}
