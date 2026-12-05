use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

#[cfg(windows)]
#[path = "fsr_4k.rs"]
mod fsr_4k;

#[cfg(any(windows, test))]
const SKIP_CPU_CHECK_ENV: &str = "VICTORY_SKIP_CPU_CHECK";

#[cfg(any(windows, test))]
fn skip_cpu_check(value: Option<&str>) -> bool {
    value == Some("1")
}

#[cfg(any(windows, test))]
fn check_cpu_features_with(has_avx2: bool, skip_env: Option<&str>) -> Result<()> {
    if has_avx2 || skip_cpu_check(skip_env) {
        return Ok(());
    }
    anyhow::bail!(
        "this CPU does not support AVX2, which Xbox Series titles require; \
         set {SKIP_CPU_CHECK_ENV}=1 to bypass this check (for example under CPU emulation such as Intel SDE)"
    );
}

/// Pre-flight check before executing title code: Xbox Series binaries are
/// compiled for Zen 2 and require AVX2.
#[cfg(windows)]
fn check_cpu_features() -> Result<()> {
    #[cfg(target_arch = "x86_64")]
    let has_avx2 = std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let has_avx2 = true;
    let skip = std::env::var(SKIP_CPU_CHECK_ENV).ok();
    check_cpu_features_with(has_avx2, skip.as_deref())
}

/// Patches `prepared` for the PC FSR upscaler at 4K with `preset` (or at
/// the wide display's output, `wide`) and loads AMD's DLL (and frame
/// generation's, if asked for); the image cache folder of the patched
/// image. `from_menu`: the profile is the menu's choice, so the version is
/// too unless VICTORY_FSR_VERSION is set.
#[cfg(windows)]
fn use_fsr(
    prepared: &mut victory_loader::PreparedImage,
    preset: fsr_4k::FsrPreset,
    console: Console,
    cfg: &victory_core::Config,
    from_menu: bool,
    wide: Option<(u32, u32)>,
) -> Result<std::path::PathBuf> {
    anyhow::ensure!(
        matches!(console, Console::SeriesX),
        "FSR 4K requires Series X mode"
    );
    let dir = cfg.fidelityfx_dir.as_deref().context(
        "FSR 4K requires amd_fidelityfx_upscaler_dx12.dll. Set VICTORY_FIDELITYFX_DIR or [paths].fidelityfx_dir to its folder.",
    )?;
    if from_menu
        && std::env::var_os("VICTORY_FSR_VERSION").is_none()
        && let Some(version) = victory_hle::modules::fidelityfx::saved_setting("fsr_version")
    {
        // SAFETY: Windows supports setting the environment across threads.
        // No title code has run yet.
        unsafe { std::env::set_var("VICTORY_FSR_VERSION", version.trim()) };
    }
    let output = wide.map_or(fsr_4k::STOCK_OUTPUT, |(w, h)| [w, h]);
    let scene = fsr_4k::prepare_fsr_4k(prepared, preset, output)?;
    if wide.is_some() {
        println!(
            "fsr            {} on a non-4K output: a {}x{} scene upscaled to {}x{}",
            preset.name(),
            scene[0],
            scene[1],
            output[0],
            output[1]
        );
    }
    // Select the provider before the first lookup builds the import registry.
    victory_hle::modules::fidelityfx::use_host_dir(dir)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("loading the PC FSR upscaler from {}", dir.display()))?;
    if from_menu {
        tracing::info!(
            profile = preset.name(),
            "FSR profile from the menu's choice for this start (no VICTORY_FSR_4K)"
        );
    }
    // SAFETY: Windows supports setting the environment across threads.
    // No title code has run or queried DXGI yet. (Also on a wide output:
    // the display reported stays the 4K one the wide runs without FSR had;
    // the title's own mode list, patched by the loader, sets its output.)
    unsafe { std::env::set_var("VICTORY_DISPLAY_MODE", "3840x2160") };
    cfg.cache_subdir(&preset.image_dir(output))
}

