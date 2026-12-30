//! Minimal, opt-in telemetry, sent to two different balena-run backends —
//! crash reports and coarse usage counts are **not** the same destination,
//! deliberately: a crash report goes to balena's existing Sentry project
//! over a hand-rolled envelope POST (see `client`); a usage count goes to
//! balena's Amplitude proxy instead (see `amplitude`), because Sentry's
//! per-project event quota is sized for crash volume, not one event per
//! flash/clone/boot attempt — Etcher found this out the hard way
//! (2026-12-29: routing usage counts through Sentry too would have burned
//! through its quota almost immediately). Neither client uses its vendor's
//! SDK, so every field either one sends is listed right here, not attached
//! automatically by something else's defaults.
//!
//! **Off by default, opt-in only** (the user's explicit decision,
//! 2026-12-29 — GDPR's stricter reading, not the old Electron app's actual
//! default, which was opt-out). See [`is_enabled`]/[`set_enabled`], backed
//! by `crate::settings` and wired into the GUI's Settings panel
//! (`gui::render_settings`) and the `etcher telemetry` CLI command.
//! `DO_NOT_TRACK` (any value but `0`) and `ETCHER_TELEMETRY=0` always
//! override the persisted setting to off, checked fresh on every call.
//!
//! Also gated at compile time, independently per destination: [`dsn`] reads
//! `ETCHER_SENTRY_DSN` for crash reports; `amplitude::configured` reads
//! `ETCHER_ANALYTICS_URL`/`ETCHER_ANALYTICS_PROJECT` for usage counts. Both
//! are baked in only by the release publish workflow from GitHub secrets. A
//! dev build has neither, so [`record`] and the panic hook are guaranteed
//! no-ops there — there's nothing to send even if the persisted setting
//! were somehow on (it can't be, in a fresh dev checkout: see
//! `crate::settings`'s fail-open-to-`false` default).
//!
//! **What's ever sent:** an event name, a handful of enum-valued properties
//! (OS, arch, app version, outcome), a random per-process id (Amplitude's
//! `device_id`, required by its protocol but never persisted — see
//! `amplitude`'s module doc for why this is "one run", not "one machine"),
//! and — for a crash — the panic message and its `file:line`, with every
//! `/`- or `\`-containing token replaced by `[PATH]` (see [`scrub_paths`]).
//!
//! **Never sent:** a file or image path/name, a URL, drive model/serial or
//! any other hardware identifier, the machine's hostname (no `server_name`
//! is ever set), an IP address or derived location in the event body (no
//! `ip`/`user`/`location_lat`/`location_lng` field is ever set — though the
//! HTTP connection itself still exposes the connecting IP to whichever
//! proxy/ingest endpoint receives it, same as any other request over the
//! network; see `docs/TELEMETRY.md` for the honest version of this), or
//! anything from `EtcherError::message` — those are human-written strings
//! that routinely embed a path (e.g. `EtcherError::io`'s `format!("opening
//! {}", path.display())` call sites throughout this workspace); only an
//! [`ErrorCode`](etcher_core::ErrorCode)'s own variant name ever rides
//! along, via [`Outcome::Failed`].
//!
//! **No install id.** This counts *events*, not *users*: neither backend
//! can tell two runs on the same machine apart from two different machines,
//! and nothing pseudonymous ever persists to disk.
//!
//! **The elevated helper never calls this.** It runs as root (Linux/
//! Windows) and can't see the invoking user's own consent setting (`pkexec`
//! strips the environment, and it doesn't share the invoking user's config
//! directory either) — so it must stay silent, and does: the parent
//! process is what reports a flash's outcome, by `ErrorCode`, once the
//! helper's reply comes back over IPC.

mod amplitude;
mod client;
mod panic_hook;

pub use panic_hook::install_panic_hook;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Mirrors `enabled_now()`, primed by [`init`] — read by the panic hook
/// instead of calling `enabled_now()` directly, since that touches the
/// filesystem (`crate::settings::read`) and a panic hook should do as
/// little work, and as little that could itself fail in a strange way
/// (mid-unwind, possibly mid-OOM), as it has to.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Set only by [`accept_for_this_session`] — an undecided `--json` run acts
/// as accepted for *this process only*; nothing is written to
/// `crate::settings`, so the very next invocation (json or not) is still
/// undecided and a front end that can actually ask still will. See
/// `apply_startup_consent`'s own doc for why `--json` gets this instead of
/// a real [`decide`].
static SESSION_ACCEPTED: AtomicBool = AtomicBool::new(false);

