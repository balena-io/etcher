//! Drive/image compatibility, ported from Etcher's
//! `lib/shared/drive-constraints.ts` (`getDriveImageCompatibilityStatuses`).
//! The elevated helper re-runs these checks itself, so the UI cannot be
//! trusted to have applied them.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Drive;

/// Drives larger than this get a "Large drive" warning (Etcher's `LARGE_DRIVE_SIZE`).
pub const LARGE_DRIVE_SIZE: u64 = 128_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Read-only (write-protected) drive.
    Locked,
    /// Smaller than the image.
    TooSmall,
    /// Internal drive the OS probably runs from.
    SystemDrive,
    /// The selected image lives on this drive.
    SourceDrive,
    /// Unusually large (> 128 GB); probably not meant to be erased.
    LargeDrive,
    /// Smaller than the image's recommended drive size.
    SizeNotRecommended,
}

impl Status {
    pub fn severity(self) -> Severity {
        match self {
            // A system drive is refused outright, like `Locked`/`TooSmall`/
            // `SourceDrive`: there is no "I confirm" override for it, in the
            // UI or over IPC, because the elevated helper is the only party
            // that can actually be trusted to enforce that, and trusting a
            // caller-supplied override bool there defeats the whole point of
            // the helper re-checking independently (see `check_for_flash`'s
            // doc and the module's own note above).
            Status::Locked | Status::TooSmall | Status::SourceDrive | Status::SystemDrive => {
                Severity::Error
            }
            Status::LargeDrive | Status::SizeNotRecommended => Severity::Warning,
        }
    }

    /// Short label, as Etcher shows it (`etcher/lib/gui/app/i18n/en.ts`).
    pub fn label(self) -> &'static str {
        match self {
            Status::Locked => "Locked",
            Status::TooSmall => "Too small",
            Status::SystemDrive => "System drive",
            Status::SourceDrive => "Source drive",
            Status::LargeDrive => "Large drive",
            Status::SizeNotRecommended => "Not recommended",
        }
    }
}

/// What the checks need to know about the selected image.
#[derive(Clone, Debug, Default)]
pub struct ImageRequirements {
    pub path: Option<PathBuf>,
    pub size: Option<u64>,
    pub is_size_estimated: bool,
    pub compressed_size: Option<u64>,
    pub recommended_drive_size: Option<u64>,
    /// Mapped byte ranges from the image's `.bmap`, if it has one: sorted,
    /// merged, non-overlapping. `None` means the whole image is mapped.
    pub block_map: Option<Vec<(u64, u64)>>,
}

impl ImageRequirements {
    pub fn new(path: &Path, metadata: &etcher_image::SourceMetadata) -> Self {
        Self {
            path: Some(path.to_path_buf()),
            size: metadata.size,
            is_size_estimated: metadata.is_size_estimated,
            compressed_size: metadata.compressed_size,
            recommended_drive_size: metadata
                .manifest
                .as_ref()
                .and_then(|m| m.recommended_drive_size),
            block_map: metadata
                .block_map
                .as_ref()
                .map(etcher_image::BlockMap::mapped_byte_ranges),
        }
    }
}

/// Compatibility statuses for writing `image` to `drive`, in Etcher's order.
pub fn statuses(drive: &Drive, image: Option<&ImageRequirements>, write: bool) -> Vec<Status> {
    let mut out = Vec::new();
    if drive.is_read_only && write {
        out.push(Status::Locked);
    }
    if !is_large_enough(drive, image) {
        out.push(Status::TooSmall);
        return out;
    }
    // Don't show "large drive" together with "system drive".
    if drive.is_system {
        out.push(Status::SystemDrive);
    } else if drive.size > LARGE_DRIVE_SIZE {
        out.push(Status::LargeDrive);
    }
    if let Some(path) = image.and_then(|i| i.path.as_deref())
        && contains_path(drive, path)
    {
        out.push(Status::SourceDrive);
    }
    if let Some(recommended) = image.and_then(|i| i.recommended_drive_size)
        && drive.size < recommended
    {
        out.push(Status::SizeNotRecommended);
    }
    out
}

fn is_large_enough(drive: &Drive, image: Option<&ImageRequirements>) -> bool {
    let Some(image) = image else {
        return true;
    };
    if image.is_size_estimated {
        // The final size is only an estimate: block only drives smaller than the
        // compressed image, which the uncompressed image can never be smaller than.
        return drive.size >= image.compressed_size.unwrap_or(0);
    }
    drive.size >= image.size.unwrap_or(0)
}

/// Whether `path` is on one of the drive's mounted filesystems — e.g. a
/// clone destination file that would overwrite part of the drive being read
/// from. The same check `statuses` uses for [`Status::SourceDrive`], just
/// public: cloning has no `ImageRequirements` (there's no image, the source
/// is the drive itself), so it calls this directly instead of going through
/// `statuses`.
pub fn drive_contains_path(drive: &Drive, path: &Path) -> bool {
    contains_path(drive, path)
}