/// The wide display patch (`VICTORY_DISPLAY_WIDE`, off by default; ported
/// from avatarmanz-7900xtx 28bac9ab, after Kemerd/VIctory-NVIDIA-RT): `1`
/// with `VICTORY_OUTPUT=3440x1440`, or the size itself
/// (`VICTORY_DISPLAY_WIDE=3440x1440`), makes the title's output that wide at
/// 1440 high (`victory_loader::resolution::wide_output`), so its camera,
/// culling and motion vectors are made for it. With the PC FSR
/// (`VICTORY_FSR_4K`) that output is FSR's, the scene at the preset's
/// nearest even-sided scale. The interface plane (`VICTORY_UI_PLANE=1`) is
/// kept 16:9 in the middle (`VICTORY_UI_LETTERBOX`, `16x9` unless set; `0`
/// stretches it); without it the interface is stretched.
///
/// Checked once here, before anything reads it: a refused size ends the
/// start instead of running the stock size. Then `VICTORY_DISPLAY_WIDE`
/// holds the size, or is removed when off (`0` included), so the loader and
/// victory-gpu read set as on.
#[cfg(windows)]
fn wide_display(console: Console) -> Result<Option<(u32, u32)>> {
    let wide = std::env::var("VICTORY_DISPLAY_WIDE").ok();
    let output = std::env::var("VICTORY_OUTPUT").ok();
    let asked = victory_loader::resolution::wide_output(wide.as_deref(), output.as_deref()).map_err(|why| {
        tracing::error!("display: {why}");
        anyhow::anyhow!("{why}")
    })?;
    let Some((w, h)) = asked else {
        // SAFETY: nothing else runs yet.
        unsafe { std::env::remove_var("VICTORY_DISPLAY_WIDE") };
        return Ok(None);
    };
    anyhow::ensure!(
        matches!(console, Console::SeriesX),
        "VICTORY_DISPLAY_WIDE needs the Series X profile (the output patch is Series X's)"
    );
    // SAFETY: nothing else runs yet; the loader and victory-gpu read these
    // later.
    unsafe {
        std::env::set_var("VICTORY_DISPLAY_WIDE", format!("{w}x{h}"));
        std::env::set_var("VICTORY_OUTPUT", format!("{w}x{h}"));
        // The interface is a 16:9 canvas; stretched over 21:9 or 32:9 it
        // is too wide, so the wide path keeps it 16:9 in the middle.
        if std::env::var_os("VICTORY_UI_LETTERBOX").is_none() {
            std::env::set_var("VICTORY_UI_LETTERBOX", "16x9");
        }
    }
    let plane = std::env::var_os("VICTORY_UI_PLANE").is_some_and(|v| v == "1");
    let letterbox = std::env::var("VICTORY_UI_LETTERBOX").unwrap_or_default();
    let interface = match (plane, letterbox.as_str()) {
        (false, _) => "stretched over the whole width (no VICTORY_UI_PLANE=1)".to_owned(),
        (true, "0") => "stretched over the whole width (VICTORY_UI_LETTERBOX=0)".to_owned(),
        (true, ratio) => format!("kept at {ratio} in the middle (VICTORY_UI_LETTERBOX)"),
    };
    tracing::info!(width = w, height = h, plane, letterbox, "display: wide output (VICTORY_DISPLAY_WIDE)");
    println!("display        wide {w}x{h} (VICTORY_DISPLAY_WIDE); the interface {interface}");
    Ok(Some((w, h)))
}

