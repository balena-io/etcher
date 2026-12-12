//! Opening drives for a flash. Shared by `etcher flash` and `etcher helper`
//! (started by the terminal UI), so both apply the same checks however they
//! were asked to write. On Linux and Windows this still needs root or
//! Administrator; on macOS it doesn't, since [`etcher_drives`]'s `open_device`
//! gets an authorized fd for the one target device from `authopen` instead.

use etcher_core::{EtcherError, ErrorCode, Result};
use etcher_drives::{ImageRequirements, WriteSession};
use etcher_flash::Target;

/// Drives being written. Call [`OpenDrives::finish`] when the flash is over,
/// whether it succeeded or not.
pub struct OpenDrives {
    sessions: Vec<WriteSession>,
}

impl OpenDrives {
    /// Checks every device against the image, unmounts them and opens them for
    /// writing. Nothing is written if any device is refused.
    pub fn open(
        requirements: &ImageRequirements,
        devices: &[String],
        allow_system: bool,
    ) -> Result<(Self, Vec<Box<dyn Target>>)> {
        // macOS gets authorization per device, from `authopen`, when it
        // actually opens one (see `etcher_drives::macos::open_device`); it
        // never needs this process itself to be elevated.
        if !cfg!(target_os = "macos") && !etcher_drives::is_elevated() {
            let how = if cfg!(windows) {
                "run Etcher from an Administrator terminal"
            } else {
                "run it with sudo"
            };
            return Err(EtcherError::new(
                ErrorCode::Precondition,
                format!("writing to drives needs administrator rights; {how}"),
            ));
        }
        let mut drives = Vec::new();
        for device in devices {
            let drive = etcher_drives::find(device)?;
            if drives
                .iter()
                .any(|d: &etcher_drives::Drive| d.device == drive.device)
            {
                return Err(EtcherError::new(
                    ErrorCode::InvalidDestination,
                    format!("{device} is listed more than once"),
                ));
            }
            etcher_drives::check_for_flash(&drive, requirements, allow_system)?;
            drives.push(drive);
        }
        let mut sessions = Vec::new();
        for drive in drives {
            sessions.push(WriteSession::begin(drive)?);
        }
        let mut targets: Vec<Box<dyn Target>> = Vec::new();
        for session in &sessions {
            targets.push(Box::new(session.open()?));
        }
        Ok((Self { sessions }, targets))
    }

    /// Re-reads partition tables and unmounts what the OS auto-mounted.
    pub fn finish(self) {
        for session in self.sessions {
            session.end();
        }
    }
}
