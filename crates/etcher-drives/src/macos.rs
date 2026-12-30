//! macOS drive listing through IOKit, as `drivelist` does with
//! DiskArbitration. Physical drives are `IOMedia` objects with `Whole = Yes`
//! that sit directly on an `IOBlockStorageDriver`; synthesized APFS
//! containers and disk images are skipped or marked virtual.

use std::collections::HashMap;
use std::ffi::CStr;

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation_sys::base::kCFAllocatorDefault;
use core_foundation_sys::dictionary::{CFDictionaryGetValue, CFDictionaryRef};
use etcher_core::{ErrorCode, EtcherError, Result};
use io_kit_sys::keys::kIOServicePlane;
use io_kit_sys::types::{io_iterator_t, io_object_t};
use io_kit_sys::{
    IOIteratorNext, IOObjectConformsTo, IOObjectRelease, IORegistryEntryCreateCFProperty,
    IORegistryEntryGetParentEntry, IORegistryEntrySearchCFProperty, IOServiceGetMatchingServices,
    IOServiceMatching, kIOMasterPortDefault, kIORegistryIterateParents,
    kIORegistryIterateRecursively,
};

use crate::{Drive, Mountpoint};

/// Owned IOKit object reference, released on drop.
struct IoObject(io_object_t);

impl Drop for IoObject {
    fn drop(&mut self) {
        // SAFETY: we own one reference to this object.
        unsafe { IOObjectRelease(self.0) };
    }
}

impl IoObject {
    fn conforms_to(&self, class: &CStr) -> bool {
        // SAFETY: valid object and NUL-terminated class name.
        unsafe { IOObjectConformsTo(self.0, class.as_ptr()) != 0 }
    }

    fn parent(&self) -> Option<IoObject> {
        let mut parent: io_object_t = 0;
        // SAFETY: on success `parent` holds a new reference that we take ownership of.
        let kr = unsafe { IORegistryEntryGetParentEntry(self.0, kIOServicePlane, &mut parent) };
        (kr == 0 && parent != 0).then_some(IoObject(parent))
    }

    fn property(&self, key: &str) -> Option<CFType> {
        let key = CFString::new(key);
        // SAFETY: returns a +1 reference or NULL.
        let value = unsafe {
            IORegistryEntryCreateCFProperty(
                self.0,
                key.as_concrete_TypeRef(),
                kCFAllocatorDefault,
                0,
            )
        };
        // SAFETY: non-null value follows the create rule.
        (!value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
    }

    /// Looks the property up on this object and then its ancestors.
    fn inherited_property(&self, key: &str) -> Option<CFType> {
        let key = CFString::new(key);
        // SAFETY: returns a +1 reference or NULL.
        let value = unsafe {
            IORegistryEntrySearchCFProperty(
                self.0,
                kIOServicePlane,
                key.as_concrete_TypeRef(),
                kCFAllocatorDefault,
                kIORegistryIterateRecursively | kIORegistryIterateParents,
            )
        };
        // SAFETY: non-null value follows the create rule.
        (!value.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(value) })
    }

    fn bool(&self, key: &str) -> bool {
        self.property(key)
            .and_then(|v| v.downcast::<CFBoolean>())
            .map(bool::from)
            .unwrap_or(false)
    }

    fn u64(&self, key: &str) -> Option<u64> {
        self.property(key)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_i64())
            .and_then(|n| u64::try_from(n).ok())
    }

    fn string(&self, key: &str) -> Option<String> {
        self.property(key)
            .and_then(|v| v.downcast::<CFString>())
            .map(|s| s.to_string())
    }

    /// Whole-disk media sitting directly on a block storage driver.
    fn is_physical_whole_media(&self) -> bool {
        self.conforms_to(c"IOMedia")
            && self.bool("Whole")
            && self
                .parent()
                .is_some_and(|p| p.conforms_to(c"IOBlockStorageDriver"))
    }
}

/// Reads a string value out of a CFDictionary-valued property.
fn dict_string(dict: &CFType, key: &str) -> Option<String> {
    let key = CFString::new(key);
    // SAFETY: `dict` is checked to be a CFDictionary by type id before the cast;
    // the value is borrowed (get rule).
    unsafe {
        if dict.type_of() != core_foundation_sys::dictionary::CFDictionaryGetTypeID() {
            return None;
        }
        let value =
            CFDictionaryGetValue(dict.as_CFTypeRef() as CFDictionaryRef, key.as_CFTypeRef());
        if value.is_null() {
            return None;
        }
        CFType::wrap_under_get_rule(value)
            .downcast::<CFString>()
            .map(|s| s.to_string())
    }
}