/// `ETCHER_SENTRY_DSN`, baked in at compile time by the publish workflow
/// (`.github/actions/publish/action.yml`) from a GitHub secret — ordinary
/// Sentry practice, not a password: a DSN only lets a client *submit*
/// events, never read a project's existing data, so it's meant to be
/// embedded in a distributed client the way the old Electron app's own
/// `SENTRY_TOKEN` already was.
fn dsn() -> Option<&'static str> {
    option_env!("ETCHER_SENTRY_DSN")
}

/// Call once at startup, after the settings file is readable — primes
/// [`ENABLED`] for the panic hook. Safe to skip (the hook just stays off)
/// but every real entry point (`main`) calls it before installing the hook.
pub fn init() {
    ENABLED.store(enabled_now(), Ordering::Relaxed);
}

/// Whether telemetry will actually send right now: either the persisted
/// setting, or [`SESSION_ACCEPTED`] (a `--json` run that had no decision to
/// fall back on — see [`accept_for_this_session`]) — and no
/// `DO_NOT_TRACK`/`ETCHER_TELEMETRY=0` override. Doesn't check either
/// destination's own compile-time config (`dsn()`/`amplitude::configured`):
/// a build with only one of the two secrets baked in should still send to
/// whichever one it has, so each call site (`record`/`report_panic`) checks
/// its own destination separately instead.
pub(crate) fn enabled_now() -> bool {
    !env_override_off()
        && (SESSION_ACCEPTED.load(Ordering::Relaxed) || crate::settings::read().telemetry_enabled)
}

/// `DO_NOT_TRACK`/`ETCHER_TELEMETRY=0` specifically — kept separate from
/// [`enabled_now`]'s other two conditions (the setting, the compiled-in
/// DSN) so `etcher telemetry status` can say *which* reason is why nothing
/// would actually send, instead of lumping "no env override" and "this is
/// a dev build with no DSN baked in" into the same message.
pub(crate) fn env_override_off() -> bool {
    std::env::var_os("DO_NOT_TRACK").is_some_and(|v| v != "0")
        || std::env::var("ETCHER_TELEMETRY").is_ok_and(|v| v == "0")
}

/// Whether this build even has somewhere to send crash reports — `false`
/// for every dev/local build, `true` only for a release built with
/// `ETCHER_SENTRY_DSN` set (see the module doc).
pub(crate) fn has_dsn() -> bool {
    dsn().is_some()
}

/// Whether this build even has somewhere to send usage counts — the
/// Amplitude-proxy equivalent of [`has_dsn`].
pub(crate) fn has_analytics() -> bool {
    amplitude::configured()
}

/// Whether this build has *anywhere* to send telemetry at all — `etcher
/// telemetry status`/`on` use this to explain an "on" setting that still
/// won't actually send anything in a dev build, without claiming a
/// specific destination that might actually be configured (a crash-only or
/// usage-only build is possible, if only one secret was ever set, so this
/// doesn't collapse the two into one check).
pub(crate) fn has_any_destination() -> bool {
    has_dsn() || has_analytics()
}

/// Whether the persisted setting has telemetry on — doesn't account for
/// `DO_NOT_TRACK`/`ETCHER_TELEMETRY`/a missing DSN (those only gate whether
/// anything is actually *sent*; this is what the Settings panel's toggle
/// and `etcher telemetry status` show, the setting itself, not the
/// combined outcome).
pub fn is_enabled() -> bool {
    crate::settings::read().telemetry_enabled
}

/// Whether a person (or a CLI flag/env var standing in for one) has ever
/// actually answered the consent question — by any of the three front
/// ends. Until this is `true`, every front end keeps asking at startup (see
/// `apply_startup_consent`/`prompt_consent_interactively`); once it is, none
/// of them ever ask again, regardless of which one originally got the
/// answer — the decision lives in `crate::settings`, shared by all three.
pub fn is_decided() -> bool {
    crate::settings::read().telemetry_decided
}

