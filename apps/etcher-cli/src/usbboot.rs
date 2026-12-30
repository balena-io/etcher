//! Raspberry Pi usbboot, wired into the CLI.
//!
//! A `--to`/`--from` destination spelled `usbboot:<port-key>` (the
//! `port_key` from `etcher usbboot --to` or `drives list`'s
//! `awaiting_usbboot` entries) means "this is a bare Compute Module, boot
//! it into mass-storage mode first". [`boot_and_resolve`] does that and
//! reports back the real drive path it becomes, for the caller to treat
//! exactly like any other `--to` device from there on.
//!
//! **Drive correlation is a timing heuristic, not USB-port matching.**
//! The original plan was to correlate the booted device's physical USB
//! port against each platform's own port info for a newly-appeared
//! drive (IOKit location id, sysfs path, Windows location paths) — exact,
//! but needing new per-platform plumbing in `etcher-drives` that can't be
//! verified without real hardware on every platform in this sandbox, for
//! code whose whole job is picking the right drive to overwrite. Instead:
//! snapshot `etcher_drives::list()` before booting, then after boot
//! finishes, require *exactly one* new drive to appear within a timeout.
//! Zero or more than one is refused rather than guessed. This is weaker
//! than port matching if another USB storage device is plugged in at the
//! same moment; tighten it to real port matching if that is a real
//! problem in practice.
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use etcher_core::{
    CancelToken, ErrorCode, EtcherError, Event, EventSink, Result, Stage, StageState,
};
use schemars::JsonSchema;
use serde::Serialize;

pub use etcher_usbboot::Soc;

/// Generous enough to cover macOS's "Allow accessory to connect" prompt
/// (Ventura+): the mass-storage reattach is another new USB identity, so
/// it can trigger a second such prompt, same as the second-stage reattach
/// `etcher_usbboot::boot` waits through.
const DRIVE_APPEAR_TIMEOUT: Duration = Duration::from_secs(60);
const DRIVE_APPEAR_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Prefix a `--to`/`--from` argument uses to name a bare Compute Module by
/// its usbboot port key, rather than an existing drive or file path.
const PREFIX: &str = "usbboot:";

/// Parses a `--to`/`--from` argument as a usbboot target, if it has the
/// `usbboot:` prefix.
pub fn parse_target(arg: &str) -> Option<&str> {
    arg.strip_prefix(PREFIX)
}

/// Formats `port_key` as the `--to`/`--from` spelling [`parse_target`]
/// accepts, for `drives list`/`usbboot --to` to print.
pub fn target_id(port_key: &str) -> String {
    format!("{PREFIX}{port_key}")
}

/// Detected, but this crate has no boot profile for it yet (see
/// [`etcher_usbboot::Soc::profile`]) — `drives list` reports it as a
/// distinct state so a script doesn't confuse "exists, but can't be
/// booted" with "doesn't exist".
pub fn is_supported(soc: Soc) -> bool {
    soc.profile().is_some()
}

/// One bare Compute Module `drives list` found, alongside ordinary
/// drives — not a drive yet, so not an [`etcher_drives::AssessedDrive`].
#[derive(Clone, Debug, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsbbootEntry {
    /// Ready to pass as a `--to`/`--from` argument, or to `usbboot --to`.
    pub id: String,
    /// Debug-formatted `etcher_usbboot::Soc` (e.g. `"Bcm2711"`) — not a
    /// stable enum across versions yet, but better than nothing for a
    /// human or a script deciding whether to bother.
    pub soc: String,
    pub supported: bool,
}

/// Lists Compute Modules currently waiting in USB boot ROM mode, for
/// `drives list` to show alongside ordinary drives.
///
/// Never fails `drives list` itself: a core listing command shouldn't go
/// down because USB enumeration doesn't work in this environment (no
/// `/sys/bus/usb`, no USB subsystem at all in some containers, …) — log a
/// warning and report no Compute Modules instead, same as upstream's own
/// (unlikely but real) failure modes for optional detection.
pub fn list_entries() -> Vec<UsbbootEntry> {
    match etcher_usbboot::scan() {
        Ok(devices) => devices
            .into_iter()
            .map(|d| UsbbootEntry {
                id: target_id(&d.port_key),
                soc: format!("{:?}", d.soc),
                supported: is_supported(d.soc),
            })
            .collect(),
        Err(err) => {
            tracing::warn!(
                "usbboot device scan failed, reporting none: {}",
                err.message
            );
            Vec::new()
        }
    }
}