#[cfg(windows)]
pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Console,
) -> Result<()> {
    use std::sync::Arc;
    use victory_hle::{HleResolver, HostPolicy};
    use victory_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};

    if execute {
        check_cpu_features()?;
    }
    // A title that relaunched itself: the old process must be gone first.
    victory_hle::modules::lifecycle::wait_for_previous();
    let cfg = victory_core::Config::load()?;
    let mut fsr = fsr_4k::FsrPreset::requested()?;
    // Without VICTORY_FSR_4K at launch: what the overlay's menu chose for the
    // next start, if anything (Game settings, "PC FSR upscaler").
    let from_menu = fsr.is_none() && std::env::var_os("VICTORY_FSR_4K").is_none() && {
        fsr = fsr_4k::FsrPreset::saved();
        fsr.is_some()
    };
    let wide = wide_display(console)?;
    // The output the PC FSR upscales to when it is not the stock 4K: the wide
    // display's, or another of the title's own modes asked for with
    // VICTORY_OUTPUT (2560x1440 on a 1440-high screen, so borderless shows
    // it 1:1 with black bars instead of scaling 4K over a wider window).
    let fsr_output = wide.or_else(|| victory_loader::resolution::asked_output().filter(|&size| size != (3840, 2160)));
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let mut prepared = victory_loader::prepare(&original)?;
    let hash = prepared.original_hash.to_hex();
    match victory_game::identify(&hash) {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    let images = cfg.cache_subdir("images")?;
    victory_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
    let mut fsr_cache = None;
    if let Some(preset) = fsr {
        match use_fsr(&mut prepared, preset, console, &cfg, from_menu, fsr_output) {
            Ok(cache) => fsr_cache = Some(cache),
            // The menu's choice for this start cannot be had (another console
            // mode, no DLL folder): the game's own upscaling, from an
            // unpatched image.
            Err(e) if from_menu => {
                tracing::warn!(
                    error = format!("{e:#}"),
                    profile = preset.name(),
                    "the FSR profile the menu chose for this start is not used"
                );
                fsr = None;
                prepared = victory_loader::prepare(&original)?;
            }
            Err(e) => return Err(e),
        }
    }
    if fsr.is_none() {
        victory_hle::modules::fidelityfx::without_upscaler();
    }
    let image = victory_loader::load(&prepared, fsr_cache.as_deref().unwrap_or(&images))?;
    // The program is mapped from the copy `load` wrote: the file's bytes
    // and their patched copy are not read again, and were held for the
    // whole run (two blocks of 114.7 MB each for the title, in
    // physical memory: run 65's memory map).
    let image_name = prepared.file_name();
    drop(prepared);
    drop(original);
    victory_hle::runtime::set_main_image(image.base());
    victory_hle::runtime::set_image_path(image.base(), exe);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let title_dir = exe.parent().unwrap_or(Path::new("."));
    // A missing manifest leaves id 0 and no storage quota.
    let manifest =
        std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    let title = victory_hle::runtime::Title::from_manifest(&manifest);
    let title_data_dir = cfg.data_subdir(&format!("{:08X}", title.id))?;
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    // The save profile (VICTORY_SAVE_PROFILE; empty or "Default": the
    // saves folder as before).
    let raw_profile = std::env::var("VICTORY_SAVE_PROFILE").unwrap_or_default();
    let save_profile = victory_hle::profiles::display_name(&raw_profile);
    let saves_dir = victory_hle::profiles::saves_dir_for(&title_data_dir, &raw_profile);
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    println!("save profile   {} ({})", save_profile, saves_dir.display());
    // The console's fixed drives: the package as `G:`, temporary files `T:`.
    victory_hle::modules::files::mount_at('G', title_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    victory_hle::modules::files::mount_at('T', &temp);
    victory_hle::runtime::set_title(victory_hle::runtime::Title {
        storage,
        saves_dir,
        save_profile: save_profile.clone(),
        ..title
    });
    victory_hle::modules::xuser::configure_active(&title_data_dir, &save_profile);
    victory_hle::console::set(match console {
        Console::SeriesX => victory_hle::console::Console::SeriesX,
        Console::SeriesS => victory_hle::console::Console::SeriesS,
    });
    println!("console        {}", victory_hle::console::current().name());
    let dlls = victory_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        victory_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }
    let imported: Vec<&str> = image
        .info()
        .imports
        .iter()
        .map(|m| m.dll.as_str())
        .collect();
    let mapped: Vec<&str> = dlls.iter().map(|(name, _)| name.as_str()).collect();
    let absent = absent_title_dlls(&imported, &mapped, &wanted);
    if !absent.is_empty() {
        let message = format!(
            "{} not in {}, and neither the host nor VIctory provides {}: the package is \
             incomplete; copy every file of the package next to the executable",
            absent.join(", "),
            title_dir.display(),
            if absent.len() == 1 { "it" } else { "them" },
        );
        println!("missing dlls   {message}");
        // None of their imports can be bound, so the title stops at its first
        // call into one (Grand Theft Auto VI 1.0.2.1 at +0x2237178 during
        // System Init, #930) with nothing saying why. Stubs only if asked for.
        if execute && matches!(unimplemented, Unimplemented::Trap) {
            anyhow::bail!(
                "the title's own DLLs are missing: {message} (`--unimplemented zero` runs it anyway)"
            );
        }
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    let with_dlls = victory_hle::bink::SkipMovies { inner: &with_dlls };
    let with_dlls = victory_hle::bvh_probe::BuilderProbe { inner: &with_dlls };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    show(&exe_name, image.bind_imports(&with_dlls, policy)?);
    if execute {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped, and nothing of it has run yet.
        unsafe { victory_loader::write_sites::apply_asked(&image_name, image.base(), size) };
    }
    // Renderer port #2 (VICTORY_PORT_DESCRIPTORS=1): the title's stores of
    // descriptor records tell the layer their slots.
    #[cfg(windows)]
    if execute && victory_hle::port_descriptors::on() {
        use victory_loader::descriptor_sites::{Hooked, SITES, apply};
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped, nothing of it has run yet, and the
        // marks are a static.
        let done = unsafe { apply(image.base(), size, victory_hle::port_descriptors::marks_address(), &SITES) };
        let patched = done.iter().filter(|d| **d == Hooked::Done).count();
        println!("renderer port 2: {patched} of {} descriptor record stores of the title patched", SITES.len());
        tracing::info!(patched, of = SITES.len(), "renderer port 2: descriptor record stores of the title patched");
        // All or nothing: a store left alone (another build) writes records
        // no mark tells of, and only the slow check would find them. With
        // fewer than all the port stays off (the patched stores mark nothing
        // while no heap is adopted) and the heaps are read as without it.
        let patched = if patched == SITES.len() {
            patched
        } else {
            if patched > 0 {
                println!("renderer port 2: off, as not every store was patched (another build of the title?)");
                tracing::warn!(patched, of = SITES.len(), "renderer port 2: off, as not every store was patched");
            }
            0
        };
        victory_hle::port_descriptors::hooked(image.base(), size, patched);
        // A seventh place, which copies a table's four records at once
        // (`descriptor_sites::FOUR`): only when asked, VICTORY_PORT_FOUR=1,
        // until a run has shown it. Apart from the six: left alone, the
        // port's fallback finds its records as it does today.
        if patched > 0 && std::env::var("VICTORY_PORT_FOUR").is_ok_and(|v| v.trim() == "1") {
            use victory_loader::descriptor_sites::FOUR;
            // SAFETY: as above.
            let done = unsafe { apply(image.base(), size, victory_hle::port_descriptors::marks_address(), &[FOUR]) };
            println!("renderer port 2: the store of four records at once (VICTORY_PORT_FOUR=1): {:?}", done[0]);
            tracing::info!(done = ?done[0], "renderer port 2: the title's store of four records at once (title+0x4d9f25f, VICTORY_PORT_FOUR=1)");
        }
    }
    // The frame rate (VICTORY_FRAME_INTERVAL_MS, off without it): our frame
    // clock ticks at that interval (victory-gpu), and the title is given
    // the matching rate in place of its setting's 30 (VICTORY_TITLE_FPS
    // overrides it; `off` leaves the title alone).
    #[cfg(windows)]
    if execute && let Some(ms) = victory_loader::frame_rate::asked_interval_ms() {
        use victory_loader::frame_rate::{Patched, SITES, apply, title_interval_us, title_rate};
        let asked = std::env::var("VICTORY_TITLE_FPS").ok();
        match title_rate(ms, asked.as_deref()) {
            Some(rate) => {
                let size = image.info().size_of_image as usize;
                // SAFETY: the image stays mapped and nothing of it has run yet.
                let done = unsafe { apply(image.base(), size, rate, &SITES) };
                let patched = done.iter().filter(|d| **d == Patched::Done).count();
                println!(
                    "frame rate: our clock {ms} ms; the title's rate {rate} ({patched} of {} reads of its setting patched; it asks for {} us at 60 Hz)",
                    SITES.len(),
                    title_interval_us(rate, false)
                );
                // The menu's cap while playing.
                if asked.is_none() {
                    let base = image.base();
                    victory_hle::modules::fidelityfx::on_frame_interval(move |ms| {
                        let Some(rate) = title_rate(ms, None) else { return };
                        // SAFETY: the image stays mapped for the run.
                        let done = unsafe { victory_loader::frame_rate::set_rate(base, size, rate, &SITES) };
                        tracing::info!(ms, rate, done, "the title's frame rate follows the menu's cap");
                    });
                }
            }
            None => println!("frame rate: our clock {ms} ms; the title's own rate (30) left as it is"),
        }
    }
    // The title's per-frame constant ring (VICTORY_TITLE_CBV_ALIGN,
    // VICTORY_TITLE_RING_PAGES; each off without it): constant buffers on
    // 256 bytes, a bigger ring.
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::constant_ring::apply_asked(image.base(), size) };
    }
    // The title's texture level pump retires what is done before it issues
    // more (VICTORY_TITLE_PUMP_RETIRE; off without it), or calls code of ours
    // first (VICTORY_TITLE_PUMP_POLL, VICTORY_TITLE_PUMP_WAIT_US,
    // VICTORY_TITLE_POLL_MID; off without them).
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        let asked = victory_hle::title_pump_asked();
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::stream_pump::apply_asked(image.base(), size, asked) };
    }
    // The title's submission thread puts its cache-flush list in the call of
    // the lists around it (VICTORY_TITLE_SUBMIT_MERGE; off without it).
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::submit_merge::apply_asked(image.base(), size) };
    }
    // The title's streaming limits sized for the console
    // (VICTORY_TITLE_STREAM_RING, VICTORY_TITLE_TEX_JOB_CAPS; each off
    // without it): more batches in its ring, bigger texture job lists.
    #[cfg(windows)]
    if execute {
        // Unless VICTORY_TITLE_TEX_POOL_MB is set: the title's texture level
        // pool by the card's and the PC's memory (`VICTORY_MEMCUT_TEXPOOL`).
        if memcut_texpool() && std::env::var_os("VICTORY_TITLE_TEX_POOL_MB").is_none() {
            let vram_mb = victory_hle::dedicated_vram_mb();
            let ram_mb = total_ram_mb();
            if let Some(mb) = title_tex_pool_tier(vram_mb, ram_mb, matches!(console, Console::SeriesS)) {
                // SAFETY: set on the main thread before the title runs or
                // makes any thread.
                unsafe { std::env::set_var("VICTORY_TITLE_TEX_POOL_MB", mb.to_string()) };
                tracing::info!(
                    vram_mb,
                    ram_mb,
                    title_tex_pool_mb = mb,
                    "texture streaming: the title's texture level pool sized by the card's and the PC's memory                      (VICTORY_MEMCUT_TEXPOOL=0: the title's own)"
                );
            }
        }
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::stream_limits::apply_asked(image.base(), size) };
    }
    // The title's quality levels settings.xml cannot hold (VICTORY_TITLE_QUALITY;
    // off without it): enum members of its settings put in place when they are
    // read or applied.
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::title_quality::apply_asked(image.base(), size) };
    }
    // The overlay's menu may change those levels the title's own way
    // (VICTORY_TITLE_SETTINGS_EDIT, on unless 0): its settings update
    // calls ours first, on its thread.
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        let hook: extern "system" fn(*mut u8) = victory_hle::title_settings_update_hook;
        // SAFETY: the image stays mapped and nothing of it has run yet; the
        // hook is a function of ours of that signature.
        unsafe { victory_loader::settings_hook::apply_asked(image.base(), size, hook as usize) };
        // Live Vignette and Depth of Field toggles (VICTORY_VIGNETTE,
        // VICTORY_DOF, and the F1 menu's Display tab; on by default).
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_hle::install_postfx(image.base(), size) };
    }
    // The Cheats tab needs a call-in on the threads with the game's task
    // queues (VICTORY_TITLE_QUEUE_HOOK, on unless 0): its task-queue
    // function calls ours first.
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        let hook: extern "system" fn(i32, usize) = victory_hle::title_queue_hook;
        // SAFETY: the image stays mapped and nothing of it has run yet; the
        // hook is a function of ours of that signature that does not unwind.
        unsafe { victory_loader::queue_hook::apply_asked(image.base(), size, hook as usize) };
    }
    // The output size and render scale (VICTORY_OUTPUT, VICTORY_RENDER_SCALE,
    // VICTORY_UPSCALER; each off without it). With the PC FSR only the wide
    // display's output (VICTORY_DISPLAY_WIDE), whose scene scale the FSR
    // patch already put in the image.
    #[cfg(windows)]
    if execute && (fsr.is_none() || fsr_output.is_some()) {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::resolution::apply_asked(image.base(), size, fsr.is_some()) };
    }
    // Experimental glass screen-space reflections (VICTORY_GLASS_SSR=1):
    // widens the reflection pre-pass SSR mask from opaque+water (0x05) to
    // opaque+glass+water (0x07).
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::glass_ssr::apply_asked(image.base(), size) };
    }
    // First person as a fourth View step (VICTORY_FIRST_PERSON=1; off: the
    // title is not touched). Villain-GH/victory-mods first-person 0001.
    #[cfg(windows)]
    if execute {
        let size = image.info().size_of_image as usize;
        // SAFETY: the image stays mapped and nothing of it has run yet.
        unsafe { victory_loader::first_person::apply_asked(image.base(), size) };
    }
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }
    victory_loader::report_crashes();
    victory_loader::set_before_thread_shutdown(victory_hle::known_pipelines::flush);
    victory_loader::log_crashes_to(temp.with_file_name("crashes.log"));
    // Our own dumps beside it: on an unhandled exception, and when the
    // frames stop (VICTORY_DUMP, VICTORY_HANG_DUMP).
    victory_loader::write_dumps_to(temp.with_file_name("dumps"));
    victory_loader::watch_for_hangs(victory_hle::frames_begun);
    // What ends the process when nothing can be allocated (the commit limit
    // reached), a stack overflow, or the console closed: to both logs.
    victory_core::last_words::init(Some(&temp.with_file_name("crashes.log")));
    victory_hle::runtime::use_console_timers();
    #[cfg(feature = "diagnostics")]
    diagnostics(&image, &cfg);
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    victory_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // SAFETY: imports are bound; from here on we run title code.
    let main = unsafe { Arc::new(image).spawn_main(dlls)? };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    victory_hle::known_pipelines::flush();
    println!("title exited with {code}");
    Ok(())
}

