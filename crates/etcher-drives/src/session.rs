//! Getting a drive ready to be written, and tidying up afterwards.
//! [`check_for_flash`] holds the rules for refusing a drive, shared by the
//! CLI and the elevated helper, which must not trust whoever asked it to write.

use etcher_core::{ErrorCode, EtcherError, Result};

use crate::constraints::{ImageRequirements, Severity, statuses};
use crate::target::BlockDevice;
use crate::{Drive, platform};

/// A drive that has been unmounted (and on Windows, locked) for writing.
/// Call [`WriteSession::end`] after writing; on Windows dropping the session
/// releases the volume locks.
pub struct WriteSession {
    drive: Drive,
    _prepared: platform::Prepared,
}

impl WriteSession {
    /// Unmounts every filesystem on the drive (and on Windows locks and
    /// dismounts its volumes and clears the partition table).
    pub fn begin(drive: Drive) -> Result<Self> {
        let prepared = platform::prepare_for_write(&drive)?;
        Ok(Self {
            drive,
            _prepared: prepared,
        })
    }

    pub fn drive(&self) -> &Drive {
        &self.drive
    }

    /// Opens the drive for unbuffered, exclusive writing.
    pub fn open(&self) -> Result<BlockDevice> {
        platform::open_device(&self.drive)
    }

    /// Unmounts anything the OS auto-mounted from the new image (Etcher's
    /// "unmount on success"); on Windows, which never auto-mounts without
    /// being asked, this is a no-op.
    pub fn end(self) {
        platform::after_write(&self.drive);
    }
}

/// Finds a drive by its device path (`/dev/disk4`, `/dev/sdb`,
/// `\\.\PhysicalDrive1`) or raw path (`/dev/rdisk4`).
pub fn find(device: &str) -> Result<Drive> {
    let wanted = device.to_ascii_lowercase();
    crate::list()?
        .into_iter()
        .find(|d| d.device.to_ascii_lowercase() == wanted || d.raw.to_ascii_lowercase() == wanted)
        .ok_or_else(|| {
            EtcherError::new(
                ErrorCode::InvalidDestination,
                format!("{device} is not a drive Etcher can see (try `etcher drives list --all`)"),
            )
        })
}

/// Refuses drives that must not be written with this image: locked, too
/// small, holds the image, or looks like a system drive. None of these has
/// an override: a system drive is refused unconditionally, the same as any
/// other error-severity status (see `Status::severity`'s doc) — there is no
/// caller-supplied flag here for the UI to get wrong or an attacker to spoof.
pub fn check_for_flash(drive: &Drive, image: &ImageRequirements) -> Result<()> {
    let found = statuses(drive, Some(image), true);
    let errors: Vec<&str> = found
        .iter()
        .filter(|s| s.severity() == Severity::Error)
        .map(|s| s.label())
        .collect();
    if !errors.is_empty() {
        return Err(EtcherError::new(
            ErrorCode::InvalidDestination,
            format!("{} cannot be written: {}", drive.device, errors.join(", ")),
        ));
    }
    Ok(())
}

/// Whether this process can write to drives: root on Unix, an elevated
/// Administrator token on Windows.
pub fn is_elevated() -> bool {
    platform::is_elevated()
}

/// Opens a drive purely for reading (`clone`), unlike [`WriteSession`]:
/// no unmount, no Windows volume lock or dismount, no partition-table
/// clearing, and nothing is synced or flushed back — none of that makes
/// sense for an operation that never writes to the source. A mounted drive
/// can be cloned as-is; the read bypasses the filesystem cache the same way
/// a write would, so an actively-written-to source can give an inconsistent
/// snapshot, same as any other raw disk read.
pub fn open_for_read(drive: &Drive) -> Result<BlockDevice> {
    platform::open_device_read_only(drive)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(size: u64, system: bool) -> Drive {
        Drive {
            device: "/dev/sdz".into(),
            raw: "/dev/sdz".into(),
            description: "Test".into(),
            size,
            block_size: 512,
            bus_type: None,
            mountpoints: vec![],
            is_system: system,
            is_read_only: false,
            is_removable: !system,
            is_usb: !system,
            is_card: false,
            is_virtual: false,
            usb_port: None,
        }
    }

    fn image(size: u64) -> ImageRequirements {
        ImageRequirements {
            size: Some(size),
            ..Default::default()
        }
    }

    #[test]
    fn refuses_errors_and_system_drives_unconditionally() {
        assert!(check_for_flash(&drive(10_000, false), &image(1_000)).is_ok());
        let small = check_for_flash(&drive(100, false), &image(1_000)).unwrap_err();
        assert_eq!(small.code, ErrorCode::InvalidDestination);
        // No override: a system drive is refused the same way a too-small
        // one is, with no flag that can make this succeed.
        let system = check_for_flash(&drive(10_000, true), &image(1_000)).unwrap_err();
        assert_eq!(system.code, ErrorCode::InvalidDestination);
    }
}
