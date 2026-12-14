//! Orchestrates one device's whole usbboot handshake: push the
//! second-stage loader, wait for it to reattach running it, then serve
//! whatever files it asks for. This is the thin, mostly-untestable glue
//! around `protocol.rs`'s pure logic and `transport.rs`'s real I/O — see
//! their module docs for what actually has test coverage and why this
//! one, calling real `nusb` APIs throughout, doesn't.

use std::thread::sleep;
use std::time::{Duration, Instant};

use etcher_core::{CancelToken, ErrorCode, EtcherError, Result};
use nusb::MaybeFuture;

use crate::blobs::BlobSet;
use crate::devices::{SERIAL_BOOT_ROM, SERIAL_SECOND_STAGE};
use crate::protocol::{Blobs, file_server, push_second_stage};
use crate::scan::{self, CmDevice};
use crate::transport::{NusbTransport, open_err};

/// How far along one device's handshake is. Reported through the
/// caller-supplied progress callback in [`boot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootState {
    /// Pushing the second-stage loader to a device still in boot ROM mode.
    PushingSecondStage,
    /// The device disconnected after accepting the second-stage loader;
    /// waiting for it to reattach running it.
    WaitingForReattach,
    /// The second-stage loader is now serving files; `step`/`last_step`
    /// mirror `node-raspberrypi-usbboot`'s own step count
    /// ([`crate::devices::BootProfile::last_step`]) — good for a progress
    /// fraction, not a guarantee of exactly this many requests.
    ServingFiles { step: u32, last_step: u32 },
    /// File serving finished (the device sent an empty filename). It's
    /// expected to detach once more and reattach as an ordinary
    /// mass-storage drive — this crate can't observe that part;
    /// `etcher_drives::list` picking it up afterwards is the real signal,
    /// not anything reported here.
    Done,
}

const REATTACH_TIMEOUT: Duration = Duration::from_secs(10);
const REATTACH_POLL_INTERVAL: Duration = Duration::from_millis(200);
/// `node-raspberrypi-usbboot`'s own fixed retry delay for a transient
/// file-request read error.
const FILE_SERVER_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Runs the whole usbboot handshake for one device [`scan`][crate::scan]
/// detected. Blocks until file serving finishes, fails, or `cancel` is
/// set.
///
/// Refuses with [`ErrorCode::Unsupported`] for a SoC with no
/// [`crate::devices::BootProfile`] (currently [`crate::devices::Soc::Bcm2712`]
/// — see its doc for why).
pub fn boot(
    device: &CmDevice,
    cancel: &CancelToken,
    mut on_progress: impl FnMut(BootState),
) -> Result<()> {
    let profile = device.soc.profile().ok_or_else(|| {
        EtcherError::new(
            ErrorCode::Unsupported,
            "this Raspberry Pi generation isn't supported by usbboot yet",
        )
    })?;
    let blobs = BlobSet::new(profile.blob_folder);
    let second_stage = blobs.get(profile.second_stage_file)?.ok_or_else(|| {
        EtcherError::new(
            ErrorCode::Unsupported,
            format!("no vendored {} for this device", profile.second_stage_file),
        )
    })?;

    cancel.check()?;
    on_progress(BootState::PushingSecondStage);
    {
        let nusb_device = open(&device.info)?;
        let serial = nusb_device
            .device_descriptor()
            .serial_number_string_index()
            .map_or(0, |i| i.get());
        if !SERIAL_BOOT_ROM.contains(&serial) {
            return Err(EtcherError::new(
                ErrorCode::Precondition,
                format!(
                    "device at {} is not in boot ROM mode (iSerialNumber={serial}) — already booting?",
                    device.port_key
                ),
            ));
        }
        let mut transport = NusbTransport::open(&nusb_device)?;
        push_second_stage(&mut transport, &second_stage)?;
    }

    cancel.check()?;
    on_progress(BootState::WaitingForReattach);
    let reattached = wait_for_reattach(&device.port_key, cancel)?;

    cancel.check()?;
    let nusb_device = open(&reattached)?;
    let mut transport = NusbTransport::open(&nusb_device)?;
    file_server(&mut transport, &blobs, 2, FILE_SERVER_RETRY_DELAY, |step| {
        on_progress(BootState::ServingFiles {
            step,
            last_step: profile.last_step,
        });
    })?;

    on_progress(BootState::Done);
    Ok(())
}

fn open(info: &nusb::DeviceInfo) -> Result<nusb::Device> {
    info.open()
        .wait()
        .map_err(|err| open_err("opening device", err))
}

/// Polls [`scan::scan`] for a device at `port_key` that has reattached
/// running its second-stage loader (`iSerialNumber ==
/// SERIAL_SECOND_STAGE`) — not merely a device at that port, which could
/// still be the pre-reboot enumeration caught mid-detach.
fn wait_for_reattach(port_key: &str, cancel: &CancelToken) -> Result<nusb::DeviceInfo> {
    let deadline = Instant::now() + REATTACH_TIMEOUT;
    loop {
        cancel.check()?;
        for candidate in scan::scan()? {
            if candidate.port_key != port_key {
                continue;
            }
            if let Ok(dev) = open(&candidate.info)
                && dev
                    .device_descriptor()
                    .serial_number_string_index()
                    .is_some_and(|i| i.get() == SERIAL_SECOND_STAGE)
            {
                return Ok(candidate.info);
            }
        }
        if Instant::now() >= deadline {
            return Err(EtcherError::new(
                ErrorCode::Unplugged,
                "device did not reattach running its second-stage loader",
            ));
        }
        sleep(REATTACH_POLL_INTERVAL);
    }
}
