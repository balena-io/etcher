use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A mounted filesystem on a drive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Mountpoint {
    pub path: String,
    pub label: Option<String>,
}

/// A physical drive. Field names follow `drivelist` so Etcher's UI logic ports directly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// Device path, e.g. `/dev/disk4` or `/dev/sdb`.
    pub device: String,
    /// Path to open for raw writes (`/dev/rdisk4` on macOS, same as `device` elsewhere).
    pub raw: String,
    /// Human-readable model or product name.
    pub description: String,
    /// Size in bytes.
    pub size: u64,
    /// Logical block size in bytes.
    pub block_size: u32,
    /// Bus or interconnect, e.g. `USB`, `Secure Digital`, `SATA`.
    pub bus_type: Option<String>,
    pub mountpoints: Vec<Mountpoint>,
    /// Internal, non-removable drive (the OS likely lives here).
    pub is_system: bool,
    pub is_read_only: bool,
    pub is_removable: bool,
    pub is_usb: bool,
    pub is_card: bool,
    pub is_virtual: bool,
    /// The physical USB port this drive is attached through, in the same
    /// `"{bus_id}:{port_chain:?}"` format as `etcher_usbboot::scan`'s
    /// `CmDevice::port_key` (the two crates don't depend on each other, so
    /// there's no single shared function — kept in sync by a cross-checked
    /// test vector on each side instead). Lets `apps/etcher-cli/src/
    /// usbboot.rs`'s `boot_and_resolve` correlate the drive a just-booted
    /// Compute Module becomes against the exact port it was booted from,
    /// rather than only "exactly one new drive appeared" timing. `None`
    /// when the drive isn't USB-attached, or on a platform/drive where this
    /// isn't (yet) populated — see each platform module's own listing code
    /// for which ones actually fill it in.
    pub usb_port: Option<String>,
}
