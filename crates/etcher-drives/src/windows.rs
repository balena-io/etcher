//! Windows drives: enumeration of `\\.\PhysicalDriveN` and the volumes on
//! them, and preparing a disk for raw writes (lock and dismount every volume,
//! clear the partition table so Windows stops re-mounting it).
//!
//! Listing uses only IOCTLs that need no access rights, so it works without
//! Administrator; writing needs an elevated process.

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use etcher_core::{ErrorCode, EtcherError, Result};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    BusTypeFileBackedVirtual, BusTypeMmc, BusTypeSd, BusTypeUsb, BusTypeVirtual, CreateFileW,
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_WRITE_THROUGH, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetVolumePathNamesForVolumeNameW,
    IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DISK_GEOMETRY_EX, FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_DISK_DELETE_DRIVE_LAYOUT,
    IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_IS_WRITABLE, IOCTL_DISK_UPDATE_PROPERTIES,
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
    STORAGE_PROPERTY_QUERY, StorageDeviceProperty, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows_sys::Win32::UI::Shell::IsUserAnAdmin;

use crate::{Drive, Mountpoint};

/// Disks are numbered from 0; gaps are possible, so probe a fixed range.
const MAX_DISKS: u32 = 64;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    std::ffi::OsString::from_wide(&buf[..end])
        .to_string_lossy()
        .into_owned()
}

/// Opens a device path; `access` 0 is enough for query IOCTLs.
fn open(path: &str, access: u32, flags: u32) -> std::io::Result<OwnedHandle> {
    let path = wide(path);
    // SAFETY: valid NUL-terminated path; null security attributes/template.
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a valid handle that we now own.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle as _) })
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    use std::os::windows::io::AsRawHandle;
    handle.as_raw_handle() as HANDLE
}

/// DeviceIoControl with optional input and an output buffer.
fn ioctl(
    handle: &OwnedHandle,
    code: u32,
    input: Option<&[u8]>,
    output: &mut [u8],
) -> std::io::Result<usize> {
    let mut returned = 0u32;
    let (in_ptr, in_len) = input.map_or((std::ptr::null(), 0), |i| {
        (i.as_ptr() as *const c_void, i.len() as u32)
    });
    // SAFETY: buffers are valid for the given lengths; synchronous call.
    let ok = unsafe {
        DeviceIoControl(
            raw(handle),
            code,
            in_ptr,
            in_len,
            if output.is_empty() {
                null_mut()
            } else {
                output.as_mut_ptr() as *mut c_void
            },
            output.len() as u32,
            &mut returned,
            null_mut(),
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(returned as usize)
    }
}

fn as_bytes<T>(v: &T) -> &[u8] {
    // SAFETY: plain-old-data Win32 structs.
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()) }
}

/// Reads a `T` from the start of `buf` (which may be unaligned).
fn read_struct<T: Copy>(buf: &[u8]) -> Option<T> {
    (buf.len() >= size_of::<T>()).then(|| {
        // SAFETY: length checked; Win32 structs are plain data.
        unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const T) }
    })
}