/// The debugging aids (README): scheduled stack dumps, watched values and
/// memory saved on a crash.
#[cfg(all(windows, feature = "diagnostics"))]
fn diagnostics(image: &victory_loader::LoadedImage, cfg: &victory_core::Config) {
    victory_loader::dump_stacks_on_schedule();
    victory_loader::profile_on_schedule(victory_hle::frame_phase);
    victory_hle::modules::audio::capture::start();
    watch(image.base(), image.info().size_of_image as usize);
    timers(image.base(), image.info().size_of_image as usize);
    poke(image.base(), image.info().size_of_image as usize);
    // Debugging aid: `VICTORY_CRASH_SAVE=<rva>:<len>,...` (hex) writes those
    // title ranges to `crash-<rva>.bin` in the cache dir on a crash.
    let size = image.info().size_of_image as usize;
    let ranges = std::env::var("VICTORY_CRASH_SAVE").unwrap_or_default();
    let hex = |s: &str| usize::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
    victory_loader::save_on_crash(
        ranges
            .split(',')
            .filter_map(|r| r.split_once(':'))
            .filter_map(|(rva, len)| Some((hex(rva)?, hex(len)?)))
            .filter(|&(rva, len)| rva.checked_add(len).is_some_and(|end| end <= size))
            .map(|(rva, len)| {
                let file = cfg.cache_dir.join(format!("crash-{rva:x}.bin"));
                (image.base() + rva, len, file)
            })
            .collect(),
    );
}

