//! USB I/O, abstracted so `protocol.rs`'s handshake/file-server logic can
//! be unit-tested against a fake transport — there's no real Compute
//! Module in CI or this sandbox, so that's the only automated coverage
//! this crate's actual protocol gets. [`NusbTransport`] is the only real
//! implementation.

use std::time::Duration;

use etcher_core::{ErrorCode, EtcherError, Result};
use nusb::MaybeFuture;
use nusb::transfer::{Bulk, ControlIn, ControlOut, ControlType, Out, Recipient, TransferError};

/// `node-raspberrypi-usbboot`'s own transfer timeouts
/// (`USB_CONTROL_TRANSFER_TIMEOUT_MS`/`USB_BULK_TRANSFER_TIMEOUT_MS`).
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(10);

/// One vendor control OUT transfer followed by (for a non-empty payload)
/// a bulk OUT transfer, and a single vendor control IN transfer — exactly
/// the three primitives `node-raspberrypi-usbboot`'s `sendSize`/`epRead`/
/// the bulk half of `epWrite` use. `bRequest` is always 0
/// (`USB_REQUEST_CODE_GET_STATUS`, reused by upstream as its own vendor
/// request code; it is not a standard `GET_STATUS`).
pub trait Transport {
    /// A vendor control OUT transfer with no data stage — `sendSize`.
    fn control_out(&mut self, value: u16, index: u16) -> Result<()>;
    /// A vendor control IN transfer — `epRead`.
    fn control_in(&mut self, value: u16, index: u16, length: u16) -> Result<Vec<u8>>;
    /// A bulk OUT transfer, chunked and stall-retried the same way
    /// `node-raspberrypi-usbboot`'s own `transfer` helper does.
    fn bulk_out(&mut self, data: &[u8]) -> Result<()>;
}

/// `TransferError::Disconnected` becomes [`ErrorCode::Unplugged`], not a
/// generic `Io`, so [`crate::protocol::file_server`] can tell "the device
/// disconnected" (expected — it's rebooting into mass-storage mode, the
/// same way upstream's loop ends on `LIBUSB_ERROR_NO_DEVICE`/
/// `LIBUSB_ERROR_IO` as well as an explicit Done) apart from a real
/// transfer failure.
fn transfer_err(context: &str, err: TransferError) -> EtcherError {
    let code = match err {
        TransferError::Disconnected => ErrorCode::Unplugged,
        _ => ErrorCode::Io,
    };
    EtcherError::new(code, format!("{context}: {err}"))
}

/// `ERROR_ACCESS_DENIED`: what Windows' `CreateFile` returns opening a
/// device whose bound driver *is* correctly `winusb` (confirmed by reading
/// `nusb`'s own `claim_interface` — this path is only reached once
/// `get_driver_name` already matched `"winusb"`; the actual "wrong driver"
/// case is its own, separate `ErrorKind::Unsupported` below) — observed
/// against real CM4 hardware with a Zadig/libwdi-installed WinUSB driver
/// already `Started`, no other process holding it open, and even right
/// after a reboot. What fixed it there: pausing Malwarebytes' real-time
/// protection made this exact error go away and usbboot proceeded — a
/// single before/after observation, not a controlled repro (Malwarebytes
/// was never re-enabled afterwards to confirm the error returns), but the
/// best lead so far. Another process genuinely holding the device open
/// (WinUSB only allows one open handle at a time) is the other confirmed
/// cause: on the same bot, with Malwarebytes' service stopped, Sysinternals
/// `handle.exe` showed NovaStar NovaLCT's `MarsServerProvider.exe` (LED
/// controller software that opens every WinUSB device it sees) holding the
/// CM4's `\Device\USBPDO-*`; stopping it let usbboot run to completion. So
/// the hint below names both, plus the usual `rpiboot`/Zadig/previous-run
/// suspects.
#[cfg(windows)]
const WINDOWS_ACCESS_DENIED: u32 = 5;