/// A NUL-terminated ASCII string at `offset` in a descriptor buffer.
fn c_string_at(buf: &[u8], offset: u32) -> Option<String> {
    let start = offset as usize;
    if start == 0 || start >= buf.len() {
        return None;
    }
    let end = buf[start..]
        .iter()
        .position(|b| *b == 0)
        .map_or(buf.len(), |p| start + p);
    let s = String::from_utf8_lossy(&buf[start..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

struct Volume {
    /// `\\?\Volume{GUID}` without the trailing backslash (as CreateFileW wants it).
    name: String,
    paths: Vec<String>,
    disks: Vec<u32>,
}

fn volumes() -> Vec<Volume> {
    let mut out = Vec::new();
    let mut name = [0u16; 260];
    // SAFETY: buffer valid for its length.
    let find = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
    if find == INVALID_HANDLE_VALUE {
        return out;
    }
    loop {
        let full = from_wide(&name);
        let trimmed = full.trim_end_matches('\\').to_string();
        let mut paths_buf = [0u16; 1024];
        let mut needed = 0u32;
        let full_w = wide(&full);
        // SAFETY: buffers valid for their lengths.
        let ok = unsafe {
            GetVolumePathNamesForVolumeNameW(
                full_w.as_ptr(),
                paths_buf.as_mut_ptr(),
                paths_buf.len() as u32,
                &mut needed,
            )
        };
        let paths = if ok != 0 {
            paths_buf
                .split(|c| *c == 0)
                .take_while(|p| !p.is_empty())
                .map(String::from_utf16_lossy)
                .collect()
        } else {
            Vec::new()
        };
        let disks = open(&trimmed, 0, 0)
            .ok()
            .and_then(|h| {
                let mut buf = vec![0u8; 4096];
                ioctl(&h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None, &mut buf).ok()?;
                let header: VOLUME_DISK_EXTENTS = read_struct(&buf)?;
                let first = std::mem::offset_of!(VOLUME_DISK_EXTENTS, Extents);
                let size = size_of::<windows_sys::Win32::System::Ioctl::DISK_EXTENT>();
                Some(
                    (0..header.NumberOfDiskExtents as usize)
                        .filter_map(|i| {
                            read_struct::<windows_sys::Win32::System::Ioctl::DISK_EXTENT>(
                                buf.get(first + i * size..)?,
                            )
                        })
                        .map(|e| e.DiskNumber)
                        .collect(),
                )
            })
            .unwrap_or_default();
        out.push(Volume {
            name: trimmed,
            paths,
            disks,
        });
        // SAFETY: valid find handle and buffer.
        if unsafe { FindNextVolumeW(find, name.as_mut_ptr(), name.len() as u32) } == 0 {
            break;
        }
    }
    // SAFETY: valid find handle.
    unsafe { FindVolumeClose(find) };
    out
}

/// `C:\` for the volume Windows runs from.
fn windows_root() -> Option<String> {
    let mut buf = [0u16; 260];
    // SAFETY: buffer valid for its length.
    let n = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n >= 3).then(|| from_wide(&buf[..3]).to_ascii_uppercase())
}

pub(crate) fn list() -> Result<Vec<Drive>> {
    let volumes = volumes();
    let mut mounts: HashMap<u32, Vec<Mountpoint>> = HashMap::new();
    for v in &volumes {
        for disk in &v.disks {
            for path in &v.paths {
                mounts.entry(*disk).or_default().push(Mountpoint {
                    path: path.clone(),
                    label: None,
                });
            }
        }
    }
    let system_root = windows_root();

    let mut drives = Vec::new();
    for n in 0..MAX_DISKS {
        let device = format!(r"\\.\PhysicalDrive{n}");
        let handle = match open(&device, 0, 0) {
            Ok(h) => h,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Expected for most of `0..MAX_DISKS`: disk numbers aren't
                // contiguous, so this is silent at `debug` (every `drives
                // list`/GUI poll would otherwise log ~60 of these) and only
                // shown at `trace`.
                tracing::trace!("opening {device} failed: {e}");
                continue;
            }
            Err(e) => {
                tracing::debug!("opening {device} failed: {e}");
                continue;
            }
        };

        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        let mut desc_buf = vec![0u8; 1024];
        let descriptor = ioctl(
            &handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(as_bytes(&query)),
            &mut desc_buf,
        )
        .ok()
        .and_then(|_| read_struct::<STORAGE_DEVICE_DESCRIPTOR>(&desc_buf));
        let mut geo_buf = vec![0u8; 256];
        let geometry = ioctl(
            &handle,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            None,
            &mut geo_buf,
        )
        .ok()
        .and_then(|_| read_struct::<DISK_GEOMETRY_EX>(&geo_buf));
        let Some(geometry) = geometry else {
            tracing::debug!("{device}: no geometry (no media, or the IOCTL failed)");
            continue; // No media (e.g. an empty card reader).
        };
        tracing::debug!(
            "{device}: size={} descriptor={:?}",
            geometry.DiskSize,
            descriptor.is_some()
        );
        let writable = ioctl(&handle, IOCTL_DISK_IS_WRITABLE, None, &mut []).is_ok();

        let (bus, removable, vendor, product) = match &descriptor {
            Some(d) => (
                d.BusType,
                d.RemovableMedia,
                c_string_at(&desc_buf, d.VendorIdOffset),
                c_string_at(&desc_buf, d.ProductIdOffset),
            ),
            None => (0, false, None, None),
        };
        let is_usb = bus == BusTypeUsb;
        let is_card = bus == BusTypeSd || bus == BusTypeMmc;
        let mountpoints = mounts.remove(&n).unwrap_or_default();
        let holds_windows = system_root.as_deref().is_some_and(|root| {
            mountpoints
                .iter()
                .any(|m| m.path.eq_ignore_ascii_case(root))
        });
        let description = [vendor, product]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");

        drives.push(Drive {
            raw: device.clone(),
            description: if description.is_empty() {
                device.clone()
            } else {
                description
            },
            size: geometry.DiskSize.max(0) as u64,
            block_size: geometry.Geometry.BytesPerSector.max(512),
            bus_type: Some(bus_name(bus).to_string()),
            mountpoints,
            // Like drivelist: the Windows disk, or anything internal and fixed.
            is_system: holds_windows || !(removable || is_usb || is_card),
            is_read_only: !writable,
            is_removable: removable || is_usb || is_card,
            is_usb,
            is_card,
            is_virtual: bus == BusTypeVirtual || bus == BusTypeFileBackedVirtual,
            device,
            // Not populated on Windows yet: would need its own
            // `DEVPKEY_Device_LocationPaths` lookup for the disk's PnP
            // device (`crates/etcher-usbboot/src/scan.rs`'s
            // `parse_location_path` already does this for the Compute
            // Module's own boot-ROM device, but finding *this* drive's
            // matching PnP device node needs separate plumbing not yet
            // written). Falls back to the timing heuristic in
            // `apps/etcher-cli/src/usbboot.rs`.
            usb_port: None,
        });
    }
    Ok(drives)
}

// windows-sys keeps the Win32 spelling of these constants.
#[allow(non_upper_case_globals)]
fn bus_name(bus: i32) -> &'static str {
    use windows_sys::Win32::Storage::FileSystem::*;
    match bus {
        BusTypeUsb => "USB",
        BusTypeSd => "SD",
        BusTypeMmc => "MMC",
        BusTypeSata => "SATA",
        BusTypeNvme => "NVMe",
        BusTypeScsi => "SCSI",
        BusTypeAta => "ATA",
        BusTypeRAID => "RAID",
        BusTypeVirtual | BusTypeFileBackedVirtual => "Virtual",
        _ => "Unknown",
    }
}

