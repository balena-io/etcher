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
/// missing, unreadable or malformed.
pub fn read() -> Settings {
    std::fs::read_to_string(config_path())
        .ok()
        .and_then(|data| serde_json::from_str(&data).ok())
        .unwrap_or_default()
}

/// Reads the current settings, lets `f` change them, and writes the result
/// back — the read-modify-write this module's doc comment explains is
/// needed once more than one field lives in the same file.
pub fn write(f: impl FnOnce(&mut Settings)) {
    let mut settings = read();
    f(&mut settings);
    if let Ok(json) = serde_json::to_string_pretty(&settings) {
        if let Some(dir) = config_path().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(config_path(), json);
    }
}

fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// A real, persisted-across-reboots config directory, unlike a cache
/// directory a reboot or routine cleanup can clear. Hand-rolled rather than
/// pulling in a `dirs`-style crate for one path: Etcher's own convention,
/// one function per platform family, same spirit as `tui::log_path`'s plain
/// `$TMPDIR` join elsewhere in this crate.
///
/// `ETCHER_CONFIG_DIR` overrides this — test-only, not documented for real
/// use (same spirit as `update::api_base`'s own override): without it,
/// every test here would read and write the real user's actual settings
/// file.
fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ETCHER_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library/Application Support/Etcher");
        }
    } else if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Etcher");
        }
    } else {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("etcher");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config/etcher");
        }
    }
    // No usable home/profile dir (an unusual, locked-down environment): fall
    // back to the temp dir rather than panicking or erroring — this is only
    // ever consulted for an optional, fail-open toggle.
    std::env::temp_dir().join("etcher-config")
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
