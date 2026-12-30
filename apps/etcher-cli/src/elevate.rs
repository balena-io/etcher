//! Starting `etcher helper` for a flash, elevated: `sudo` in a terminal on
//! Linux ([`spawn`], for the terminal UI) or a graphical prompt with no
//! terminal at all (`pkexec` on Linux, the UAC dialog on Windows —
//! [`spawn_graphical`], for the GUI); the UAC prompt itself (`spawn`'s
//! Windows branch) is already graphical and terminal-free, so both front
//! ends share it unchanged. When Etcher already runs as root or
//! Administrator, the helper is started directly — and on macOS it always
//! is: the helper gets authorization for the one target device from
//! `authopen` (`etcher_drives::macos::open_device`) when it opens it, with
//! its own GUI prompt, so it never needs this process to be elevated first.
//!
//! Linux has no brokered-fd alternative to `authopen` (UDisks2's
//! `OpenDevice` was considered and decided against — its own polkit actions
//! default to `auth_admin_keep`, so it still needs an admin password, just
//! via a different dialog; see `docs/architecture.md`), so both `spawn` and
//! `spawn_graphical` fall back to classic privilege escalation there: a
//! `sudo`/`pkexec`-elevated helper process, same as Windows' UAC.
//!
//! Built whenever the terminal UI or the GUI is (`any(feature = "tui",
//! feature = "gui")`), since both drive an elevated helper this way.
#![cfg_attr(not(any(feature = "tui", feature = "gui")), allow(dead_code))]

use std::path::Path;
use std::time::{Duration, Instant};

use etcher_core::{ErrorCode, EtcherError, Result};

/// A helper started in the background must connect within this time.
const DETACHED_START: Duration = Duration::from_secs(30);

/// The elevated helper process.
#[derive(Debug)]
pub enum Elevated {
    Process(std::process::Child),
    /// Forked away from `sudo`/`pkexec` (`helper --detach`): we only know
    /// when it started. Unused on Windows always, and on non-Linux Unix
    /// unless `tui` is enabled (only `sudo_spawn`/`pkexec_spawn` construct
    /// it, and `pkexec_spawn` is Linux-only) — simplest to just allow it
    /// unconditionally rather than track every combination precisely.
    #[allow(dead_code)]
    Detached {
        started: Instant,
    },
    #[cfg(windows)]
    Windows(std::os::windows::io::OwnedHandle),
}

impl Elevated {
    /// False once the helper has exited (or, detached, has had its chance
    /// to connect).
    pub fn is_running(&mut self) -> bool {
        match self {
            Elevated::Process(child) => matches!(child.try_wait(), Ok(None)),
            Elevated::Detached { started } => started.elapsed() < DETACHED_START,
            #[cfg(windows)]
            Elevated::Windows(handle) => {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
                use windows_sys::Win32::System::Threading::WaitForSingleObject;
                // SAFETY: valid process handle.
                unsafe { WaitForSingleObject(handle.as_raw_handle() as _, 0) == WAIT_TIMEOUT }
            }
        }
    }

    /// Reaps the process once it exits.
    pub fn wait(self) {
        if let Elevated::Process(mut child) = self {
            let _ = child.wait();
        }
    }
}

/// Whether starting the helper needs a terminal (for `sudo`'s password
/// prompt) — true only for [`spawn`], the terminal UI's path. [`spawn_graphical`]
/// never needs one: `pkexec` and the UAC dialog are both their own windows.
/// False on macOS either way: `authopen`'s prompt is its own GUI dialog, not
/// a terminal one, so the terminal UI doesn't even call `spawn` through a
/// terminal there.
#[cfg_attr(not(feature = "tui"), allow(dead_code))]
pub fn needs_terminal() -> bool {
    cfg!(unix) && !cfg!(target_os = "macos") && !etcher_drives::is_elevated()
}

