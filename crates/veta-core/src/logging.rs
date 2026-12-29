//! The log file (#353, decision 123): what Veta did and what went wrong, to
//! find problems on other machines. Code logs with the `log` crate's macros
//! (`log::info!`, `log::warn!`, …); [`start`] sends them to
//! `<config dir>/logs/veta.log`, which the desktop app and `veta-cli` share.
//! Never log cell values or file paths (name files with [`file_kind`]).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter, Log, Metadata, Record};

/// Size at which the log is moved to `veta.1.log` and a new one started.
const MAX_BYTES: u64 = 2 << 20;
/// Old logs kept besides `veta.log` (`veta.1.log` is the newest).
const OLD_LOGS: usize = 2;

/// Veta's config directory: `$VETA_CONFIG_DIR` if set, otherwise the OS
/// convention (`%APPDATA%\veta`, `~/Library/Application Support/veta`,
/// `$XDG_CONFIG_HOME/veta` or `~/.config/veta`).
pub fn config_dir() -> Option<PathBuf> {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = env("VETA_CONFIG_DIR") {
        return Some(dir);
    }
    let base = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    };
    base.map(|b| b.join("veta"))
}

/// How the log names a file: by its type only (`a .parquet file`), as a
/// path can hold a user name or revealing folder names (#366).
pub fn file_kind(path: &Path) -> String {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("a .{} file", ext.to_lowercase()),
        None => "a file without extension".into(),
    }
}

/// Where the logs are: `<config dir>/logs`.
pub fn logs_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("logs"))
}

/// Starts logging to `veta.log` in [`logs_dir`] for `program` (`veta`,
/// `veta-cli`), records panics there with their trace, and logs a first
/// line about the machine. `$VETA_LOG` (`error`, `warn`, `info`, `debug`,
/// `trace`, `off`) sets how much Veta logs; other crates log warnings and
/// errors only, iced also what it reports at start. With `off` no file is
/// made. Logging problems never stop Veta: without a log file, nothing is
/// logged.
pub fn start(program: &'static str) {
    let Some(dir) = logs_dir() else { return };
    let level = std::env::var("VETA_LOG")
        .ok()
        .and_then(|l| l.parse().ok())
        .unwrap_or(LevelFilter::Info);
    if level == LevelFilter::Off {
        return;
    }
    let Some(logger) = FileLogger::open(&dir, program, level) else {
        return;
    };
    if log::set_boxed_logger(Box::new(logger)).is_err() {
        return;
    }
    log::set_max_level(level);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let backtrace = std::backtrace::Backtrace::force_capture();
        log::error!(
            "panic in thread {}: {info}\n{backtrace}",
            thread.name().unwrap_or("unnamed")
        );
        previous(info);
    }));
    log::info!(
        "{program} {} started on {} {}, {} threads, {} MiB RAM",
        crate::version::LONG,
        sysinfo::System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into()),
        std::env::consts::ARCH,
        std::thread::available_parallelism().map_or(0, |n| n.get()),
        crate::memory::total_ram() >> 20,
    );
}

/// Writes log lines to a file, moving it aside when it grows past
/// [`MAX_BYTES`].
struct FileLogger {
    program: &'static str,
    dir: PathBuf,
    level: LevelFilter,
    /// The open file and the bytes in it.
    file: Mutex<(File, u64)>,
}

impl FileLogger {
    fn open(dir: &Path, program: &'static str, level: LevelFilter) -> Option<Self> {
        std::fs::create_dir_all(dir).ok()?;
        let (file, size) = open_log(dir)?;
        Some(Self {
            program,
            dir: dir.to_owned(),
            level,
            file: Mutex::new((file, size)),
        })
    }
}