fn disk_number(drive: &Drive) -> Result<u32> {
    drive
        .device
        .to_ascii_lowercase()
        .strip_prefix(r"\\.\physicaldrive")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| {
            EtcherError::new(
                ErrorCode::InvalidDestination,
                format!("{} is not a physical drive", drive.device),
            )
        })
}

/// Locked volume handles, plus a background thread that keeps re-locking
/// this disk's volumes for as long as `Prepared` stays alive (see
/// `prepare_for_write`'s doc comment on why one pass right after clearing
/// the partition table is not enough). Dropping this stops that thread and
/// releases every lock, which is only safe to do once the write is over.
pub(crate) struct Prepared {
    _locks: Vec<OwnedHandle>,
    stop: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
    }
}

/// Locks and dismounts one volume, retrying the lock briefly since
/// something may hold it just for a moment (indexer, antivirus, Explorer
/// probing a disk that just went raw).
fn lock_and_dismount(volume: &Volume) -> Result<OwnedHandle> {
    let handle = open(&volume.name, GENERIC_READ | GENERIC_WRITE, 0)
        .map_err(|e| access_error(&volume.name, e))?;
    let mut locked = false;
    for attempt in 0..10 {
        if ioctl(&handle, FSCTL_LOCK_VOLUME, None, &mut []).is_ok() {
            locked = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200 * (attempt + 1)));
    }
    if !locked {
        return Err(EtcherError::new(
            ErrorCode::Io,
            format!(
                "could not lock {} ({}); close programs using the drive",
                volume.paths.join(", "),
                volume.name
            ),
        ));
    }
    ioctl(&handle, FSCTL_DISMOUNT_VOLUME, None, &mut [])
        .map_err(|e| EtcherError::io(format!("dismounting {}", volume.name), e))?;
    Ok(handle)
}

/// Clearing a disk's partition table does not make its volumes disappear by
/// name: confirmed empirically, the same `\\?\Volume{GUID}` that named the
/// old boot partition keeps naming *something* on that disk for as long as
/// the write runs, even though `prepare_for_write` already locked and
/// dismounted it. What changes underneath is the device the mount manager
/// actually resolves that name to — once the old partition is deleted, the
/// name starts resolving to a fresh "RAW" whole-disk volume Windows makes
/// for the now-unpartitioned disk, a different, unlocked device our
/// original lock (taken on the old partition) does not cover. Comparing
/// volume names before and after the clear can never see this swap, since
/// the name never changes; the only way to tell a volume is newly
/// unprotected is to try locking it again regardless of its name. A lock
/// that fails is not an error here — it almost always just means the name
/// still resolves to the device this function already locked above.
fn relock_disk_volumes(disk: u32, held: &mut Vec<OwnedHandle>) {
    for volume in volumes().into_iter().filter(|v| v.disks.contains(&disk)) {
        if let Some(handle) = try_lock_and_dismount(&volume) {
            held.push(handle);
        }
    }
}