/// Every `IOMedia` in the registry.
fn all_media() -> Result<Vec<IoObject>> {
    let mut iter: io_iterator_t = 0;
    // SAFETY: IOServiceMatching returns a dictionary that IOServiceGetMatchingServices consumes.
    let kr = unsafe {
        IOServiceGetMatchingServices(
            kIOMasterPortDefault,
            IOServiceMatching(c"IOMedia".as_ptr()),
            &mut iter,
        )
    };
    if kr != 0 {
        return Err(EtcherError::new(
            ErrorCode::Io,
            format!("IOServiceGetMatchingServices failed: {kr:#x}"),
        ));
    }
    let iter = IoObject(iter);
    let mut out = Vec::new();
    loop {
        // SAFETY: valid iterator; returns a +1 reference or 0 when exhausted.
        let entry = unsafe { IOIteratorNext(iter.0) };
        if entry == 0 {
            break;
        }
        out.push(IoObject(entry));
    }
    Ok(out)
}

/// The BSD name of the physical whole disk that `media` ultimately lives on
/// (for partitions and APFS volumes, walking up through containers).
fn physical_disk_of(media: &IoObject) -> Option<String> {
    if media.is_physical_whole_media() {
        return media.string("BSD Name");
    }
    let mut node = media.parent()?;
    for _ in 0..64 {
        if node.is_physical_whole_media() {
            return node.string("BSD Name");
        }
        node = node.parent()?;
    }
    None
}

/// Mounted filesystems as (BSD name, mount path).
fn mounts() -> Vec<(String, String)> {
    let mut buf: *mut libc::statfs = std::ptr::null_mut();
    // SAFETY: getmntinfo points `buf` at an internal array of `n` entries.
    let n = unsafe { libc::getmntinfo(&mut buf, libc::MNT_NOWAIT) };
    if n <= 0 || buf.is_null() {
        return Vec::new();
    }
    // SAFETY: `buf` holds `n` initialised entries until the next getmntinfo call.
    let entries = unsafe { std::slice::from_raw_parts(buf, n as usize) };
    entries
        .iter()
        .filter_map(|fs| {
            // SAFETY: both fields are NUL-terminated C strings.
            let from = unsafe { CStr::from_ptr(fs.f_mntfromname.as_ptr()) }.to_string_lossy();
            let on = unsafe { CStr::from_ptr(fs.f_mntonname.as_ptr()) }.to_string_lossy();
            from.strip_prefix("/dev/")
                .map(|bsd| (bsd.to_string(), on.into_owned()))
        })
        .collect()
}

/// Strips trailing `sN` slices (`disk3s1s1` → `disk3s1` → `disk3`).
fn parent_bsd_name(name: &str) -> Option<&str> {
    let idx = name.rfind('s')?;
    let (head, tail) = name.split_at(idx);
    (head.starts_with("disk")
        && head.len() > 4
        && tail[1..].chars().all(|c| c.is_ascii_digit())
        && tail.len() > 1)
        .then_some(head)
}