/// Debugging aid: `VICTORY_WATCH=<rva>,...` (hex) logs the u32 at each
/// title+rva whenever it changes, polled every 5 ms (an engine's state, say).
#[cfg(all(windows, feature = "diagnostics"))]
fn watch(base: usize, size: usize) {
    let Ok(list) = std::env::var("VICTORY_WATCH") else {
        return;
    };
    let rvas: Vec<usize> = list
        .split(',')
        .filter_map(|r| usize::from_str_radix(r.trim().trim_start_matches("0x"), 16).ok())
        .filter(|&rva| rva + 4 <= size)
        .collect();
    std::thread::spawn(move || {
        let mut seen = vec![None; rvas.len()];
        loop {
            for (&rva, seen) in rvas.iter().zip(&mut seen) {
                // SAFETY: four bytes inside the mapped image, checked above.
                let value = unsafe { ((base + rva) as *const u32).read_volatile() };
                if *seen != Some(value) {
                    eprintln!("VIctory: title+{rva:#x} = {value:#x}");
                    *seen = Some(value);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    });
}

/// Debugging aid: `VICTORY_TIMER_LOG=1` logs the title's timers once a
/// second (`victory_loader::frame_rate`): its frame time and limiter flag,
/// and each timer's two times, step in seconds and in milliseconds. Whether
/// game time keeps to the wall clock at any frame rate is read from these.
#[cfg(all(windows, feature = "diagnostics"))]
fn timers(base: usize, size: usize) {
    use victory_loader::frame_rate::{FRAME_US, LIMITER_ON, TIMERS};
    if std::env::var("VICTORY_TIMER_LOG").ok().as_deref() != Some("1") {
        return;
    }
    if TIMERS.iter().chain([&FRAME_US, &LIMITER_ON]).any(|&rva| rva + 0x14 > size) {
        return;
    }
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        let u32_at = |rva: usize| {
            // SAFETY: inside the mapped image (checked above), title data.
            unsafe { ((base + rva) as *const u32).read_volatile() }
        };
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let timers: Vec<String> = TIMERS
                .iter()
                .map(|&t| {
                    let step = f32::from_bits(u32_at(t + 0xc));
                    format!("{} {} {step:.4} {}", u32_at(t), u32_at(t + 4), u32_at(t + 0x10))
                })
                .collect();
            eprintln!(
                "VIctory: the title's timers at {} ms: frame_us {} limiter {} frames {}; timers (time ms, frames, step s, step ms): {}",
                start.elapsed().as_millis(),
                u32_at(FRAME_US),
                u32_at(LIMITER_ON) & 0xff,
                victory_hle::frames_begun(),
                timers.join(" | ")
            );
        }
    });
}