/// Starts `program` with `args` as root/Administrator, for a caller with a
/// terminal (the terminal UI): `sudo` in the current terminal on Linux
/// (the caller must have released it first, see [`needs_terminal`]), the
/// UAC dialog on Windows, unprivileged directly on macOS.
#[cfg_attr(not(feature = "tui"), allow(dead_code))]
// Unused on Windows: `runas_spawn` (the Windows branch below) has no use
// for it — the UAC dialog has its own fixed copy, not a per-call reason.
#[cfg_attr(windows, allow(unused_variables))]
pub fn spawn(program: &Path, args: &[String], purpose: &str) -> Result<Elevated> {
    if etcher_drives::is_elevated() || cfg!(target_os = "macos") {
        return spawn_directly(program, args);
    }
    #[cfg(unix)]
    return sudo_spawn(program, args, purpose);
    #[cfg(windows)]
    return runas_spawn(program, args);
}

/// Like [`spawn`], but for a caller with no terminal at all (the GUI): a
/// graphical prompt instead of a terminal one — `pkexec` on Linux, the same
/// UAC dialog on Windows, unprivileged directly on macOS. Blocks until the
/// prompt is answered (or, on Linux, until `pkexec` itself returns — see
/// [`pkexec_spawn`]'s doc comment on what that return actually means), so
/// callers must run this off their UI thread.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn spawn_graphical(program: &Path, args: &[String]) -> Result<Elevated> {
    if etcher_drives::is_elevated() || cfg!(target_os = "macos") {
        return spawn_directly(program, args);
    }
    #[cfg(target_os = "linux")]
    return pkexec_spawn(program, args);
    #[cfg(windows)]
    return runas_spawn(program, args);
    #[cfg(all(unix, not(target_os = "linux")))]
    return Err(EtcherError::new(
        ErrorCode::Precondition,
        "no graphical privilege escalation on this platform; run etcher from a terminal instead",
    ));
}

fn spawn_directly(program: &Path, args: &[String]) -> Result<Elevated> {
    std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(Elevated::Process)
        .map_err(|e| EtcherError::io("starting the helper", e))
}

#[cfg(unix)]
#[cfg_attr(not(feature = "tui"), allow(dead_code))]
fn sudo_spawn(program: &Path, args: &[String], purpose: &str) -> Result<Elevated> {
    println!("\nEtcher needs administrator rights {purpose}.\n");
    // `--detach` makes the helper fork and return to sudo at once, so this
    // returns as soon as the password is accepted.
    use std::os::unix::process::CommandExt;

    let mut command = std::process::Command::new("sudo");
    command.arg("--").arg(program).args(args).arg("--detach");
    // Ctrl-C at the password prompt must stop sudo, not the UI waiting for
    // it: ignore SIGINT here, and restore the default in sudo.
    // SAFETY: `signal` is async-signal-safe, as `pre_exec` requires.
    unsafe {
        command.pre_exec(|| {
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            Ok(())
        });
    }
    // SAFETY: plain libc call; the previous handler is put back below.
    let previous = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    let status = command.status();
    // SAFETY: as above.
    unsafe { libc::signal(libc::SIGINT, previous) };
    let status = status.map_err(|e| {
        EtcherError::io(
            "running sudo (or run Etcher as root to flash without it)",
            e,
        )
    })?;
    if status.success() {
        Ok(Elevated::Detached {
            started: Instant::now(),
        })
    } else {
        Err(EtcherError::new(
            ErrorCode::Cancelled,
            "administrator rights were not granted",
        ))
    }
}