/// Records an explicit consent decision — from a person answering a front
/// end's own prompt/dialog, a `--telemetry on|off` flag, an
/// `ETCHER_TELEMETRY_CONSENT` env var, or the `etcher telemetry on/off`
/// command/GUI Settings toggle flipping an already-made decision — and
/// persists it so nothing ever asks again. Re-primes [`ENABLED`]
/// immediately, so turning it off takes effect for the very next event,
/// including a panic, not just after a restart.
pub fn decide(enabled: bool) {
    crate::settings::write(|s| {
        s.telemetry_enabled = enabled;
        s.telemetry_decided = true;
    });
    ENABLED.store(enabled_now(), Ordering::Relaxed);
}

/// Alias for [`decide`], kept for callers (the GUI's Settings toggle,
/// `etcher telemetry on/off`) that are flipping an already-decided setting
/// rather than answering the first-run question — the two are the same
/// operation (a fresh explicit choice still counts as "decided"), so there
/// is deliberately only one underlying implementation.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn set_enabled(enabled: bool) {
    decide(enabled);
}

/// `ETCHER_TELEMETRY_CONSENT` (`on`/`off`, `1`/`0`, `true`/`false`,
/// case-insensitive) — a non-interactive way to answer the consent
/// question once and for all (CI, a scripted install, an agent harness),
/// parallel to the `--telemetry on|off` CLI flag. Distinct from
/// `DO_NOT_TRACK`/`ETCHER_TELEMETRY` ([`env_override_off`]), which only
/// ever force telemetry off for one run without recording any decision.
fn env_consent() -> Option<bool> {
    match std::env::var("ETCHER_TELEMETRY_CONSENT")
        .ok()?
        .to_ascii_lowercase()
        .as_str()
    {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

/// Settles the consent decision at startup without any interaction, if
/// something already answers it unambiguously — called once, before any
/// front end runs, from `main`. Checked in this order: an already-made
/// decision (nothing to do), the `--telemetry` CLI flag, the
/// `ETCHER_TELEMETRY_CONSENT` env var, then `--json` — a script/agent can't
/// answer a prompt, and "nothing ever prompts" under `--json` is this
/// module's own promise (see the module doc), so an undecided `--json` run
/// acts as accepted *for this run only* ([`accept_for_this_session`]), not
/// as a real, persisted decision: the next invocation, `--json` or not, is
/// still undecided and still gets asked, same as if this run had never
/// happened. If none of those apply, this does nothing: the caller (a CLI
/// command, the TUI, the GUI) is responsible for actually asking, if it
/// can.
pub fn apply_startup_consent(cli_flag: Option<bool>, json: bool) {
    if is_decided() {
        return;
    }
    if let Some(enabled) = cli_flag {
        decide(enabled);
    } else if let Some(enabled) = env_consent() {
        decide(enabled);
    } else if json {
        accept_for_this_session();
    }
}

/// Acts as accepted for the rest of this process only — see
/// `apply_startup_consent`'s doc for the one caller (`--json`, undecided)
/// and why this is deliberately not [`decide`]: nothing here touches
/// `crate::settings`, so no other process, and not even a later invocation
/// in the same shell, ever sees this as a real decision.
fn accept_for_this_session() {
    SESSION_ACCEPTED.store(true, Ordering::Relaxed);
    ENABLED.store(enabled_now(), Ordering::Relaxed);
}

/// Blocks on stdin, asking the consent question until a clear yes/no is
/// given, then calls [`decide`] — shared by the CLI and the TUI (both read
/// a real terminal's stdin/stdout directly, the TUI before it ever enters
/// ratatui's raw mode); the GUI shows its own modal instead (see
/// `gui::render_telemetry_consent`), since it may have no console at all.
/// Callers must already know stdin is an actual terminal (an agent/script
/// never reaches this — see `apply_startup_consent`'s `--json` handling and
/// each caller's own `is_terminal()` check); if stdin still turns out to be
/// closed/empty (`read_line` returning `Ok(0)`, i.e. EOF), this returns
/// without deciding anything rather than loop or guess, so a later
/// genuinely interactive run can still ask.
pub fn prompt_consent_interactively() {
    use std::io::Write as _;
    loop {
        eprint!("Enable crash and anonymous usage reporting to balena.io? [y/N] ");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
            return;
        }
        match line.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return decide(true),
            "n" | "no" | "" => return decide(false),
            _ => continue,
        }
    }
}