fn find_device(port_key: &str) -> Result<etcher_usbboot::CmDevice> {
    etcher_usbboot::scan()?
        .into_iter()
        .find(|d| d.port_key == port_key)
        .ok_or_else(|| {
            EtcherError::new(
                ErrorCode::InvalidDestination,
                format!("no Raspberry Pi device detected at usbboot port {port_key}"),
            )
        })
}

/// What `install-usbboot-driver --result-file` writes, for
/// [`install_driver_elevated`] to read back.
#[cfg(windows)]
#[derive(Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallResult {
    Ok(crate::InstallUsbbootDriverOutput),
    Err(EtcherError),
}

#[cfg(windows)]
impl From<&Result<crate::InstallUsbbootDriverOutput>> for InstallResult {
    fn from(result: &Result<crate::InstallUsbbootDriverOutput>) -> Self {
        match result {
            Ok(output) => InstallResult::Ok(crate::InstallUsbbootDriverOutput {
                reboot_needed: output.reboot_needed,
            }),
            Err(err) => InstallResult::Err(err.clone()),
        }
    }
}

/// Relaunches this executable elevated as `install-usbboot-driver`, waits
/// for it, and turns its result file into this process's own result. A
/// reboot Windows asks for is an error here: booting can't go on until it
/// happens.
#[cfg(windows)]
fn install_driver_elevated() -> Result<()> {
    let exe =
        std::env::current_exe().map_err(|e| EtcherError::io("finding the etcher executable", e))?;
    let result_file = std::env::temp_dir().join(format!(
        "etcher-usbboot-install-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let args = vec![
        "install-usbboot-driver".to_string(),
        "--result-file".to_string(),
        result_file.display().to_string(),
    ];
    let code = crate::elevate::run_elevated_and_wait(&exe, &args)?;
    let text = std::fs::read_to_string(&result_file);
    let _ = std::fs::remove_file(&result_file);
    let result: Option<InstallResult> = text.ok().and_then(|t| serde_json::from_str(&t).ok());
    match result {
        Some(InstallResult::Ok(output)) if output.reboot_needed => Err(EtcherError::new(
            ErrorCode::Precondition,
            "the WinUSB driver was installed, but Windows needs a reboot before this \
             Raspberry Pi device can be booted",
        )),
        Some(InstallResult::Ok(_)) => Ok(()),
        Some(InstallResult::Err(err)) => Err(EtcherError::new(
            err.code,
            format!("installing the WinUSB driver: {}", err.message),
        )),
        None => Err(EtcherError::new(
            ErrorCode::Io,
            format!("installing the WinUSB driver failed (exit code {code}, no result reported)"),
        )),
    }
}

/// Installing the driver makes Windows re-enumerate the device (a new
/// enumeration at the same port, as `CmDevice::port_key` documents), so
/// the `CmDevice` found before the install is stale: wait for the one at
/// `port_key` to come back with the driver bound.
#[cfg(windows)]
fn wait_for_driver(port_key: &str, cancel: &CancelToken) -> Result<etcher_usbboot::CmDevice> {
    const TIMEOUT: Duration = Duration::from_secs(15);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        cancel.check()?;
        if let Some(device) = etcher_usbboot::scan()?
            .into_iter()
            .find(|d| d.port_key == port_key && !d.needs_driver())
        {
            return Ok(device);
        }
        if Instant::now() >= deadline {
            return Err(EtcherError::new(
                ErrorCode::Precondition,
                "the WinUSB driver was installed, but Windows has not bound it to this \
                 Raspberry Pi device; unplug and replug it, then try again",
            ));
        }
        sleep(DRIVE_APPEAR_POLL_INTERVAL);
    }
}

