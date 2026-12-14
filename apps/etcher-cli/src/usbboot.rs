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

const DRIVE_APPEAR_TIMEOUT: Duration = Duration::from_secs(30);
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

/// Boots the Compute Module at `port_key` into mass-storage mode and
/// returns the real drive path it becomes. `events`, if given, gets a
/// "Booting" [`Stage`] (its `bytes_done`/`bytes_total` double as the
/// underlying step count/last step, since usbboot's own progress is
/// step-counted, not byte-counted — see `etcher_usbboot::boot`'s doc).
pub fn boot_and_resolve(
    port_key: &str,
    events: Option<&Arc<dyn EventSink>>,
    cancel: &CancelToken,
) -> Result<PathBuf> {
    let before: HashSet<String> = etcher_drives::list()?
        .into_iter()
        .map(|d| d.device)
        .collect();

    let device = etcher_usbboot::scan()?
        .into_iter()
        .find(|d| d.port_key == port_key)
        .ok_or_else(|| {
            EtcherError::new(
                ErrorCode::InvalidDestination,
                format!("no Raspberry Pi device detected at usbboot port {port_key}"),
            )
        })?;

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
                    "usbboot finished but no new drive appeared",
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