/// A coarse usage event — see the module doc for exactly what rides along
/// with one. Deliberately not a free-form string: every variant here is
/// everything that will ever be sent for it.
#[derive(Debug, Clone)]
pub enum Event {
    /// Sent once per process, from whichever front end actually started.
    AppStarted {
        frontend: Frontend,
    },
    FlashFinished {
        outcome: Outcome,
        source: Source,
        targets: u32,
        verify: bool,
    },
    CloneFinished {
        outcome: Outcome,
    },
    UsbbootBoot {
        outcome: Outcome,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum Frontend {
    Cli,
    Tui,
    Gui,
}

#[derive(Debug, Clone, Copy)]
pub enum Source {
    File,
    Url,
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Success,
    Cancelled,
    /// An `ErrorCode`'s own `Debug` name (e.g. `"Unreachable"`) — never the
    /// human `EtcherError::message` that goes with it; see the module doc.
    /// Build one with `format!("{:?}", error.code)`, never the error's own
    /// `Display`/message.
    Failed(String),
}

/// How many `record()` sends are still in flight — paired with
/// [`PENDING_CVAR`] so [`flush`] can wait for them (bounded) instead of a
/// short-lived CLI process exiting before any of them get a chance to
/// complete; see `flush`'s own doc for why this exists.
static PENDING_COUNT: Mutex<usize> = Mutex::new(0);
static PENDING_CVAR: Condvar = Condvar::new();

/// Sends `event`, if telemetry actually ends up enabled (checked fresh —
/// not the cached flag the panic hook uses, so a setting flipped moments
/// ago is honored right away), to the Amplitude proxy (see `amplitude`'s
/// module doc — usage counts never go to Sentry). Never blocks the caller:
/// the POST itself runs on its own short-lived thread with a short timeout,
/// and any failure (no network, DNS, a non-2xx response, a rate limit) is
/// silently dropped — telemetry must never be the reason a flash looks
/// slow, or a script's exit hangs. Call [`flush`] before the process exits,
/// or most of these are lost: a CLI invocation like `etcher flash` routinely
/// returns from `main` before a background thread even gets scheduled.
pub fn record(event: Event) {
    if !enabled_now() || !amplitude::configured() {
        return;
    }
    let built = amplitude::build_event(event);
    *PENDING_COUNT.lock().unwrap() += 1;
    std::thread::spawn(move || {
        let _ = amplitude::send(built);
        *PENDING_COUNT.lock().unwrap() -= 1;
        PENDING_CVAR.notify_all();
    });
}

/// Waits (up to `timeout`) for every [`record`] call so far to either finish
/// sending or time out on its own — called once, right before `main`
/// returns. Without this, a usage event from a short-lived command (the
/// overwhelming majority of real usage: `etcher flash`, `etcher clone`) is
/// usually lost, because nothing otherwise keeps the process alive long
/// enough for its background thread to get scheduled before exit.
pub fn flush(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    let mut count = PENDING_COUNT.lock().unwrap();
    while *count > 0 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let (guard, result) = PENDING_CVAR.wait_timeout(count, remaining).unwrap();
        count = guard;
        if result.timed_out() {
            break;
        }
    }
}

/// Called only from the panic hook (see `panic_hook`'s own doc for why this
/// sends synchronously instead of going through [`record`]) — Sentry, not
/// Amplitude: crash reports stay on the original destination (see the
/// module doc).
fn report_panic(message: &str, location: &str) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let Some(dsn) = dsn() else { return };
    let envelope = client::build_panic_envelope(&scrub_paths(message), &scrub_paths(location));
    let _ = client::send(dsn, &envelope);
}

