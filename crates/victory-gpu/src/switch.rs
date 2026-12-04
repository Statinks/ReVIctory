//! The `VICTORY_*` on/off switches (`VICTORY_D3D12_DEBUG=1` and its siblings).

use std::ffi::OsStr;

/// Whether a switch's value turns it on: it is set, and is not `0`.
///
/// A switch used to be on whenever its variable existed, so `VICTORY_D3D12_WARP=0` (typed to switch it off, or left
/// over from comparing two runs) still selected the software adapter. Any other value keeps the old meaning.
fn value_is_on(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v != "0")
}

/// Whether the environment variable `name` switches something on.
pub(crate) fn on(name: &str) -> bool {
    value_is_on(std::env::var_os(name).as_deref())
}

/// A switch that is on unless its variable is `0`, read once; with
/// `VICTORY_AB` naming it (diagnostics builds, `crate::ab`), on and off while
/// the title runs; with `VICTORY_LIVE` naming it, a bench override
/// (`crate::bench`) first.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! toggled {
    ($name:literal) => {{
        #[cfg(feature = "diagnostics")]
        {
            static LIVE: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
            static BIT: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
            match LIVE.get_or_init(|| $crate::bench::live_slot($name)).and_then($crate::bench::live_at) {
                Some(on) => on,
                None => match BIT.get_or_init(|| match $crate::ab::bit($name) {
                    Some(bit) => Err(bit),
                    None => Ok(std::env::var_os($name).is_none_or(|v| v != "0")),
                }) {
                    Ok(on) => *on,
                    Err(bit) => $crate::ab::on(*bit),
                },
            }
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| std::env::var_os($name).is_none_or(|v| v != "0"))
        }
    }};
}

/// A piece of ReVIctory 5c47b6d (as [`memcut!`]) that is off unless
/// `VICTORY_MEMCUT_<PIECE>` is `1`, read once: the pieces that undo what this
/// PC measured it needs (POOL: the blocks made ahead against the device
/// losses of runs n08/n11; BAR_CAP: the 2,048 MB of windows in card memory
/// that took the worst frame from 162-202 ms to 62 in run 000024).
#[macro_export]
#[doc(hidden)]
macro_rules! memcut_asked {
    ($piece:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os(concat!("VICTORY_MEMCUT_", $piece)).is_some_and(|v| v == "1"))
    }};
}

/// A piece of ReVIctory 5c47b6d ("memory/vram: cut Working Set by ~10 GiB,
/// Private Commit by ~7.5 GiB, and add 8-12 GB VRAM tier scaling") and its
/// follow-ups 208967f and 264c5f8, ported by hand: on unless
/// `VICTORY_MEMCUT_<PIECE>` is `0`, read once. Off, the piece does exactly
/// what mega did before. Not A/B-able on purpose: some pieces size pools
/// and caches, which must not change their mind while the title runs.
#[macro_export]
#[doc(hidden)]
macro_rules! memcut {
    ($piece:literal) => {{
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os(concat!("VICTORY_MEMCUT_", $piece)).is_none_or(|v| v != "0"))
    }};
}

/// Whether an off-by-default switch's value turns it on: `1`, spaces around
/// it allowed (as [`cpu_cuts`] reads its own).
pub(crate) fn asked_value(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// A switch that is off unless its variable is `1`, read once; with
/// `VICTORY_AB` naming it (diagnostics builds, `crate::ab`), on and off while
/// the title runs; with `VICTORY_LIVE` naming it, a bench override
/// (`crate::bench`) first. [`toggled!`] the other way round: what code it
/// guards must be right whichever way it was the moment before.
#[cfg(windows)]
#[macro_export]
#[doc(hidden)]
macro_rules! asked_on {
    ($name:literal) => {{
        #[cfg(feature = "diagnostics")]
        {
            static LIVE: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
            static BIT: std::sync::OnceLock<Result<bool, u32>> = std::sync::OnceLock::new();
            match LIVE.get_or_init(|| $crate::bench::live_slot($name)).and_then($crate::bench::live_at) {
                Some(on) => on,
                None => match BIT.get_or_init(|| match $crate::ab::bit($name) {
                    Some(bit) => Err(bit),
                    None => Ok($crate::switch::asked_value(std::env::var($name).ok().as_deref())),
                }) {
                    Ok(on) => *on,
                    Err(bit) => $crate::ab::on(*bit),
                },
            }
        }
        #[cfg(not(feature = "diagnostics"))]
        {
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| $crate::switch::asked_value(std::env::var($name).ok().as_deref()))
        }
    }};
}

