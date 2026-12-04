//! Series X SDR 4K profiles for the title's PC FidelityFX dispatch, and
//! the same on a wide output (`VICTORY_DISPLAY_WIDE`, 3440x1440 and the
//! other `victory_loader::resolution::parse_wide` sizes): there the
//! loader's wide display patch makes the title's output the wide size and
//! the scene's scale here is the preset's nearest with even sides
//! (`victory_loader::resolution::wide_fsr_scene`).
use anyhow::{Context, Result, ensure};
use victory_loader::PreparedImage;

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SDR_MODE: u32 = 0x0615_c100;
const STOCK_SDR_MODE: [u8; 16] = [0, 15, 0, 0, 112, 8, 0, 0, 60, 0, 0, 0, 1, 0, 0, 0];
/// The output the stock profile upscales to (its settings' size).
pub(super) const STOCK_OUTPUT: [u32; 2] = [3840, 2160];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FsrPreset {
    Quality,
    Balanced,
    Performance,
    UltraPerformance,
}

impl FsrPreset {
    pub(super) fn requested() -> Result<Option<Self>> {
        match std::env::var("VICTORY_FSR_4K") {
            Err(std::env::VarError::NotPresent) => Ok(None),
            Ok(name) if name == "0" => Ok(None),
            Ok(name) => Self::from_name(&name.trim().to_ascii_lowercase())
                .map(Some)
                .with_context(|| {
                    format!(
                        "VICTORY_FSR_4K={name}: expected quality, balanced, performance, ultra-performance or 0"
                    )
                }),
            Err(error) => Err(error.into()),
        }
    }

    /// The profile the overlay's menu chose for the next start
    /// (`fsr_profile`); `None` for off or nothing chosen.
    pub(super) fn saved() -> Option<Self> {
        let name = victory_hle::modules::fidelityfx::saved_setting("fsr_profile")?;
        Self::from_name(&name.trim().to_ascii_lowercase())
    }

    pub(super) fn from_name(name: &str) -> Option<Self> {
        match name {
            "quality" => Some(Self::Quality),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            "ultra-performance" | "ultra_performance" | "ultraperformance" => {
                Some(Self::UltraPerformance)
            }
            _ => None,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Quality => "quality",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::UltraPerformance => "ultra-performance",
        }
    }

    // AMD SDK FFX_UPSCALE_QUALITY_MODE values and ratios.
    pub(super) fn mode(self) -> u8 {
        match self {
            Self::Quality => 1,
            Self::Balanced => 2,
            Self::Performance => 3,
            Self::UltraPerformance => 4,
        }
    }

    pub(super) fn render_scale(self) -> f32 {
        match self {
            Self::Quality => 2.0 / 3.0,
            Self::Balanced => 1.0 / 1.7,
            Self::Performance => 0.5,
            Self::UltraPerformance => 1.0 / 3.0,
        }
    }

    /// The scale the title's FidelityFX render size multiplies `output` by
    /// (in f32, truncating) and the scene that gives: the SDK ratio at
    /// [`STOCK_OUTPUT`]; on a wide output the scene of even sides nearest
    /// it (odd halves gave a white picture on the first wide run). `None`
    /// for an output with no such scene.
    pub(super) fn scene(self, output: [u32; 2]) -> Option<(f32, [u32; 2])> {
        if output == STOCK_OUTPUT {
            let scale = self.render_scale();
            return Some((scale, output.map(|size| (size as f32 * scale) as u32)));
        }
        victory_loader::resolution::wide_fsr_scene(output[0], output[1], self.render_scale())
            .map(|(scale, (w, h))| (scale, [w, h]))
    }

    /// The cache folder of images patched for this preset at `output`: a
    /// wide one's scale differs, so its image must not be the 4K one's.
    pub(super) fn image_dir(self, output: [u32; 2]) -> String {
        if output == STOCK_OUTPUT {
            format!("images/fsr-{}-4k-sdr", self.name())
        } else {
            format!("images/fsr-{}-{}x{}-sdr", self.name(), output[0], output[1])
        }
    }
}