/// Whether `path` is on one of the drive's mounted filesystems.
fn contains_path(drive: &Drive, path: &Path) -> bool {
    // Resolve symlinks (e.g. macOS /var -> /private/var) so the path matches
    // real mountpoints; if the file itself is gone, resolve its directory.
    let path = std::fs::canonicalize(path)
        .or_else(|e| match (path.parent(), path.file_name()) {
            (Some(dir), Some(name)) => std::fs::canonicalize(dir).map(|d| d.join(name)),
            _ => Err(e),
        })
        .unwrap_or_else(|_| path.to_path_buf());
    let path = strip_verbatim(&path);
    drive.mountpoints.iter().any(|m| {
        // A mountpoint from `canonicalize`'s own output (as in the tests
        // below) carries the same verbatim prefix the checked path just had
        // stripped; strip it here too so both sides compare the same way.
        let mountpoint = strip_verbatim(Path::new(&m.path));
        normalize_case(&path).starts_with(normalize_case(&mountpoint))
    })
}

/// NTFS is case-insensitive, but [`Path::starts_with`] isn't: a mountpoint
/// reported in one case must still match a path `canonicalize` resolved in
/// another.
fn normalize_case(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path.to_path_buf()
    }
}

/// On Windows `canonicalize` returns `\\?\C:\…`, which never starts with a
/// `C:\` mountpoint; drop the verbatim prefix for local drive paths.
fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// A drive with its compatibility statuses, ready for display.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AssessedDrive {
    #[serde(flatten)]
    pub drive: Drive,
    pub statuses: Vec<StatusInfo>,
    /// False if any status is an error: the drive must not be selected.
    pub selectable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct StatusInfo {
    pub status: Status,
    pub severity: Severity,
    pub label: String,
}

/// Runs [`statuses`] for every drive.
pub fn assess(drives: Vec<Drive>, image: Option<&ImageRequirements>) -> Vec<AssessedDrive> {
    drives
        .into_iter()
        .map(|drive| {
            let statuses: Vec<StatusInfo> = statuses(&drive, image, true)
                .into_iter()
                .map(|s| StatusInfo {
                    status: s,
                    severity: s.severity(),
                    label: s.label().to_string(),
                })
                .collect();
            let selectable = statuses.iter().all(|s| s.severity != Severity::Error);
            AssessedDrive {
                drive,
                statuses,
                selectable,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mountpoint;

    fn drive(size: u64) -> Drive {
        Drive {
            device: "/dev/sdz".into(),
            raw: "/dev/sdz".into(),
            description: "Test".into(),
            size,
            block_size: 512,
            bus_type: Some("USB".into()),
            mountpoints: vec![],
            is_system: false,
            is_read_only: false,
            is_removable: true,
            is_usb: true,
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
    fn verbatim_windows_paths() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\Users\x.img")),
            PathBuf::from(r"C:\Users\x.img")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share")
        );
        assert_eq!(strip_verbatim(Path::new("/tmp/x")), PathBuf::from("/tmp/x"));
    }

    #[test]
    fn plain_usb_stick_is_fine() {
        assert!(statuses(&drive(16_000_000_000), Some(&image(4_000_000_000)), true).is_empty());
    }

    #[test]
    fn too_small_hides_other_statuses() {
        let mut d = drive(1_000);
        d.is_system = true;
        d.is_read_only = true;
        assert_eq!(
            statuses(&d, Some(&image(4_000)), true),
            vec![Status::Locked, Status::TooSmall]
        );
    }

    #[test]
    fn estimated_size_only_checks_compressed_size() {
        let estimated = ImageRequirements {
            size: Some(10_000),
            is_size_estimated: true,
            compressed_size: Some(2_000),
            ..Default::default()
        };
        assert!(statuses(&drive(5_000), Some(&estimated), true).is_empty());
        assert_eq!(
            statuses(&drive(1_000), Some(&estimated), true),
            vec![Status::TooSmall]
        );
    }

    #[test]
    fn system_drive_suppresses_large() {
        let mut d = drive(500_000_000_000);
        assert_eq!(statuses(&d, None, true), vec![Status::LargeDrive]);
        d.is_system = true;
        assert_eq!(statuses(&d, None, true), vec![Status::SystemDrive]);
    }

    #[test]
    fn source_drive_and_recommended_size() {
        let mut d = drive(8_000_000_000);
        // A private, guaranteed-fresh directory, not the shared system temp
        // dir: on Windows CI runners `std::env::temp_dir()` can route
        // through a reparse point that `canonicalize` resolves inconsistently
        // between this call and `contains_path`'s own.
        let dir = tempfile::tempdir().unwrap();
        d.mountpoints = vec![Mountpoint {
            path: std::fs::canonicalize(dir.path())
                .unwrap()
                .display()
                .to_string(),
            label: None,
        }];
        let img = ImageRequirements {
            path: Some(dir.path().join("image.img")),
            size: Some(1_000),
            recommended_drive_size: Some(16_000_000_000),
            ..Default::default()
        };
        assert_eq!(
            statuses(&d, Some(&img), true),
            vec![Status::SourceDrive, Status::SizeNotRecommended]
        );
        let assessed = assess(vec![d], Some(&img));
        assert!(!assessed[0].selectable);
    }

    #[test]
    fn drive_contains_path_matches_a_mounted_destination() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = drive(8_000_000_000);
        d.mountpoints = vec![Mountpoint {
            path: std::fs::canonicalize(dir.path())
                .unwrap()
                .display()
                .to_string(),
            label: None,
        }];
        assert!(drive_contains_path(&d, &dir.path().join("clone-out.img")));
        assert!(!drive_contains_path(
            &d,
            Path::new("/definitely/not/mounted/x.img")
        ));
    }
}