/// What [`cpu_cuts`] said last (for code that must not read the switch
/// itself: the counting allocator, `crate::copystat`).
static CPU_CUTS_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Bumped each time [`cpu_cuts`] is seen to change: per-thread caches kept
/// only while it is on are emptied when it differs from theirs.
static CPU_CUTS_EPOCH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// CPU cuts of the GPU translation hot paths (`VICTORY_CPU_CUTS=1`, off by
/// default; with `VICTORY_AB` or `VICTORY_LIVE` naming it, on and off while
/// the title runs): batched release and nulling of dynamic descriptor slots,
/// a per-thread cache of placed-view shapes, table entries resolved once per
/// draw, `Deferred` kept with its capacity across list resets, repeated
/// identical refreshes skipped, partial selection of due texture slots,
/// pre-made null views copied, and mirror-cache hits copied straight into the
/// slot. Ported from the ray-tracing fork's CPU cuts (d614774).
#[cfg(windows)]
pub(crate) fn cpu_cuts() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let on = cpu_cuts_read();
    if CPU_CUTS_SEEN.load(Relaxed) != on && CPU_CUTS_SEEN.swap(on, Relaxed) != on {
        CPU_CUTS_EPOCH.fetch_add(1, Relaxed);
    }
    on
}

/// What [`cpu_cuts`] said last, without reading the switch (no locks, no
/// allocation: safe inside the global allocator).
#[cfg(all(windows, feature = "diagnostics"))]
#[inline]
pub(crate) fn cpu_cuts_seen() -> bool {
    CPU_CUTS_SEEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The number of times [`cpu_cuts`] has changed.
#[cfg(windows)]
#[inline]
pub(crate) fn cpu_cuts_epoch() -> u32 {
    CPU_CUTS_EPOCH.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(windows)]
fn cpu_cuts_read() -> bool {
    const NAME: &str = "VICTORY_CPU_CUTS";
    #[cfg(feature = "diagnostics")]
    {
        use std::sync::OnceLock;
        static LIVE: OnceLock<Option<usize>> = OnceLock::new();
        static BIT: OnceLock<Option<u32>> = OnceLock::new();
        if let Some(on) = LIVE.get_or_init(|| crate::bench::live_slot(NAME)).and_then(crate::bench::live_at) {
            return on;
        }
        if let Some(bit) = *BIT.get_or_init(|| crate::ab::bit(NAME)) {
            return crate::ab::on(bit);
        }
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(NAME).is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("CPU cuts of the translation hot paths on (VICTORY_CPU_CUTS=1)");
        }
        on
    })
}

#[cfg(test)]
mod tests {
    use super::value_is_on;
    use std::ffi::OsStr;

    #[test]
    fn unset_is_off() {
        assert!(!value_is_on(None));
    }

    #[test]
    fn zero_is_off() {
        assert!(!value_is_on(Some(OsStr::new("0"))));
    }

    #[test]
    fn one_is_on() {
        assert!(value_is_on(Some(OsStr::new("1"))));
    }

    /// The off-by-default switches (`asked_on!`) are on with `1` alone.
    #[test]
    fn asked_switches_are_on_with_1_alone() {
        use super::asked_value;
        assert!(asked_value(Some("1")) && asked_value(Some(" 1 ")));
        for value in [None, Some(""), Some("0"), Some("2"), Some("on"), Some("true"), Some("11")] {
            assert!(!asked_value(value), "{value:?}");
        }
    }

    #[test]
    fn other_values_keep_their_old_meaning() {
        // Documented as `=1`; anything else that was on before stays on: only `0` is new.
        for value in ["", "true", "yes", "2", "00", " 0", "0 "] {
            assert!(value_is_on(Some(OsStr::new(value))), "{value:?}");
        }
    }
}