/// Patches `image` for the PC FSR at `preset`, upscaling to `output`
/// ([`STOCK_OUTPUT`], or a wide output the loader's wide display patch
/// makes the title's at load); the scene's size.
pub(super) fn prepare_fsr_4k(image: &mut PreparedImage, preset: FsrPreset, output: [u32; 2]) -> Result<[u32; 2]> {
    let (scale, scene) = preset
        .scene(output)
        .with_context(|| format!("FSR {}: no scene of even sides for a {}x{} output", preset.name(), output[0], output[1]))?;
    // The stock quality preset keeps the title's own 2/3 constant; every
    // other scale is a private literal.
    let literal = output != STOCK_OUTPUT || preset != FsrPreset::Quality;
    ensure!(
        image.original_hash.to_hex().as_str() == RETAIL_BUILD,
        "FSR at 4K is unavailable for this retail game build"
    );
    ensure!(
        *field::<16>(image, SDR_MODE)? == STOCK_SDR_MODE,
        "Unexpected Series X SDR mode"
    );
    ensure!(
        *field::<4>(image, 0x0615_d95c)? == (2.0f32 / 3.0).to_le_bytes(),
        "Unexpected Series X FSR scene scale"
    );
    ensure!(
        *field::<8>(image, 0x007e_9421)? == [0xb8, 6, 0, 0, 0, 0x0f, 0x45, 0xc1],
        "Unexpected Series X temporal renderer selection"
    );
    ensure!(
        *field::<14>(image, 0x028e_f69a)?
            == [
                0x0f, 0xb6, 0xc0, 0x41, 0x89, 0x86, 0x90, 0, 0, 0, 0x84, 0xc0, 0x75, 0x0a
            ],
        "Unexpected Series X FSR render size selection"
    );
    const NATIVE_LOAD: u32 = 0x028e_f6a8;
    const QUALITY_LOAD: u32 = 0x028e_f6b2;
    if literal {
        ensure!(
            *field::<10>(image, NATIVE_LOAD)?
                == [0xc5, 0xfa, 0x10, 0x05, 0x28, 0x78, 0x6d, 0x03, 0xeb, 0x08]
                && *field::<8>(image, QUALITY_LOAD)?
                    == [0xc5, 0xfa, 0x10, 0x05, 0xa2, 0xe2, 0x86, 0x03],
            "Unexpected Series X FSR scale instructions"
        );
    }
    // The original selector has already run its capability check. An
    // explicit FSR session uses renderer 7 every time it queries this.
    *field::<8>(image, 0x007e_9421)? = [0xb8, 7, 0, 0, 0, 0x90, 0x90, 0x90];
    // Record the SDK mode and jump to the scaled-scene branch.
    *field::<14>(image, 0x028e_f69a)? = [
        0xb8,
        preset.mode(),
        0,
        0,
        0,
        0x41,
        0x89,
        0x86,
        0x90,
        0,
        0,
        0,
        0xeb,
        0x0a,
    ];
    if literal {
        // The jump makes the native-scale instruction unreachable. Reuse
        // its RIP operand bytes for a private literal, leaving the constants
        // used by other passes unchanged.
        let local_scale = NATIVE_LOAD + 4;
        *field::<4>(image, local_scale)? = scale.to_le_bytes();
        let displacement = local_scale as i32 - (QUALITY_LOAD as i32 + 8);
        *field::<4>(image, QUALITY_LOAD + 4)? = displacement.to_le_bytes();
    }
    tracing::info!(
        renderer = 7,
        preset = preset.name(),
        quality = preset.mode(),
        scale,
        expected_render = ?scene,
        output = ?output,
        "Selected Series X FSR with the stock frontend"
    );
    Ok(scene)
}

