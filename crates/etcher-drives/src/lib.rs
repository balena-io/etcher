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
    drive_contains_path, statuses,
};
pub use drive::{Drive, Mountpoint};
pub use session::{WriteSession, check_for_flash, find, is_elevated, open_for_read};
pub use target::BlockDevice;

use etcher_core::Result;

/// Lists physical drives, system drives included (callers decide whether to
/// show them). Sorted with non-system drives first.
///
/// Virtual drives (disk images attached with `hdiutil attach`, loop devices,
/// …) are skipped unless `ETCHER_ALLOW_VIRTUAL_DRIVES` is set in the
/// environment. That variable exists only so e2e tests can flash a real
/// `etcher` process at an `hdiutil`-attached image without touching real
/// hardware; nothing in normal operation should ever set it.
pub fn list() -> Result<Vec<Drive>> {
    let allow_virtual = std::env::var_os("ETCHER_ALLOW_VIRTUAL_DRIVES").is_some();
    let mut drives: Vec<Drive> = platform::list()?
        .into_iter()
        .filter(|d| (allow_virtual || !d.is_virtual) && d.size > 0)
        .collect();
    drives.sort_by(|a, b| a.is_system.cmp(&b.is_system).then(a.device.cmp(&b.device)));
    Ok(drives)
}