/// Debugging aid: `VICTORY_POKE=<rva>:<byte>,...` (hex) writes the byte at
/// each title+rva twice a second. A title that ends itself when its main
/// loop has not ticked for a while (Grand Theft Auto VI: 30 s) runs on
/// through slower frames with its tick flag poked. The address must be
/// writable title data.
#[cfg(all(windows, feature = "diagnostics"))]
fn poke(base: usize, size: usize) {
    let Ok(list) = std::env::var("VICTORY_POKE") else {
        return;
    };
    let hex = |s: &str| usize::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok();
    let pokes: Vec<(usize, u8)> = list
        .split(',')
        .filter_map(|p| p.split_once(':'))
        .filter_map(|(rva, byte)| Some((hex(rva)?, u8::try_from(hex(byte)?).ok()?)))
        .filter(|&(rva, _)| rva < size)
        .collect();
    std::thread::spawn(move || {
        loop {
            for &(rva, byte) in &pokes {
                // SAFETY: a byte inside the mapped image, checked above.
                unsafe { ((base + rva) as *mut u8).write_volatile(byte) };
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

/// DLLs the host or our runtime provide are never taken from the title.
#[cfg(windows)]
fn title_dll(host: &victory_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !victory_hle::registry().iter().any(|m| m.serves(dll))
}

/// The DLLs among `imported` (the main image's static imports) that must
/// come from the title's folder (`wanted`) but were not mapped from it:
/// none of their imports can be bound. Each named once, case ignored.
#[cfg(any(windows, test))]
fn absent_title_dlls(
    imported: &[&str],
    mapped: &[&str],
    wanted: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut absent: Vec<String> = Vec::new();
    for &dll in imported {
        let known = |list: &[&str]| list.iter().any(|m| m.eq_ignore_ascii_case(dll));
        if wanted(dll) && !known(mapped) && !absent.iter().any(|a| a.eq_ignore_ascii_case(dll)) {
            absent.push(dll.to_owned());
        }
    }
    absent
}

/// Title DLLs the title loads itself (`LoadLibrary`) that nothing imports,
/// e.g. The title's upscaler behind its FidelityFX loader.
#[cfg(windows)]
struct LateDlls {
    host: victory_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: victory_loader::UnimplementedPolicy,
    /// Every title DLL mapped so far, to bind new ones against.
    mapped: std::sync::Mutex<Vec<(String, victory_loader::LoadedImage)>>,
    lock: LoaderLock,
}

#[cfg(windows)]
impl LateDlls {
    /// Every `LoadLibrary` of the title comes here first. Returns a title
    /// image called `file`, mapping it and the title DLLs it needs first,
    /// binding them and running their `DllMain` on the calling thread, as
    /// the Windows loader would; `None` if `file` is no title image.
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, victory_loader::BindReport),
    ) -> Result<Option<usize>> {
        use victory_hle::runtime::{forget_image, image_named, set_image_path};
        // Waits while another thread initialises a DLL; a `DllMain` that
        // loads another DLL re-enters.
        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = victory_loader::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = victory_hle::HleResolver::new(self.host.clone());
                let old = victory_loader::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = victory_loader::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                let resolver = victory_hle::bink::SkipMovies { inner: &resolver };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }
                // Visible before their `DllMain`s run, which may load more.
                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };
            // As `LoadLibrary` does when a `DllMain` fails: detach what this
            // load attached (the failed one too) and unmap all of it.
            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

/// The Windows loader lock's shape: one thread at a time, re-entered by
/// the thread that holds it.
#[cfg(windows)]
#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

#[cfg(windows)]
impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        let result = f();
        let mut owner = lock();
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            self.free.notify_one();
        }
        result
    }
}

