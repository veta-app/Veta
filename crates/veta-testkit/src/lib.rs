//! Test helpers shared by Veta's crates.
//!
//! Fixtures are generated at test time instead of committed as binary files.

#![allow(clippy::unwrap_used)] // Test-only crate: panicking on setup failure is intended.

pub mod fixtures;
pub mod scenario;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A temporary directory deleted on drop.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let name = format!(
            "veta-test-{}-{}-{}",
            std::process::id(),
            nanos,
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Path of a file inside the directory.
    pub fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Default for TempDir {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// How a process ended, when it didn't simply exit: "killed by signal 11
/// (SIGSEGV)" on Unix, "crashed with 0xC0000005 (access violation)" on
/// Windows. `None` for an ordinary exit code (#352).
pub fn crash(status: &std::process::ExitStatus) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let signal = status.signal()?;
        let name = match signal {
            4 => " (SIGILL)",
            6 => " (SIGABRT)",
            7 | 10 => " (SIGBUS)",
            9 => " (SIGKILL)",
            11 => " (SIGSEGV)",
            _ => "",
        };
        Some(format!("killed by signal {signal}{name}"))
    }
    #[cfg(windows)]
    {
        // Windows reports a crash as an exit code with the top bits set
        // (an NTSTATUS error).
        let code = status.code()? as u32;
        if code < 0xC000_0000 {
            return None;
        }
        let name = match code {
            0xC000_0005 => " (access violation)",
            0xC000_001D => " (illegal instruction)",
            0xC000_00FD => " (stack overflow)",
            0xC000_0374 => " (heap corruption)",
            0xC000_0409 => " (stack buffer overrun / fail fast)",
            _ => "",
        };
        Some(format!("crashed with 0x{code:08X}{name}"))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = status;
        None
    }
}