/// Runs `program` through `pkexec` (PolicyKit's graphical "run this as
/// root" tool — no polkit-broker scoping, just a blunt admin-password
/// dialog, the same tool `sudo` is, just GUI-native). `pkexec` execs
/// `program` and blocks until it exits, exactly like `sudo` without `-b`:
/// `--detach` (same flag the `sudo` path uses) makes the helper fork and
/// return to `pkexec` at once, so this returns as soon as authorization is
/// granted, not when the flash finishes.
///
/// Exit codes, per `pkexec(1)`: 126 means the authentication dialog was
/// dismissed or failed; 127 means the user isn't authorized, *or* no polkit
/// authentication agent is running to show the dialog at all (common
/// outside a full desktop session — a bare window manager, say); the two
/// aren't distinguished by `pkexec` itself.
///
/// No `--` before `program`: `pkexec`'s own documented grammar is `pkexec
/// [options] PROGRAM [ARGUMENTS...]`, and `program` is always an absolute
/// path (so it never starts with `-` and can't be mistaken for an option),
/// which is exactly what that grammar already handles correctly on its own
/// — unlike `sudo`/`env`, `pkexec(1)` doesn't document `--` as a recognized
/// separator at all, so adding one on a guess risked `pkexec` trying to
/// execute a program literally named `--` instead. Checked against the
/// documented syntax, not a real `pkexec`; verify this holds on a real run
/// before trusting it further.
///
/// `pkexec` also runs `program` in a minimal environment (no inherited env
/// vars beyond a small allow-list) — anything the helper needs has to be on
/// its command line, which it already is here.
#[cfg(target_os = "linux")]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn pkexec_spawn(program: &Path, args: &[String]) -> Result<Elevated> {
    let mut command = std::process::Command::new("pkexec");
    command.arg(program).args(args).arg("--detach");
    let status = command.status().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            EtcherError::new(
                ErrorCode::Precondition,
                "pkexec not found; install polkit, or run `sudo etcher flash ...` from a terminal instead",
            )
        } else {
            EtcherError::io("running pkexec", e)
        }
    })?;
    match status.code() {
        Some(0) => Ok(Elevated::Detached {
            started: Instant::now(),
        }),
        Some(126) => Err(EtcherError::new(
            ErrorCode::Cancelled,
            "administrator rights were not granted",
        )),
        Some(127) => Err(EtcherError::new(
            ErrorCode::Precondition,
            "not authorized, or no polkit authentication agent is running to show the prompt \
             (install one, e.g. policykit-1-gnome, or run `sudo etcher flash ...` from a terminal instead)",
        )),
        _ => Err(EtcherError::new(
            ErrorCode::Io,
            format!("pkexec exited with {status}"),
        )),
    }
}

/// Runs `program` with `args` through the UAC prompt and blocks until it
/// exits, returning its exit code — unlike [`runas_spawn`], which returns
/// as soon as the process starts. For one-shot elevated jobs (the usbboot
/// driver install) whose outcome the caller needs before it can go on.
/// The elevated process has no console shared with this one, so anything
/// richer than an exit code has to come back some other way (a result
/// file, see `install-usbboot-driver --result-file`). Already elevated:
/// runs it directly, still waiting for it.
#[cfg(all(windows, feature = "usbboot"))]
pub fn run_elevated_and_wait(program: &Path, args: &[String]) -> Result<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };

    if etcher_drives::is_elevated() {
        let status = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| EtcherError::io(format!("running {}", program.display()), e))?;
        return Ok(status.code().unwrap_or(1) as u32);
    }
    let Elevated::Windows(handle) = runas_spawn(program, args)? else {
        unreachable!("runas_spawn only returns Elevated::Windows");
    };
    let raw = handle.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
    // SAFETY: `raw` is a valid process handle owned by `handle`, which
    // outlives both calls.
    if unsafe { WaitForSingleObject(raw, INFINITE) } != WAIT_OBJECT_0 {
        return Err(EtcherError::io(
            "waiting for the elevated process",
            std::io::Error::last_os_error(),
        ));
    }
    let mut code = 0u32;
    // SAFETY: as above; `code` is a valid out-pointer.
    if unsafe { GetExitCodeProcess(raw, &mut code) } == 0 {
        return Err(EtcherError::io(
            "reading the elevated process's exit code",
            std::io::Error::last_os_error(),
        ));
    }
    Ok(code)
}