fn field<const N: usize>(image: &mut PreparedImage, rva: u32) -> Result<&mut [u8; N]> {
    let offset = image
        .info
        .rva_to_file_offset(rva)
        .context("Display profile field missing")? as usize;
    image
        .bytes
        .get_mut(offset..offset + N)
        .context("Incomplete display profile field")?
        .try_into()
        .context("Invalid display profile field length")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fsr_presets_leave_the_stock_scanout_and_settings_viewport() {
        let Some(path) = std::env::var_os("VICTORY_DISPLAY_PROFILE_TEST_IMAGE") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        for (preset, size) in [
            (FsrPreset::Quality, [2560, 1440]),
            (FsrPreset::Balanced, [2258, 1270]),
            (FsrPreset::Performance, [1920, 1080]),
            (FsrPreset::UltraPerformance, [1280, 720]),
        ] {
            let mut image = victory_loader::prepare(&bytes).unwrap();
            let scanout = *field::<5>(&mut image, 0x0247_ad4a).unwrap();
            let settings = *field::<8>(&mut image, 0x0580_48d4).unwrap();
            assert_eq!(prepare_fsr_4k(&mut image, preset, STOCK_OUTPUT).unwrap(), size);
            assert_eq!(*field::<16>(&mut image, SDR_MODE).unwrap(), STOCK_SDR_MODE);
            assert_eq!(*field::<5>(&mut image, 0x0247_ad4a).unwrap(), scanout);
            assert_eq!(*field::<8>(&mut image, 0x0580_48d4).unwrap(), settings);
            assert_eq!(
                *field::<4>(&mut image, 0x007e_9422).unwrap(),
                7u32.to_le_bytes()
            );
            assert_eq!(
                *field::<4>(&mut image, 0x028e_f69b).unwrap(),
                u32::from(preset.mode()).to_le_bytes()
            );
            assert_eq!(preset.scene(STOCK_OUTPUT).unwrap().1, size);
            let disp = i32::from_le_bytes(*field::<4>(&mut image, 0x028e_f6b6).unwrap());
            let reference = 0x028e_f6ba_u32.wrapping_add_signed(disp);
            let scale = f32::from_le_bytes(*field::<4>(&mut image, reference).unwrap());
            assert_eq!([3840.0, 2160.0].map(|w| (w * scale) as u32), size);
        }
    }

    #[test]
    fn the_stock_and_wide_scenes() {
        for (preset, size) in [
            (FsrPreset::Quality, [2560, 1440]),
            (FsrPreset::Balanced, [2258, 1270]),
            (FsrPreset::Performance, [1920, 1080]),
        ] {
            assert_eq!(preset.scene(STOCK_OUTPUT).unwrap(), (preset.render_scale(), size));
            assert_eq!(preset.image_dir(STOCK_OUTPUT), format!("images/fsr-{}-4k-sdr", preset.name()));
        }
        let wide = [3440, 1440];
        for (preset, size) in [
            (FsrPreset::Quality, [2322, 972]),
            (FsrPreset::Balanced, [2064, 864]),
            (FsrPreset::Performance, [1720, 720]),
        ] {
            let (scale, scene) = preset.scene(wide).unwrap();
            assert_eq!(scene, size);
            // What the title's render size computes from the literal.
            assert_eq!(wide.map(|v| (v as f32 * scale) as u32), size);
            assert_eq!(preset.image_dir(wide), format!("images/fsr-{}-3440x1440-sdr", preset.name()));
        }
    }

    /// On a wide output every preset takes the private literal, quality
    /// too, and the 4K mode entry the profile compares stays the stock one.
    #[test]
    fn a_wide_output_takes_the_literal() {
        let Some(path) = std::env::var_os("VICTORY_DISPLAY_PROFILE_TEST_IMAGE") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        for preset in [FsrPreset::Quality, FsrPreset::Balanced, FsrPreset::Performance] {
            let mut image = victory_loader::prepare(&bytes).unwrap();
            let scene = prepare_fsr_4k(&mut image, preset, [3440, 1440]).unwrap();
            assert_eq!(*field::<16>(&mut image, SDR_MODE).unwrap(), STOCK_SDR_MODE);
            // The loader's wide mode entry, written at load, is still the
            // title's 2560x1440 one in the FSR-patched image.
            use victory_loader::resolution::{OUTPUT, POOL_CHECK, WIDE_MODE};
            for site in [&WIDE_MODE, &OUTPUT, &POOL_CHECK] {
                let at = image.info.rva_to_file_offset(site.at as u32).unwrap() as usize;
                assert_eq!(&image.bytes[at..at + site.bytes.len()], site.bytes, "{}", site.what);
            }
            let disp = i32::from_le_bytes(*field::<4>(&mut image, 0x028e_f6b6).unwrap());
            let reference = 0x028e_f6ba_u32.wrapping_add_signed(disp);
            assert_eq!(reference, 0x028e_f6ac, "the private literal");
            let scale = f32::from_le_bytes(*field::<4>(&mut image, reference).unwrap());
            assert_eq!([3440.0f32, 1440.0].map(|w| (w * scale) as u32), scene);
        }
    }
}