#[cfg(test)]
mod absent_tests {
    use super::absent_title_dlls;

    #[test]
    fn title_dlls_missing_from_the_folder_are_named_once() {
        // The host provides kernel32, our runtime d3d12_xs; the rest are the
        // title's own (#930: the four DLLs beside the executable missing).
        let wanted = |dll: &str| {
            !["KERNEL32.dll", "d3d12_xs.dll"]
                .iter()
                .any(|h| h.eq_ignore_ascii_case(dll))
        };
        let imported = [
            "KERNEL32.dll",
            "d3d12_xs.dll",
            "XboxBvhBuilder.dll",
            "MSVCP140.dll",
            "Bink2Scarlett.dll",
            "xboxbvhbuilder.dll",
        ];
        let mapped = ["msvcp140.dll"];
        assert_eq!(
            absent_title_dlls(&imported, &mapped, &wanted),
            ["XboxBvhBuilder.dll", "Bink2Scarlett.dll"]
        );
    }

    #[test]
    fn a_complete_package_has_nothing_absent() {
        let wanted = |dll: &str| dll.starts_with("Title");
        assert!(absent_title_dlls(&["Title.dll", "Host.dll"], &["TITLE.DLL"], &wanted).is_empty());
        assert!(absent_title_dlls(&[], &[], &wanted).is_empty());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::sync::{Arc, Mutex};

    #[test]
    fn loader_lock_is_reentrant_and_exclusive() {
        let lock = Arc::new(super::LoaderLock::default());
        assert_eq!(lock.hold(|| lock.hold(|| 7)), 7);
        let order = Arc::new(Mutex::new(Vec::new()));
        let other = lock.hold(|| {
            let (theirs, their_order) = (lock.clone(), order.clone());
            let other = std::thread::spawn(move || {
                theirs.hold(|| their_order.lock().unwrap().push(2));
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            order.lock().unwrap().push(1);
            other
        });
        other.join().unwrap();
        assert_eq!(*order.lock().unwrap(), [1, 2]);
    }

    #[test]
    fn cpu_feature_check_matches_host() {
        let skip = std::env::var(super::SKIP_CPU_CHECK_ENV).ok();
        #[cfg(target_arch = "x86_64")]
        let expected_ok =
            std::arch::is_x86_feature_detected!("avx2") || skip.as_deref() == Some("1");
        #[cfg(not(target_arch = "x86_64"))]
        let expected_ok = true;
        assert_eq!(super::check_cpu_features().is_ok(), expected_ok);
    }
}

/// Whether the title's texture level pool is sized by the card's and the
/// PC's memory when `VICTORY_TITLE_TEX_POOL_MB` is not set
/// (`VICTORY_MEMCUT_TEXPOOL`, on; `0`: the title's own 6,236 MB, 3,977 on a
/// Series S, as before). ReVIctory 5c47b6d with 208967f.
#[cfg(windows)]
fn memcut_texpool() -> bool {
    std::env::var_os("VICTORY_MEMCUT_TEXPOOL").is_none_or(|v| v != "0")
}

/// The texture level pool's limit in MB for a card of `vram_mb` dedicated
/// memory (0: unknown) and a PC of `ram_mb` (`None`: unknown), ReVIctory
/// 5c47b6d and 208967f: cards of 8 to 12 GB stay out of the system's paging
/// of the card's memory, and a 16 GB card does not hold more than the title
/// uses (some 3 GB of levels, peak 3,474 MB in
/// play-20261128-164643-fast-softpages, of the 6,236 it may). On a PC of 16 GB
/// or less at most 2,048 (1,536 on a Series S) for the PC's commit. A Series
/// X's tile heap asserts when it fills below 2,048 MB while streaming hard;
/// a Series S's fits in 1,536. `None`: the title's own.
#[cfg_attr(not(windows), allow(dead_code))]
fn title_tex_pool_tier(vram_mb: u64, ram_mb: Option<u64>, series_s: bool) -> Option<u32> {
    let mut mb = match vram_mb {
        1..=8192 => Some(if series_s { 1536 } else { 2048 }),
        8193..=10240 => Some(2048),
        10241..=12288 => Some(2560),
        12289..=16896 => Some(if series_s { 2048 } else { 3600 }),
        _ => None,
    };
    if ram_mb.is_some_and(|ram| ram <= 17_408) {
        let cap = if series_s { 1536 } else { 2048 };
        mb = Some(mb.map_or(cap, |mb: u32| mb.min(cap)));
    }
    mb
}

/// The PC's physical memory in MiB.
#[cfg(windows)]
fn total_ram_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m.ullTotalPhys >> 20)
}

#[cfg(test)]
mod tex_pool_tier_tests {
    use super::title_tex_pool_tier as tier;