/// Quotes `arg` for Windows's `CommandLineToArgvW`-style argv parsing
/// (which the elevated child, like every ordinary Windows process, uses to
/// split `lpParameters` back into arguments): wraps it in quotes if it
/// contains a space, tab or `"`, doubling each backslash that immediately
/// precedes a quote (or ends the argument) and escaping every literal `"`
/// as `\"`. The same algorithm `std::process::Command` uses internally on
/// Windows — reimplemented here only because `ShellExecuteExW` takes one
/// pre-built `lpParameters` string, not a real argv `Command` could quote
/// for us itself.
#[cfg(windows)]
fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains(['"', ' ', '\t']) {
        return arg.to_string();
    }
    let mut quoted = String::from("\"");
    let mut chars = arg.chars().peekable();
    loop {
        let mut backslashes = 0;
        while chars.peek() == Some(&'\\') {
            chars.next();
            backslashes += 1;
        }
        match chars.next() {
            Some('"') => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                quoted.push('"');
            }
            Some(c) => {
                quoted.extend(std::iter::repeat_n('\\', backslashes));
                quoted.push(c);
            }
            None => {
                quoted.extend(std::iter::repeat_n('\\', backslashes * 2));
                break;
            }
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(windows)]
fn runas_spawn(program: &Path, args: &[String]) -> Result<Elevated> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    let verb = wide("runas");
    let file = wide(&program.to_string_lossy());
    // Arguments are an address and temp-file paths: quoted for spaces, and
    // properly escaped for an embedded quote — not just wrapped in one.
    // `lpParameters` is a single string the elevated child's own argv
    // parser splits back up (unlike `sudo_spawn`/`pkexec_spawn`, which pass
    // real argv via `std::process::Command::arg`, no string-building at
    // all); a value containing a literal `"` with no escaping closes the
    // quoted field early and lets the rest of that value be parsed as
    // extra, attacker-chosen arguments (e.g. a crafted TEMP/TMP directory
    // redirecting what the elevated helper connects to/authenticates
    // against). `quote_arg` follows the same escaping rule
    // `std::process::Command` itself uses on Windows.
    let params = wide(
        &args
            .iter()
            .map(|a| quote_arg(a))
            .collect::<Vec<_>>()
            .join(" "),
    );
    // SAFETY: zero is a valid initial value for this plain struct.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = SW_HIDE;
    // SAFETY: all pointers outlive the call. Blocks until the user answers UAC.
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let err = std::io::Error::last_os_error();
        // ERROR_CANCELLED: the user said no.
        return Err(if err.raw_os_error() == Some(1223) {
            EtcherError::new(
                ErrorCode::Cancelled,
                "administrator rights were not granted",
            )
        } else {
            EtcherError::io("asking for administrator rights", err)
        });
    }
    // SAFETY: SEE_MASK_NOCLOSEPROCESS gives us ownership of the process handle.
    Ok(Elevated::Windows(unsafe {
        std::os::windows::io::OwnedHandle::from_raw_handle(info.hProcess as _)
    }))
}

