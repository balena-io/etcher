//! A small persisted config file, shared by every toggle that needs to
//! survive a restart: currently `update`'s "automatically check for
//! updates" and `telemetry`'s "report crashes and usage" (see both
//! modules' own docs for what each actually means). One file, one struct:
//! each setter reads the current file, flips only its own field, and
//! writes the whole thing back — two independent "read whole file,
//! overwrite with one field" setters sharing a file would silently
//! clobber whichever field the other last wrote, which an earlier version
//! of this (before the two toggles existed together) didn't have to guard
//! against.
//!
//! Fail-open per field, not per file: a missing, unreadable or malformed
//! file reads back as every field's own default — `update_check_enabled`
//! defaults to `true` (checking is the existing behavior, keep it unless
//! the user turns it off), `telemetry_enabled` defaults to `false`
//! (opt-in, never the other way around — see `telemetry`'s own doc for
//! why). A write failure is swallowed the same way every other path here
//! already is: the toggle just reverts to its default next launch rather
//! than erroring whatever screen flipped it.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_true")]
    pub update_check_enabled: bool,
    #[serde(default)]
    pub telemetry_enabled: bool,
    /// Whether a person has actually been asked (and answered) the
    /// telemetry consent question, by any of the three front ends, a CLI
    /// flag, or an env var — see `telemetry::decide`'s own doc. Distinct
    /// from `telemetry_enabled` itself: without this, there would be no way
    /// to tell "explicitly declined" apart from "never asked", and a front
    /// end would keep prompting someone who already said no.
    #[serde(default)]
    pub telemetry_decided: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            update_check_enabled: true,
            telemetry_enabled: false,
            telemetry_decided: false,
        }
    }
}

fn default_true() -> bool {
    true
}

/// The persisted settings, or every field's own default if the file is
/// missing, unreadable, malformed, or there is nowhere private to put it
/// (see [`private_dir`]).
pub fn read() -> Settings {
    config_path()
        .and_then(|path| etcher_core::safe_fs::read_to_string_no_follow(&path).ok())
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

/// Reads the current settings, lets `f` change them, and writes the result
/// back — the read-modify-write this module's doc comment explains is
/// needed once more than one field lives in the same file. A no-op, same
/// as a write failure, when there is nowhere private to put it: the toggle
/// just reverts to its default next launch, same as any other write
/// failure here, rather than being persisted somewhere another local user
/// could tamper with.
pub fn write(f: impl FnOnce(&mut Settings)) {
    let mut settings = read();
    f(&mut settings);
    let Some(path) = config_path() else { return };
    if let Ok(json) = serde_json::to_string_pretty(&settings) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = etcher_core::safe_fs::write_atomic_no_follow(&path, json.as_bytes());
    }
}

fn config_path() -> Option<PathBuf> {
    Some(private_dir()?.join("config.json"))
}

/// A real, persisted-across-reboots private directory, unlike a cache
/// directory a reboot or routine cleanup can clear — also where
/// `tui::log_path` keeps the terminal UI's own log. Hand-rolled rather
/// than pulling in a `dirs`-style crate for one path: Etcher's own
/// convention, one function per platform family.
///
/// `None` only in an unusual, locked-down environment with no per-user
/// profile directory at all (no `HOME`/`APPDATA`, or `XDG_CONFIG_HOME` and
/// `HOME` both unset on Linux). Earlier versions of this fell back to a
/// fixed name under the shared OS temp directory in that case; callers now
/// fail closed instead (keep settings as in-memory defaults, skip writing
/// a log) — a shared, world-writable directory lets another local user
/// plant a symlink at that predictable name and redirect this process's
/// own writes to a file of their choosing, or plant a crafted file Etcher
/// then reads back as if it were its own (notably, forcing
/// `telemetry_enabled`/`telemetry_decided` on without real consent).
///
/// `ETCHER_CONFIG_DIR` overrides this — test-only, not documented for real
/// use (same spirit as `update::api_base`'s own override): without it,
/// every test here would read and write the real user's actual settings
/// file.
pub(crate) fn private_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("ETCHER_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join("Library/Application Support/Etcher"))
    } else if cfg!(windows) {
        let appdata = std::env::var_os("APPDATA")?;
        Some(PathBuf::from(appdata).join("Etcher"))
    } else if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        Some(PathBuf::from(xdg).join("etcher"))
    } else {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".config/etcher"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Points `config_dir()` at a fresh temp directory for the duration of
    /// `f`, so a test never touches the real user's settings file — and
    /// restores (or clears) the env var afterward so tests run in any
    /// order don't leak into each other. Single-threaded by construction
    /// (`cargo test` runs this crate's tests in one process with several
    /// threads, but each test's own `tempfile::TempDir` is unique and nothing
    /// else reads `ETCHER_CONFIG_DIR` concurrently with these), still wrapped
    /// in a `Mutex` below because env vars are genuinely global, unlike a
    /// tempdir path.
    fn with_temp_config_dir(f: impl FnOnce(&std::path::Path)) {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        // SAFETY: serialized by `LOCK` above, and restored before it's
        // released — no other thread can observe an intermediate value.
        unsafe {
            std::env::set_var("ETCHER_CONFIG_DIR", dir.path());
        }
        f(dir.path());
        unsafe {
            std::env::remove_var("ETCHER_CONFIG_DIR");
        }
    }

    #[test]
    fn defaults_when_the_file_is_missing() {
        with_temp_config_dir(|_| {
            let settings = read();
            assert!(settings.update_check_enabled);
            assert!(!settings.telemetry_enabled);
            assert!(!settings.telemetry_decided);
        });
    }

    #[test]
    fn writing_one_field_does_not_clobber_the_other() {
        with_temp_config_dir(|_| {
            write(|s| s.update_check_enabled = false);
            write(|s| s.telemetry_enabled = true);
            let settings = read();
            assert!(!settings.update_check_enabled);
            assert!(settings.telemetry_enabled);
        });
    }

    #[test]
    fn a_malformed_file_reads_back_as_defaults() {
        with_temp_config_dir(|dir| {
            std::fs::write(dir.join("config.json"), "not json").unwrap();
            let settings = read();
            assert!(settings.update_check_enabled);
            assert!(!settings.telemetry_enabled);
        });
    }
}
