//! One tracing setup for every binary.
//!
//! Filter with `VICTORY_LOG` (falls back to `RUST_LOG`), e.g.
//! `VICTORY_LOG=victory_loader=trace,info`. Debug and trace output exist
//! only in builds with the `diagnostics` feature; a plain release build
//! logs info and above whatever the filter asks for.
//!
//! `VICTORY_LOG_LINES=0` keeps only warnings and errors (neither the console
//! nor the log file gets the info lines, and their text is never made);
//! `set_quiet` changes that while the title runs (the bench pipe's
//! `set VICTORY_LOG_LINES off`).

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Whether only warnings and errors are logged now.
static QUIET: AtomicBool = AtomicBool::new(false);

/// Keeps only warnings and errors (`true`) or every line the filter lets
/// through (`false`), from the next line on.
pub fn set_quiet(quiet: bool) {
    QUIET.store(quiet, Relaxed);
}

/// Whether only warnings and errors are logged now.
pub fn quiet() -> bool {
    QUIET.load(Relaxed)
}

/// The quiet switch as a filter: below warnings, nothing while quiet.
fn loud_enough(meta: &tracing::Metadata<'_>) -> bool {
    !quiet() || *meta.level() <= tracing::Level::WARN
}

/// [`loud_enough`] as a layer. Lines below warnings are asked about at each
/// event (`Interest::sometimes`): a `filter_fn` caches its first answer per
/// callsite, so a line first seen loud stayed loud when the switch changed.
struct Quiet;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Quiet {
    fn register_callsite(&self, meta: &'static tracing::Metadata<'static>) -> tracing::subscriber::Interest {
        if *meta.level() <= tracing::Level::WARN {
            tracing::subscriber::Interest::always()
        } else {
            tracing::subscriber::Interest::sometimes()
        }
    }

    fn enabled(&self, meta: &tracing::Metadata<'_>, _: tracing_subscriber::layer::Context<'_, S>) -> bool {
        loud_enough(meta)
    }
}

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

pub fn init(default_level: &str) {
    let filter = std::env::var("VICTORY_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(default_level));
    set_quiet(std::env::var_os("VICTORY_LOG_LINES").is_some_and(|v| v == "0"));
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(Quiet)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(std::io::stderr),
        )
        .with(log_file().map(|file| {
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
        }))
        .try_init();
}

/// `VICTORY_LOG_FILE=<path>`: the same lines also go to that file (created
/// or truncated), so a run's numbers can be read afterwards. Logs carry game
/// data, so the path must be outside the repository (`policy`); a refused or
/// unopenable path is reported on stderr and the run goes on without it.
fn log_file() -> Option<std::fs::File> {
    let path = std::path::PathBuf::from(std::env::var_os("VICTORY_LOG_FILE")?);
    if let Err(e) = crate::policy::ensure_outside_repo(&path) {
        eprintln!("VIctory: VICTORY_LOG_FILE refused: {e}");
        return None;
    }
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    // Emptied, then written at its end: `last_words` appends to it through a
    // handle of its own, and a handle that writes at its own position would
    // write over those lines.
    std::fs::File::create(&path)
        .and_then(|_| std::fs::OpenOptions::new().append(true).open(&path))
        .map_err(|e| eprintln!("VIctory: VICTORY_LOG_FILE {}: {e}", path.display()))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    /// The quiet switch is one for the process: its tests take turns.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct Count(Arc<AtomicUsize>);

    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Count {
        fn on_event(&self, _: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    #[test]
    fn quiet_keeps_only_warnings_and_errors_and_changes_at_once() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let seen = Arc::new(AtomicUsize::new(0));
        let made = Arc::new(AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry()
            .with(Quiet)
            .with(Count(Arc::clone(&seen)));
        tracing::subscriber::with_default(subscriber, || {
            let line = |made: &AtomicUsize| {
                made.fetch_add(1, Relaxed);
                "text"
            };
            set_quiet(false);
            tracing::info!("{}", line(&made));
            assert_eq!(seen.load(Relaxed), 1);
            set_quiet(true);
            // The same callsite, now quiet: neither logged nor its text made.
            for _ in 0..2 {
                tracing::info!("{}", line(&made));
            }
            tracing::warn!("kept");
            assert_eq!((seen.load(Relaxed), made.load(Relaxed)), (2, 1));
            set_quiet(false);
            tracing::info!("{}", line(&made));
            assert_eq!(seen.load(Relaxed), 3);
        });
        set_quiet(false);
    }

    #[test]
    fn a_line_first_seen_loud_goes_quiet_with_the_whole_stack() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let seen = Arc::new(AtomicUsize::new(0));
        let subscriber = tracing_subscriber::registry()
            .with(CAP)
            .with(EnvFilter::new("info"))
            .with(Quiet)
            .with(Count(Arc::clone(&seen)))
            .with(Option::<Count>::None);
        tracing::subscriber::with_default(subscriber, || {
            // One callsite, first reached loud (what a filter_fn then kept).
            for quiet in [false, true, false, true] {
                set_quiet(quiet);
                tracing::info!("line");
            }
            tracing::warn!("kept");
        });
        set_quiet(false);
        assert_eq!(seen.load(Relaxed), 3);
    }
}
