use etcher_core::{ErrorCode, EtcherError, Result};
use nusb::MaybeFuture;

use crate::devices::{self, Soc};

/// A Raspberry Pi SoC seen in USB boot ROM mode — not yet a block device.
#[derive(Clone, Debug)]
pub struct CmDevice {
    /// Identifies the physical USB port, not this particular enumeration —
    /// `usbboot` deliberately makes the device disconnect and reconnect
    /// (twice: once after the second-stage push, once after it re-boots as
    /// mass storage), which gets a new `bus_id`/`device_address` each time.
    /// `bus_id` + `port_chain` together stay the same across all of that
    /// (confirmed available on Linux, macOS and Windows — the platforms
    /// this crate targets), so callers can tell "the same Compute Module,
    /// further along" from "a different device appeared".
    pub port_key: String,
    pub soc: Soc,
    pub(crate) info: nusb::DeviceInfo,
}

fn port_key(info: &nusb::DeviceInfo) -> String {
    format!("{}:{:?}", info.bus_id(), info.port_chain())
}

/// Scans currently attached USB devices for one in Raspberry Pi boot ROM
/// mode (`VENDOR_ID`, a product id from [`Soc::from_product_id`]).
///
/// Meant to be polled on its own interval, independently of and in
/// parallel with [`etcher_drives::list`] — a Compute Module may be plugged
/// in after a front end's drive list is already open, and once `usbboot`'s
/// handshake finishes the device stops showing up here and starts showing
/// up there instead.
pub fn scan() -> Result<Vec<CmDevice>> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|err| EtcherError::new(ErrorCode::Io, format!("listing USB devices: {err}")))?;

    Ok(devices
        .filter(|info| info.vendor_id() == devices::VENDOR_ID)
        .filter_map(|info| {
            let soc = Soc::from_product_id(info.product_id())?;
            Some(CmDevice {
                port_key: port_key(&info),
                soc,
                info,
            })
        })
        .collect())
}