pub(crate) fn list() -> Result<Vec<Drive>> {
    let media = all_media()?;

    // Map every BSD name (partitions, APFS volumes) to its physical disk.
    let mut owner: HashMap<String, String> = HashMap::new();
    for m in &media {
        if let (Some(name), Some(disk)) = (m.string("BSD Name"), physical_disk_of(m)) {
            owner.insert(name, disk);
        }
    }

    let mut mountpoints: HashMap<String, Vec<Mountpoint>> = HashMap::new();
    for (bsd, path) in mounts() {
        // Snapshots like disk3s1s1 may not be registered; fall back to their parents.
        let mut name = bsd.as_str();
        let disk = loop {
            if let Some(disk) = owner.get(name) {
                break Some(disk.clone());
            }
            match parent_bsd_name(name) {
                Some(parent) => name = parent,
                None => break None,
            }
        };
        if let Some(disk) = disk {
            let label = (path != "/")
                .then(|| path.rsplit('/').next().map(str::to_string))
                .flatten();
            mountpoints
                .entry(disk)
                .or_default()
                .push(Mountpoint { path, label });
        }
    }

    let mut drives = Vec::new();
    for m in media.iter().filter(|m| m.is_physical_whole_media()) {
        let Some(bsd) = m.string("BSD Name") else {
            continue;
        };
        let protocol = m.inherited_property("Protocol Characteristics");
        let interconnect = protocol
            .as_ref()
            .and_then(|p| dict_string(p, "Physical Interconnect"));
        let location = protocol
            .as_ref()
            .and_then(|p| dict_string(p, "Physical Interconnect Location"));
        let device = m.inherited_property("Device Characteristics");
        let product = device
            .as_ref()
            .and_then(|d| dict_string(d, "Product Name"))
            .map(|s| s.trim().to_string());
        let vendor = device
            .as_ref()
            .and_then(|d| dict_string(d, "Vendor Name"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let removable = m.bool("Removable") || m.bool("Ejectable");
        let internal = location.as_deref() == Some("Internal");
        let is_virtual = matches!(interconnect.as_deref(), Some("Virtual Interface"))
            || matches!(location.as_deref(), Some("Virtual" | "File"));
        let description = match (vendor, product) {
            (Some(v), Some(p)) if !p.starts_with(&v) => format!("{v} {p}"),
            (_, Some(p)) => p,
            (Some(v), None) => v,
            (None, None) => bsd.clone(),
        };

        drives.push(Drive {
            device: format!("/dev/{bsd}"),
            raw: format!("/dev/r{bsd}"),
            description,
            size: m.u64("Size").unwrap_or(0),
            block_size: m.u64("Preferred Block Size").unwrap_or(512) as u32,
            is_usb: interconnect.as_deref() == Some("USB"),
            is_card: interconnect.as_deref() == Some("Secure Digital"),
            bus_type: interconnect,
            mountpoints: mountpoints.remove(&bsd).unwrap_or_default(),
            // Same rule as drivelist on macOS: internal and not removable.
            is_system: internal && !removable,
            is_read_only: !m.bool("Writable"),
            is_removable: removable,
            is_virtual,
            // Not populated on macOS: would need IOKit location-id
            // plumbing (`kUSBDevicePropertyLocationID` and friends),
            // which can't be verified without real hardware on this
            // platform, unlike the Linux sysfs walk below. Falls back to
            // the timing heuristic in `apps/etcher-cli/src/usbboot.rs`.
            usb_port: None,
        });
    }
    Ok(drives)
}

/// Nothing to hold on macOS: unmounting is enough.
pub(crate) struct Prepared;

/// Unmounts every volume on the disk (`diskutil` uses DiskArbitration, as
/// Etcher's mountutils does).
pub(crate) fn prepare_for_write(drive: &Drive) -> Result<Prepared> {
    diskutil(&["unmountDisk", "force", &drive.device])?;
    Ok(Prepared)
}

/// Opens the raw (`/dev/rdiskN`) device with the page cache off, through
/// `authopen` rather than a direct `open(2)`: it authorizes (and, if needed,
/// prompts for) access to exactly this one path, so Etcher itself never
/// needs to run as root to flash a drive (confirmed 2026-11-30: `authopen`
/// clears the TCC block that stopped `sudo etcher flash`, too).
pub(crate) fn open_device(drive: &Drive) -> Result<crate::target::BlockDevice> {
    use std::os::fd::AsRawFd;
    let file = crate::authopen::open(&drive.raw, true)?;
    // SAFETY: valid descriptor; F_NOCACHE takes an int flag.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    Ok(crate::target::BlockDevice::new(drive, file))
}

/// Like [`open_device`], but asks `authopen` for read-only access: `clone`
/// never writes to its source, so it never needs (or should request) the
/// read-write authorization a flash destination does.
pub(crate) fn open_device_read_only(drive: &Drive) -> Result<crate::target::BlockDevice> {
    use std::os::fd::AsRawFd;
    let file = crate::authopen::open(&drive.raw, false)?;
    // SAFETY: valid descriptor; F_NOCACHE takes an int flag.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    Ok(crate::target::BlockDevice::new(drive, file))
}

/// macOS mounts the new image's partitions as soon as it can; unmount them
/// again so the drive can be removed safely.
pub(crate) fn after_write(drive: &Drive) {
    if let Err(e) = diskutil(&["unmountDisk", &drive.device]) {
        tracing::debug!(%e, "unmounting after write");
    }
}

pub(crate) fn is_elevated() -> bool {
    // SAFETY: always safe to call.
    unsafe { libc::geteuid() == 0 }
}

fn diskutil(args: &[&str]) -> Result<()> {
    let output = std::process::Command::new("/usr/sbin/diskutil")
        .args(args)
        .output()
        .map_err(|e| EtcherError::io("running diskutil", e))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(EtcherError::new(
            ErrorCode::Io,
            format!(
                "diskutil {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bsd_parents() {
        assert_eq!(parent_bsd_name("disk3s1s1"), Some("disk3s1"));
        assert_eq!(parent_bsd_name("disk3s1"), Some("disk3"));
        assert_eq!(parent_bsd_name("disk3"), None);
        assert_eq!(parent_bsd_name("disks"), None);
    }
}