/// Maps a `nusb::Error` (as opposed to a [`TransferError`], see
/// [`transfer_err`]) from opening a device/interface/endpoint. The cases
/// this project's own decisions call for distinguishing clearly, rather
/// than as a generic `Io`:
/// - `ErrorKind::Unsupported`: on Windows, `nusb`'s own `claim_interface`
///   returns exactly this ("incompatible driver is installed for this
///   device") when the bound driver is neither `winusb` nor `usbccgp` —
///   the real "no WinUSB driver bound yet" signal, and the gap the user
///   explicitly chose to "detect and fail clearly" on rather than port
///   `winusb-driver-generator` in this pass.
/// - On Windows, [`WINDOWS_ACCESS_DENIED`] — see its own doc: a *different*
///   failure from the above, even though both show up as "claiming
///   interface 0 failed" — this one happens with the right driver already
///   bound.
/// - `ErrorKind::PermissionDenied`: on Linux without a udev rule granting
///   unprivileged `usbfs` access to this vendor id, opening it as a
///   non-root user fails exactly this way.
pub(crate) fn open_err(context: &str, err: nusb::Error) -> EtcherError {
    #[cfg(windows)]
    let already_open = err.os_error() == Some(WINDOWS_ACCESS_DENIED);
    #[cfg(not(windows))]
    let already_open = false;

    let code = if already_open {
        ErrorCode::Precondition
    } else {
        match err.kind() {
            nusb::ErrorKind::Unsupported => ErrorCode::Unsupported,
            nusb::ErrorKind::PermissionDenied => ErrorCode::Precondition,
            nusb::ErrorKind::Disconnected => ErrorCode::Unplugged,
            _ => ErrorCode::Io,
        }
    };
    let hint = if already_open {
        " — on Windows, with the right driver already bound this means another program has the device open (WinUSB allows only one) or security software is blocking raw USB access. Seen so far: LED-controller software such as NovaStar NovaLCT, Malwarebytes' real-time protection, rpiboot, Zadig, or a previous etcher run — close or pause it, then unplug/replug the Compute Module"
    } else {
        match err.kind() {
            nusb::ErrorKind::Unsupported => {
                " — on Windows, this Raspberry Pi device has no WinUSB driver bound to it yet; usbboot needs one installed first"
            }
            nusb::ErrorKind::PermissionDenied => {
                " — on Linux, this usually means no udev rule grants unprivileged access to this device; run as root, or add one"
            }
            _ => "",
        }
    };
    EtcherError::new(code, format!("{context}: {err}{hint}"))
}

/// A real device, reached over `nusb`. Interface/endpoint selection
/// mirrors `node-raspberrypi-usbboot`: a device with a single interface
/// (`bNumInterfaces == 1`, the original BCM2835) uses interface 0,
/// endpoint 1; every later SoC uses interface 1, endpoint 3.
pub struct NusbTransport {
    interface: nusb::Interface,
    endpoint: nusb::Endpoint<Bulk, Out>,
}

impl NusbTransport {
    /// Claims the right interface and opens its bulk OUT endpoint for
    /// `device`, picking interface/endpoint the way upstream does.
    pub fn open(device: &nusb::Device) -> Result<Self> {
        let num_interfaces = device
            .active_configuration()
            .map_err(|err| {
                EtcherError::new(ErrorCode::Io, format!("reading configuration: {err}"))
            })?
            .num_interfaces();
        let (interface_number, endpoint_address) =
            if num_interfaces == 1 { (0, 1) } else { (1, 3) };

        let interface = device
            .claim_interface(interface_number)
            .wait()
            .map_err(|err| open_err(&format!("claiming interface {interface_number}"), err))?;
        let endpoint = interface
            .endpoint::<Bulk, Out>(endpoint_address)
            .map_err(|err| open_err(&format!("opening endpoint {endpoint_address}"), err))?;

        Ok(Self {
            interface,
            endpoint,
        })
    }
}

impl Transport for NusbTransport {
    fn control_out(&mut self, value: u16, index: u16) -> Result<()> {
        self.interface
            .control_out(
                ControlOut {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 0,
                    value,
                    index,
                    data: &[],
                },
                TRANSFER_TIMEOUT,
            )
            .wait()
            .map_err(|err| transfer_err("control OUT", err))
    }

    fn control_in(&mut self, value: u16, index: u16, length: u16) -> Result<Vec<u8>> {
        self.interface
            .control_in(
                ControlIn {
                    control_type: ControlType::Vendor,
                    recipient: Recipient::Device,
                    request: 0,
                    value,
                    index,
                    length,
                },
                TRANSFER_TIMEOUT,
            )
            .wait()
            .map_err(|err| transfer_err("control IN", err))
    }

    fn bulk_out(&mut self, data: &[u8]) -> Result<()> {
        const CHUNK_SIZE: usize = 1024 * 1024;

        for chunk in data.chunks(CHUNK_SIZE) {
            let mut attempts = 0;
            loop {
                let completion = self
                    .endpoint
                    .transfer_blocking(chunk.to_vec().into(), TRANSFER_TIMEOUT);
                match completion.status {
                    Ok(()) => break,
                    Err(TransferError::Stall) if attempts < 3 => {
                        attempts += 1;
                        let _ = self.endpoint.clear_halt().wait();
                    }
                    Err(err) => return Err(transfer_err("bulk OUT", err)),
                }
            }
        }
        Ok(())
    }
}
