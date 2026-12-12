//! Drive enumeration and drive/image compatibility checks.
//!
//! [`list`] is the Rust port of `drivelist` as used by Etcher's
//! `BlockDeviceAdapter` (`etcher-sdk/lib/scanner/adapters/block-device.ts`):
//! it returns physical drives, skipping virtual ones and ones with no size.
//! [`assess`] ports Etcher's `drive-constraints.ts`.
//!
//! Listing needs no elevated privileges. Writing ([`WriteSession`]) needs
//! root on macOS and Linux and Administrator on Windows.

mod aligned;
#[cfg(target_os = "macos")]
mod authopen;
mod constraints;
mod drive;
// The lsblk parser is pure, so its tests run on every platform.
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod session;
mod target;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

pub use constraints::{
    AssessedDrive, ImageRequirements, LARGE_DRIVE_SIZE, Severity, Status, StatusInfo, assess,
    statuses,
};
pub use drive::{Drive, Mountpoint};
pub use session::{WriteSession, check_for_flash, find, is_elevated};
pub use target::BlockDevice;

use etcher_core::Result;

/// Lists physical drives, system drives included (callers decide whether to
/// show them). Sorted with non-system drives first.
pub fn list() -> Result<Vec<Drive>> {
    let mut drives: Vec<Drive> = platform::list()?
        .into_iter()
        .filter(|d| !d.is_virtual && d.size > 0)
        .collect();
    drives.sort_by(|a, b| a.is_system.cmp(&b.is_system).then(a.device.cmp(&b.device)));
    Ok(drives)
}