/// Like [`lock_and_dismount`], but a single attempt, and a lock failure is
/// reported rather than retried or turned into an error: see
/// [`relock_disk_volumes`] for why that is the right call for a volume that
/// may already be locked by this same process.
fn try_lock_and_dismount(volume: &Volume) -> Option<OwnedHandle> {
    let handle = open(&volume.name, GENERIC_READ | GENERIC_WRITE, 0).ok()?;
    ioctl(&handle, FSCTL_LOCK_VOLUME, None, &mut []).ok()?;
    let _ = ioctl(&handle, FSCTL_DISMOUNT_VOLUME, None, &mut []);
    Some(handle)
}

pub(crate) fn prepare_for_write(drive: &Drive) -> Result<Prepared> {
    let disk = disk_number(drive)?;
    let mut locks = Vec::new();
    for volume in volumes().into_iter().filter(|v| v.disks.contains(&disk)) {
        locks.push(lock_and_dismount(&volume)?);
    }
    // Clear the partition table so Windows does not mount the old volumes
    // again mid-write (etcher-sdk runs `diskpart clean` for the same reason).
    let disk_handle = open(&drive.device, GENERIC_READ | GENERIC_WRITE, 0)
        .map_err(|e| access_error(&drive.device, e))?;
    ioctl(&disk_handle, IOCTL_DISK_DELETE_DRIVE_LAYOUT, None, &mut []).map_err(|e| {
        EtcherError::io(
            format!("clearing the partition table of {}", drive.device),
            e,
        )
    })?;
    let _ = ioctl(&disk_handle, IOCTL_DISK_UPDATE_PROPERTIES, None, &mut []);
    // Keep re-locking this disk's volumes for as long as the write runs
    // (see `relock_disk_volumes`): the unlocked RAW volume it guards
    // against was observed to show up anywhere from under a second to
    // several seconds after the clear above, on no fixed schedule, so a
    // short burst of polling right here is not enough.
    let stop = Arc::new(AtomicBool::new(false));
    let watcher = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            // Owned by this thread, not by `Prepared`: these only need to
            // outlive the write, which is exactly this thread's lifetime,
            // and they are released the moment it exits below.
            let mut extra_locks = Vec::new();
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(200));
                relock_disk_volumes(disk, &mut extra_locks);
            }
        })
    };
    Ok(Prepared {
        _locks: locks,
        stop,
        watcher: Some(watcher),
    })
}

pub(crate) fn open_device(drive: &Drive) -> Result<crate::target::BlockDevice> {
    let handle = open(
        &drive.device,
        GENERIC_READ | GENERIC_WRITE,
        FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH,
    )
    .map_err(|e| access_error(&drive.device, e))?;
    Ok(crate::target::BlockDevice::new(drive, File::from(handle)))
}

/// Like [`open_device`], but `GENERIC_READ` only — no write access to
/// request, and no `FILE_FLAG_WRITE_THROUGH` (nothing is ever written back).
/// `open`'s `FILE_SHARE_READ | FILE_SHARE_WRITE` already lets this succeed
/// against a disk with mounted, in-use volumes, same as `open_device` does.
pub(crate) fn open_device_read_only(drive: &Drive) -> Result<crate::target::BlockDevice> {
    let handle = open(&drive.device, GENERIC_READ, FILE_FLAG_NO_BUFFERING)
        .map_err(|e| access_error(&drive.device, e))?;
    Ok(crate::target::BlockDevice::new(drive, File::from(handle)))
}

/// Nothing to do: unlike Linux and macOS, Windows does not auto-mount the
/// new partitions until something asks it to re-read the partition table
/// (`prepare_for_write` already does that once, next time the drive is
/// written), so there is nothing here to unmount. Forcing a rescan right
/// after writing only makes Windows go probe the image's partitions
/// immediately — including ones it cannot read, which it then reports with
/// "you need to format this disk" dialogs — for no benefit.
pub(crate) fn after_write(_drive: &Drive) {}

pub(crate) fn is_elevated() -> bool {
    // SAFETY: no arguments.
    unsafe { IsUserAnAdmin() != 0 }
}

fn access_error(path: &str, e: std::io::Error) -> EtcherError {
    if e.kind() == std::io::ErrorKind::PermissionDenied {
        EtcherError::new(
            ErrorCode::Precondition,
            format!("opening {path} needs Administrator rights"),
        )
    } else {
        EtcherError::io(format!("opening {path}"), e)
    }
}