    #[test]
    fn the_texture_pool_follows_the_cards_and_the_pcs_memory() {
        // This PC: a 16 GB card (16,304 MiB) and 31.6 GB of memory.
        assert_eq!(tier(16_304, Some(32_359), false), Some(3600));
        assert_eq!(tier(16_304, Some(32_359), true), Some(2048));
        assert_eq!(tier(8_192, Some(32_768), false), Some(2048));
        assert_eq!(tier(8_192, Some(32_768), true), Some(1536));
        assert_eq!(tier(10_240, None, false), Some(2048));
        assert_eq!(tier(12_288, None, false), Some(2560));
        // 24 GB and unknown cards: the title's own, but for a small PC.
        assert_eq!(tier(24_564, Some(65_536), false), None);
        assert_eq!(tier(0, None, false), None);
        assert_eq!(tier(0, Some(16_384), false), Some(2048));
        assert_eq!(tier(24_564, Some(16_384), true), Some(1536));
        assert_eq!(tier(16_304, Some(16_384), false), Some(2048));
    }
}

#[cfg(test)]
mod cpu_check_tests {
    use super::{SKIP_CPU_CHECK_ENV, check_cpu_features_with};

    #[test]
    fn avx2_present_passes() {
        assert!(check_cpu_features_with(true, None).is_ok());
        assert!(check_cpu_features_with(true, Some("0")).is_ok());
        assert!(check_cpu_features_with(true, Some("1")).is_ok());
    }

    #[test]
    fn avx2_missing_fails_with_clear_error() {
        for skip in [None, Some(""), Some("0"), Some("true")] {
            let err = check_cpu_features_with(false, skip).unwrap_err();
            let msg = err.to_string();
            assert!(msg.contains("AVX2"), "unexpected error: {msg}");
            assert!(msg.contains("Xbox Series"), "unexpected error: {msg}");
            assert!(msg.contains(SKIP_CPU_CHECK_ENV), "unexpected error: {msg}");
        }
    }

    #[test]
    fn skip_env_var_bypasses_missing_avx2() {
        assert!(check_cpu_features_with(false, Some("1")).is_ok());
    }
}

#[cfg(not(windows))]
pub fn run(_: &Path, _: Unimplemented, _: bool, _: bool, _: Console) -> Result<()> {
    anyhow::bail!("running titles requires Windows")
}