/// `veta.log` in `dir`, for appending (moved aside first if full), and its
/// size.
fn open_log(dir: &Path) -> Option<(File, u64)> {
    let path = dir.join("veta.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= MAX_BYTES) {
        rotate(dir);
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .ok()?;
    let size = file.metadata().map_or(0, |m| m.len());
    Some((file, size))
}

/// `veta.log` becomes `veta.1.log`, `veta.1.log` `veta.2.log`, …; the
/// oldest goes. Another Veta may do the same at once: whichever renames
/// first wins, the other finds nothing to move.
fn rotate(dir: &Path) {
    let name = |n: usize| match n {
        0 => dir.join("veta.log"),
        n => dir.join(format!("veta.{n}.log")),
    };
    for n in (0..OLD_LOGS).rev() {
        let _ = std::fs::rename(name(n), name(n + 1));
    }
}

/// Whether a message from `target` at `level` is logged when Veta logs up
/// to `veta`: Veta's crates up to `veta`; iced's wgpu renderer up to info
/// (at start it lists the graphics adapters, none when drawing falls back
/// to software); wgpu's Vulkan layer errors only (it warns of every
/// missing extension); others warnings and errors.
fn enabled(target: &str, level: Level, veta: LevelFilter) -> bool {
    let crate_name = target.split("::").next().unwrap_or(target);
    let limit = match crate_name {
        "veta" => veta,
        name if name.starts_with("veta_") => veta,
        "iced_wgpu" => veta.min(LevelFilter::Info),
        "wgpu_hal" => veta.min(LevelFilter::Error),
        _ => veta.min(LevelFilter::Warn),
    };
    level <= limit
}

/// Longest message kept from other crates (some print whole structures).
const MAX_OTHER_MESSAGE: usize = 2000;

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        enabled(metadata.target(), metadata.level(), self.level)
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let mut message = record.args().to_string();
        if !record.target().starts_with("veta") && message.len() > MAX_OTHER_MESSAGE {
            let mut end = MAX_OTHER_MESSAGE;
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
            message.push_str(" …");
        }
        let line = format!(
            "{} {:<5} {} {} {}: {message}\n",
            timestamp(SystemTime::now()),
            record.level(),
            self.program,
            std::process::id(),
            record.target(),
        );
        let Ok(mut guard) = self.file.lock() else {
            return;
        };
        if guard.1 >= MAX_BYTES
            && let Some(fresh) = {
                rotate(&self.dir);
                open_log(&self.dir)
            }
        {
            *guard = fresh;
        }
        if guard.0.write_all(line.as_bytes()).is_ok() {
            guard.1 += line.len() as u64;
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock() {
            let _ = guard.0.flush();
        }
    }
}

/// `time` in UTC as `2026-12-18 13:02:25.123Z`.
fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Days since 1970-01-01 to a date (Howard Hinnant's civil_from_days).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60,
        since.subsec_millis()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn files_are_named_by_type() {
        assert_eq!(
            file_kind(Path::new("/home/ana/Pay.PARQUET")),
            "a .parquet file"
        );
        assert_eq!(
            file_kind(Path::new("C:\\data\\notes")),
            "a file without extension"
        );
    }

    #[test]
    fn timestamps_are_utc_dates() {
        let at = |secs: u64, millis: u64| {
            timestamp(UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(millis))
        };
        assert_eq!(at(0, 0), "1970-01-01 00:00:00.000Z");
        // 2024-02-29 (a leap day) 23:59:59.
        assert_eq!(at(1_709_251_199, 5), "2024-02-29 23:59:59.005Z");
        assert_eq!(at(1_798_000_000, 0), "2026-12-23 04:26:40.000Z");
    }

    #[test]
    fn veta_logs_more_than_other_crates() {
        let info = LevelFilter::Info;
        assert!(enabled("veta_core::frame", Level::Info, info));
        assert!(enabled("veta_cli", Level::Info, info));
        assert!(!enabled("veta_gui::app", Level::Debug, info));
        assert!(enabled("iced_wgpu::window", Level::Info, info));
        assert!(!enabled("iced_winit", Level::Info, info));
        assert!(!enabled("wgpu_hal::vulkan", Level::Warn, info));
        assert!(enabled("wgpu_hal::vulkan", Level::Error, info));
        assert!(!enabled("wgpu_core::device", Level::Info, info));
        assert!(enabled("wgpu_core::device", Level::Warn, info));
        assert!(enabled("veta_gui", Level::Debug, LevelFilter::Debug));
        assert!(!enabled("naga", Level::Debug, LevelFilter::Debug));
        assert!(!enabled("veta_core", Level::Error, LevelFilter::Off));
    }

    #[test]
    fn a_full_log_moves_aside() {
        let dir = veta_testkit::TempDir::new();
        let logger = FileLogger::open(dir.path(), "test", LevelFilter::Info).unwrap();
        let record = |text: &str| {
            logger.log(
                &Record::builder()
                    .args(format_args!("{text}"))
                    .level(Level::Info)
                    .target("veta_core")
                    .build(),
            );
        };
        record("first");
        let line = std::fs::read_to_string(dir.join("veta.log")).unwrap();
        assert!(line.contains("INFO  test "), "{line}");
        assert!(line.trim_end().ends_with("veta_core: first"), "{line}");
        // Past the size limit, the next line starts a new file.
        logger.file.lock().unwrap().1 = MAX_BYTES;
        record("second");
        let old = std::fs::read_to_string(dir.join("veta.1.log")).unwrap();
        let new = std::fs::read_to_string(dir.join("veta.log")).unwrap();
        assert!(old.contains("first") && !old.contains("second"));
        assert!(new.contains("second") && !new.contains("first"));
        // Two more rotations: the oldest goes, two old logs stay.
        for text in ["third", "fourth"] {
            logger.file.lock().unwrap().1 = MAX_BYTES;
            record(text);
        }
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        let oldest = std::fs::read_to_string(dir.join("veta.2.log")).unwrap();
        assert!(oldest.contains("second"));
    }
}
