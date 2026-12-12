//! Starting `etcher helper` for a flash: `sudo` in this terminal on Linux
//! (the terminal UI steps aside while sudo asks for the password), the UAC
//! prompt on Windows. When Etcher already runs as root or Administrator, the
//! helper is started directly — and on macOS it always is: the helper gets
//! authorization for the one target device from `authopen`
//! (`etcher_drives::macos::open_device`) when it opens it, with its own GUI
//! prompt, so it never needs this process to be elevated first.

use std::path::Path;
use std::time::{Duration, Instant};

use etcher_core::{EtcherError, ErrorCode, Result};

/// A helper started in the background must connect within this time.
const DETACHED_START: Duration = Duration::from_secs(30);

/// The elevated helper process.
pub enum Elevated {
    Process(std::process::Child),
    /// Forked away from `sudo` (`helper --detach`): we only know when it started.
    #[cfg_attr(windows, allow(dead_code))]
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

/// Whether starting the helper needs the terminal (for sudo's password
/// prompt). False on macOS: `authopen`'s prompt is its own GUI dialog, not
/// a terminal one.
pub fn needs_terminal() -> bool {
    cfg!(unix) && !cfg!(target_os = "macos") && !etcher_drives::is_elevated()
}

/// Starts `program` with `args` as root/Administrator. When
/// [`needs_terminal`] is true the caller must have handed the terminal back
/// to the shell first: sudo asks for the password there.
pub fn spawn(program: &Path, args: &[String], purpose: &str) -> Result<Elevated> {
    if etcher_drives::is_elevated() || cfg!(target_os = "macos") {
        return std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(Elevated::Process)
            .map_err(|e| EtcherError::io("starting the helper", e));
    }
    platform_spawn(program, args, purpose)
}

#[cfg(unix)]
fn platform_spawn(program: &Path, args: &[String], purpose: &str) -> Result<Elevated> {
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

#[cfg(windows)]
fn platform_spawn(program: &Path, args: &[String], _purpose: &str) -> Result<Elevated> {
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
    // Arguments are an address and temp-file paths: quote them for spaces.
    let params = wide(
        &args
            .iter()
            .map(|a| format!("\"{a}\""))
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