/// Boots the Compute Module at `port_key` into mass-storage mode and
/// returns the real drive path it becomes. `events`, if given, gets a
/// "Booting" [`Stage`] (its `bytes_done`/`bytes_total` double as the
/// underlying step count/last step, since usbboot's own progress is
/// step-counted, not byte-counted — see `etcher_usbboot::boot`'s doc).
///
/// `allow_driver_install`: on Windows, when no WinUSB driver is bound to
/// the device yet, whether to install one first — an elevated relaunch of
/// `etcher install-usbboot-driver`, so a UAC prompt. Pass `true` only for
/// an explicit user action (the `usbboot`/`flash`/`clone` commands, the
/// GUI's "Boot" link), never for anything that fires on its own (the GUI's
/// `--auto-boot-usbboot`), so that prompt never appears unasked. With
/// `false`, a missing driver is a clear [`ErrorCode::Precondition`] error
/// instead. Ignored elsewhere.
pub fn boot_and_resolve(
    port_key: &str,
    events: Option<&Arc<dyn EventSink>>,
    cancel: &CancelToken,
    allow_driver_install: bool,
) -> Result<PathBuf> {
    let before: HashSet<String> = etcher_drives::list()?
        .into_iter()
        .map(|d| d.device)
        .collect();

    let device = find_device(port_key)?;
    #[cfg(windows)]
    let device = if device.needs_driver() {
        if !allow_driver_install {
            return Err(EtcherError::new(
                ErrorCode::Precondition,
                "this Raspberry Pi device has no WinUSB driver yet; boot it explicitly \
                 (the \"Boot\" link, or `etcher usbboot --to ...`) to install one",
            ));
        }
        if !etcher_usbboot::bundled_driver_available() {
            return Err(EtcherError::new(
                ErrorCode::Unsupported,
                "this build has no signed usbboot driver package to install (a local \
                 development build, not a release)",
            ));
        }
        install_driver_elevated()?;
        wait_for_driver(port_key, cancel)?
    } else {
        device
    };
    #[cfg(not(windows))]
    let _ = allow_driver_install;

    let mut stage = Stage::new("usbboot", "Booting");
    stage.state = StageState::Active;
    if let Some(events) = events {
        events.emit(Event::StageChanged(stage.clone()));
    }

    etcher_usbboot::boot(&device, cancel, |state| {
        let Some(events) = events else { return };
        if let etcher_usbboot::BootState::ServingFiles { step, last_step } = state {
            stage.bytes_done = Some(step as u64);
            stage.bytes_total = Some(last_step as u64);
        }
        events.emit(Event::StageChanged(stage.clone()));
    })?;

    // Not `Done` yet: `boot()` finishing only means the file-serving phase
    // is over, not that the device has actually reattached as a drive —
    // that can take several more seconds (longer still for a CM5-style
    // board, if one were supported here). Keeping the stage `Active`
    // through the wait below avoids a `--json` consumer seeing `Done` and
    // treating the operation as finished several seconds before it is.
    let deadline = Instant::now() + DRIVE_APPEAR_TIMEOUT;
    loop {
        cancel.check()?;
        let new_drives: Vec<String> = etcher_drives::list()?
            .into_iter()
            .map(|d| d.device)
            .filter(|device| !before.contains(device))
            .collect();
        match new_drives.as_slice() {
            [one] => {
                stage.state = StageState::Done;
                if let Some(events) = events {
                    events.emit(Event::StageChanged(stage));
                }
                return Ok(PathBuf::from(one));
            }
            [] if Instant::now() < deadline => sleep(DRIVE_APPEAR_POLL_INTERVAL),
            [] => {
                return Err(EtcherError::new(
                    ErrorCode::Unplugged,
                    "usbboot finished but no new drive appeared \
                     (on macOS, check for an \"Allow accessory to connect\" prompt — \
                     it blocks the drive from appearing until approved)",
                ));
            }
            many => {
                return Err(EtcherError::new(
                    ErrorCode::Precondition,
                    format!(
                        "usbboot finished but {} new drives appeared at once ({}); refusing to guess which is the Compute Module",
                        many.len(),
                        many.join(", ")
                    ),
                ));
            }
        }
    }
}