// The whole module, not just its test fns, is Linux-only: on other
// platforms there would be nothing left inside it but an unused `use`.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// All three `pkexec` exit-code-mapping cases in one test, not three:
    /// `PATH` is process-global, so mutating it from several tests running
    /// in parallel (cargo's default) would race. This is the one part of
    /// the Linux graphical path that's plain process-spawning logic,
    /// portable enough to test anywhere (`pkexec_spawn` itself is
    /// `cfg(target_os = "linux")`-gated, so this test only compiles there
    /// too; the real `pkexec` dialog and authorization behavior still need
    /// a real Linux desktop to verify).
    #[test]
    fn pkexec_exit_codes_are_mapped_clearly() {
        let original_path = std::env::var_os("PATH");
        let fake_pkexec = |exit_code: i32| -> tempfile::TempDir {
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join("pkexec");
            std::fs::write(&script, format!("#!/bin/sh\nexit {exit_code}\n")).unwrap();
            std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
            dir
        };
        // SAFETY: restored at the end of this single test; no other test in
        // this binary spawns `pkexec` or otherwise depends on `PATH`.
        let set_path = |dir: &std::path::Path| unsafe {
            std::env::set_var(
                "PATH",
                format!(
                    "{}:{}",
                    dir.display(),
                    original_path
                        .as_deref()
                        .unwrap_or_default()
                        .to_string_lossy()
                ),
            );
        };

        let dismissed = fake_pkexec(126);
        set_path(dismissed.path());
        let err = pkexec_spawn(Path::new("/bin/true"), &[]).unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);

        let unauthorized = fake_pkexec(127);
        set_path(unauthorized.path());
        let err = pkexec_spawn(Path::new("/bin/true"), &[]).unwrap_err();
        assert_eq!(err.code, ErrorCode::Precondition);
        assert!(err.message.contains("polkit"));

        let empty = tempfile::tempdir().unwrap();
        set_path(empty.path()); // `pkexec` cannot be found at all.
        let err = pkexec_spawn(Path::new("/bin/true"), &[]).unwrap_err();
        assert_eq!(err.code, ErrorCode::Precondition);
        assert!(err.message.contains("sudo"));

        // SAFETY: as above.
        unsafe {
            match original_path {
                Some(p) => std::env::set_var("PATH", p),
                None => std::env::remove_var("PATH"),
            }
        }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    /// Splits a Windows command line the same way `CommandLineToArgvW`
    /// (and every ordinary Windows process's own argv parsing) does, so
    /// these tests can check that `quote_arg` round-trips instead of just
    /// eyeballing its output.
    fn split_argv(cmdline: &str) -> Vec<String> {
        let mut args = Vec::new();
        let mut cur = String::new();
        // Whether the current argument has actually been entered yet — not
        // just whether `cur` is non-empty, since a quoted empty argument
        // (`""`) is a real, present argument with no characters in it.
        // Tracking only `cur.is_empty()` would silently drop it instead.
        let mut in_arg = false;
        let mut chars = cmdline.chars().peekable();
        let mut in_quotes = false;
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    in_arg = true;
                    let mut n = 1;
                    while chars.peek() == Some(&'\\') {
                        chars.next();
                        n += 1;
                    }
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        cur.push_str(&"\\".repeat(n / 2));
                        if n % 2 == 1 {
                            cur.push('"');
                        } else {
                            in_quotes = !in_quotes;
                        }
                    } else {
                        cur.push_str(&"\\".repeat(n));
                    }
                }
                '"' => {
                    in_arg = true;
                    in_quotes = !in_quotes;
                }
                ' ' | '\t' if !in_quotes => {
                    if in_arg {
                        args.push(std::mem::take(&mut cur));
                        in_arg = false;
                    }
                }
                c => {
                    in_arg = true;
                    cur.push(c);
                }
            }
        }
        if in_arg {
            args.push(cur);
        }
        args
    }

    fn round_trips(arg: &str) {
        let joined = format!("prog {}", quote_arg(arg));
        assert_eq!(
            split_argv(&joined),
            vec!["prog".to_string(), arg.to_string()]
        );
    }

    #[test]
    fn plain_and_spaced_args_round_trip() {
        round_trips("plain");
        round_trips("has space");
        round_trips("");
    }

    #[test]
    fn a_quote_inside_an_argument_does_not_break_out_into_a_new_argument() {
        // Before this fix, an unescaped `"` here closed the quoted field
        // early: everything after it would have been parsed as additional,
        // attacker-chosen arguments by the elevated child, rather than
        // staying part of this one value.
        round_trips("C:\\temp\\path with space\\and\"quote");
        round_trips("\"");
        round_trips("a\" --evil-arg");
    }

    #[test]
    fn backslashes_before_a_quote_are_doubled() {
        round_trips("trailing\\");
        round_trips("a\\\\b");
        round_trips("ends in backslash\\");
    }
}