/// Replaces every whitespace- or quote-delimited token in `s` that contains
/// a `/` or `\` with `[PATH]` — deliberately blanket rather than trying to
/// special-case home directories (`/Users/<name>`, `/home/<name>`,
/// `C:\Users\<name>`): those markers alone miss removable-media paths like
/// `/media/<name>/...`/`/run/media/<name>/...`, and even when a marker
/// does match, everything *after* the username segment (e.g. a real file
/// name embedded in an `EtcherError`'s own `Debug` output, which some
/// `.expect()`/panic call sites in this workspace could surface) used to
/// leak right through. A token is any maximal run of non-whitespace,
/// non-quote characters, so a path keeps its surrounding punctuation
/// (`"`, `:`, trailing `,`) intact and only the token itself is replaced.
fn scrub_paths(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    let is_boundary = |c: char| c.is_whitespace() || c == '"' || c == '\'';
    while let Some(&(start, c)) = chars.peek() {
        if is_boundary(c) {
            out.push(c);
            chars.next();
            continue;
        }
        let mut end = start;
        let mut contains_path_sep = false;
        while let Some(&(idx, c)) = chars.peek() {
            if is_boundary(c) {
                break;
            }
            if c == '/' || c == '\\' {
                contains_path_sep = true;
            }
            end = idx + c.len_utf8();
            chars.next();
        }
        if contains_path_sep {
            out.push_str("[PATH]");
        } else {
            out.push_str(&s[start..end]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubs_unix_paths_entirely_not_just_the_username() {
        let scrubbed = scrub_paths(
            "EtcherError { code: Io, message: \"opening /Users/alice/Medical/x.img\" }",
        );
        assert!(!scrubbed.contains("alice"), "{scrubbed}");
        assert!(!scrubbed.contains("Medical"), "{scrubbed}");
        assert!(!scrubbed.contains("x.img"), "{scrubbed}");
        assert!(scrubbed.contains("[PATH]"), "{scrubbed}");
    }

    #[test]
    fn scrubs_windows_paths_both_separator_styles() {
        for path in [
            r"C:\Users\bob\AppData\Local\etcher.log",
            "C:/Users/bob/AppData/Local/etcher.log",
        ] {
            let scrubbed = scrub_paths(path);
            assert!(!scrubbed.contains("bob"), "{scrubbed}");
            assert!(scrubbed.contains("[PATH]"), "{scrubbed}");
        }
    }

    #[test]
    fn scrubs_linux_removable_media_paths() {
        let scrubbed = scrub_paths("starting authopen: /media/carol/SDCARD/boot.img not permitted");
        assert!(!scrubbed.contains("carol"), "{scrubbed}");
        assert!(!scrubbed.contains("SDCARD"), "{scrubbed}");
        assert!(!scrubbed.contains("boot.img"), "{scrubbed}");

        let scrubbed = scrub_paths("/run/media/carol/SDCARD/boot.img");
        assert!(!scrubbed.contains("carol"), "{scrubbed}");
    }

    #[test]
    fn scrubs_a_url_with_a_token_query_parameter() {
        let scrubbed = scrub_paths("GET https://example.com/flash?token=secret-abc123 timed out");
        assert!(!scrubbed.contains("token"), "{scrubbed}");
        assert!(!scrubbed.contains("secret-abc123"), "{scrubbed}");
        assert!(scrubbed.contains("[PATH]"), "{scrubbed}");
    }

    #[test]
    fn leaves_plain_text_without_a_path_alone() {
        assert_eq!(
            scrub_paths("plain message, no path"),
            "plain message, no path"
        );
    }

    #[test]
    fn scrubs_every_occurrence_not_just_the_first() {
        let scrubbed = scrub_paths("/Users/alice/a and also /Users/alice/b");
        assert!(!scrubbed.contains("alice"), "{scrubbed}");
        assert_eq!(scrubbed.matches("[PATH]").count(), 2);
    }

    #[test]
    fn preserves_surrounding_punctuation_around_a_scrubbed_token() {
        let scrubbed = scrub_paths("path: \"/Users/alice/x.img\", retrying");
        assert_eq!(scrubbed, "path: \"[PATH]\", retrying");
    }
}
