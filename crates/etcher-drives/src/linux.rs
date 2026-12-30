//! Linux drive listing from `lsblk --json`, as `drivelist` does on Linux.
//! Handles both newer lsblk (typed JSON) and older lsblk (everything as strings).

use etcher_core::{ErrorCode, EtcherError, Result};
use serde_json::Value;

use crate::{Drive, Mountpoint};

#[cfg(target_os = "linux")]
const COLUMNS: &str = "NAME,TYPE,SIZE,MODEL,VENDOR,TRAN,RM,HOTPLUG,RO,LOG-SEC,MOUNTPOINT,LABEL";

/// Mountpoints that mark the drive the running system uses.
const SYSTEM_MOUNTS: &[&str] = &[
    "/",
    "/boot",
    "/boot/efi",
    "/boot/firmware",
    "/usr",
    "/var",
    "/home",
    "[SWAP]",
];

#[cfg(target_os = "linux")]
pub(crate) fn list() -> Result<Vec<Drive>> {
    let output = std::process::Command::new("lsblk")
        .args(["--json", "--bytes", "--paths", "--output", COLUMNS])
        .output()
        .map_err(|e| EtcherError::io("running lsblk", e))?;
    if !output.status.success() {
        return Err(EtcherError::new(
            ErrorCode::Io,
            format!(
                "lsblk failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    parse(&output.stdout)
}

pub(crate) fn parse(json: &[u8]) -> Result<Vec<Drive>> {
    let root: Value = serde_json::from_slice(json)
        .map_err(|e| EtcherError::new(ErrorCode::Io, format!("parsing lsblk output: {e}")))?;
    let devices = root["blockdevices"].as_array().cloned().unwrap_or_default();
    Ok(devices.iter().filter_map(to_drive).collect())
}

/// Nothing to hold on Linux: unmounting is enough, and `O_EXCL` makes the
/// kernel refuse the open if anything still has the device mounted.
#[cfg(target_os = "linux")]
pub(crate) struct Prepared;

#[cfg(target_os = "linux")]
pub(crate) fn prepare_for_write(drive: &Drive) -> Result<Prepared> {
    unmount_all(&drive.device)?;
    Ok(Prepared)
}

/// Unmounts every filesystem on the drive, deepest mountpoints first.
#[cfg(target_os = "linux")]
fn unmount_all(device: &str) -> Result<()> {
    let Some(current) = list()?.into_iter().find(|d| d.device == device) else {
        return Ok(()); // Gone: nothing mounted.
    };
    let mut paths: Vec<String> = current
        .mountpoints
        .into_iter()
        .map(|m| m.path)
        .filter(|p| p != "[SWAP]")
        .collect();
    paths.sort_by_key(|p| std::cmp::Reverse(p.len()));
    for path in paths {
        umount(&path).map_err(|e| EtcherError::io(format!("unmounting {path}"), e))?;
    }
    Ok(())
}

/// `umount2`, falling back to a lazy unmount if the filesystem is busy
/// (Etcher's mountutils does the same).
#[cfg(target_os = "linux")]
fn umount(path: &str) -> std::io::Result<()> {
    let c = std::ffi::CString::new(path).map_err(std::io::Error::other)?;
    // SAFETY: valid NUL-terminated path.
    if unsafe { libc::umount2(c.as_ptr(), 0) } == 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EBUSY) {
        // SAFETY: as above.
        if unsafe { libc::umount2(c.as_ptr(), libc::MNT_DETACH) } == 0 {
            return Ok(());
        }
        return Err(std::io::Error::last_os_error());
    }
    Err(err)
}

/// Opens the device unbuffered (`O_DIRECT`) and exclusively (`O_EXCL`).
#[cfg(target_os = "linux")]
pub(crate) fn open_device(drive: &Drive) -> Result<crate::target::BlockDevice> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_DIRECT | libc::O_EXCL)
        .open(&drive.raw)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => EtcherError::new(
                ErrorCode::Precondition,
                format!("opening {} needs root (run with sudo)", drive.raw),
            ),
            std::io::ErrorKind::ResourceBusy => EtcherError::new(
                ErrorCode::Io,
                format!(
                    "{} is in use (mounted or swap?); close anything using it and try again",
                    drive.raw
                ),
            ),
            _ => EtcherError::io(format!("opening {}", drive.raw), e),
        })?;
    Ok(crate::target::BlockDevice::new(drive, file))
}

/// Opens the device unbuffered (`O_DIRECT`) but without `O_EXCL`: a clone
/// source may still be mounted (reading it doesn't need exclusive access
/// the way writing does, and `O_EXCL` would simply fail against a mounted
/// block device).
#[cfg(target_os = "linux")]
pub(crate) fn open_device_read_only(drive: &Drive) -> Result<crate::target::BlockDevice> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECT)
        .open(&drive.raw)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => EtcherError::new(
                ErrorCode::Precondition,
                format!("opening {} needs root (run with sudo)", drive.raw),
            ),
            _ => EtcherError::io(format!("opening {}", drive.raw), e),
        })?;
    Ok(crate::target::BlockDevice::new(drive, file))
}

/// Asks the kernel to re-read the new partition table, then unmounts
/// anything a desktop automounter mounted from it.
#[cfg(target_os = "linux")]
pub(crate) fn after_write(drive: &Drive) {
    use std::os::fd::AsRawFd;
    /// `_IO(0x12, 95)` from `<linux/fs.h>`.
    const BLKRRPART: libc::c_ulong = 0x125f;
    if let Ok(file) = std::fs::File::open(&drive.raw) {
        // SAFETY: valid descriptor; BLKRRPART takes no argument.
        unsafe { libc::ioctl(file.as_raw_fd(), BLKRRPART as _) };
    }
    if let Err(e) = unmount_all(&drive.device) {
        tracing::debug!(%e, "unmounting after write");
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn is_elevated() -> bool {
    // SAFETY: always safe to call.
    unsafe { libc::geteuid() == 0 }
}

fn to_drive(dev: &Value) -> Option<Drive> {
    let name = str_field(dev, "name")?;
    let kind = str_field(dev, "type").unwrap_or_default();
    // `loop` is let through (and picked up as virtual below, by name prefix)
    // so `ETCHER_ALLOW_VIRTUAL_DRIVES` (crates/etcher-drives/src/lib.rs) can
    // surface a `losetup`-attached test device the same way `hdiutil`-attached
    // images are surfaced on macOS; rom, raid etc. stay unsupported.
    if kind != "disk" && kind != "loop" {
        return None;
    }
    let tran = str_field(dev, "tran").filter(|s| !s.is_empty());
    let removable = bool_field(dev, "rm");
    let hotplug = bool_field(dev, "hotplug");
    let is_usb = tran.as_deref() == Some("usb");
    let is_card = tran.as_deref() == Some("mmc") || name.starts_with("/dev/mmcblk");
    let is_virtual = ["/dev/loop", "/dev/ram", "/dev/zram", "/dev/nbd"]
        .iter()
        .any(|p| name.starts_with(p));

    let mut mountpoints = Vec::new();
    collect_mounts(dev, &mut mountpoints);
    let has_system_mount = mountpoints
        .iter()
        .any(|m| SYSTEM_MOUNTS.contains(&m.path.as_str()));

    let description = [str_field(dev, "vendor"), str_field(dev, "model")]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        // Virtio disks report a PCI vendor ID (e.g. `0x1af4`) instead of a name.
        .filter(|s| !s.is_empty() && !s.starts_with("0x"))
        .collect::<Vec<_>>()
        .join(" ");

    Some(Drive {
        raw: name.clone(),
        description: if description.is_empty() {
            name.clone()
        } else {
            description
        },
        size: u64_field(dev, "size").unwrap_or(0),
        block_size: u64_field(dev, "log-sec").unwrap_or(512) as u32,
        bus_type: tran.map(|t| t.to_uppercase()),
        // The "not removable, so probably the system disk" heuristic has no
        // meaning for a virtual drive (there's no meaningful "bus" to ask),
        // but an actual system mount still counts: a zram swap device or an
        // nbd-backed root is virtual too, and must not lose that protection
        // just because `ETCHER_ALLOW_VIRTUAL_DRIVES` makes virtual drives
        // visible at all.
        is_system: has_system_mount || !(is_virtual || removable || hotplug || is_usb || is_card),
        is_read_only: bool_field(dev, "ro"),
        is_removable: removable || hotplug,
        is_usb,
        is_card,
        is_virtual,
        mountpoints,
        usb_port: usb_port_for_block_device(&name),
        device: name,
    })
}

fn collect_mounts(dev: &Value, out: &mut Vec<Mountpoint>) {
    if let Some(path) = str_field(dev, "mountpoint").filter(|s| !s.is_empty()) {
        out.push(Mountpoint {
            path,
            label: str_field(dev, "label").filter(|s| !s.is_empty()),
        });
    }
    for child in dev["children"].as_array().into_iter().flatten() {
        collect_mounts(child, out);
    }
}

fn str_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

fn u64_field(v: &Value, key: &str) -> Option<u64> {
    match v.get(key)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn bool_field(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "1",
        Some(Value::Number(n)) => n.as_u64() == Some(1),
        _ => false,
    }
}

/// Formats the same `"{bus_id}:{port_chain:?}"` key
/// `etcher_usbboot::scan`'s (private) `port_key_from` would compute for
/// a device at this USB port, given the sysfs `busnum`/`devpath`
/// attribute contents nusb itself reads (see nusb's own
/// `probe_device`). The two crates don't depend on each other, so this
/// is a deliberate duplication, pinned in sync by this module's own
/// test against a literal fixture copied from
/// `etcher_usbboot::scan::tests::location_path_matches_nusbs_port_key`'s
/// Windows-side check of the same format.
fn usb_port_key(busnum: &str, devpath: &str) -> Option<String> {
    let busnum: u8 = busnum.trim().parse().ok()?;
    let devpath = devpath.trim();
    let port_chain: Vec<u8> = if devpath.is_empty() || devpath == "0" {
        // A root hub itself (not a real "port" a device plugs into) has
        // no devpath, and reports "0" when it does appear — same check
        // nusb's own probe_device makes.
        Vec::new()
    } else {
        devpath
            .split('.')
            .map(|v| v.parse().ok())
            .collect::<Option<Vec<u8>>>()?
    };
    Some(format!("{busnum:03}:{port_chain:?}"))
}

/// Walks up from a block device's sysfs class entry
/// (`/sys/class/block/<name>`) looking for the ancestor directory that is
/// the USB device node itself — the one with both `busnum` and `devpath`
/// attributes, a few levels above the `block/<name>` entry through the
/// SCSI host/target/block chain a USB mass-storage device sits behind.
/// `None` for anything not behind a USB port (most of this function's
/// callers: an internal SATA/NVMe disk has no such ancestor at all), or
/// if sysfs can't be read for any reason — best-effort, matching
/// `usb_port`'s own doc.
#[cfg(target_os = "linux")]
fn usb_port_for_block_device(device: &str) -> Option<String> {
    let basename = device.rsplit('/').next()?;
    let real = std::fs::canonicalize(format!("/sys/class/block/{basename}")).ok()?;
    let mut dir: &std::path::Path = &real;
    loop {
        let busnum = std::fs::read_to_string(dir.join("busnum")).ok();
        let devpath = std::fs::read_to_string(dir.join("devpath")).ok();
        if let (Some(busnum), Some(devpath)) = (busnum, devpath) {
            return usb_port_key(&busnum, &devpath);
        }
        dir = dir.parent()?;
    }
}

#[cfg(not(target_os = "linux"))]
fn usb_port_for_block_device(_device: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_port_key_matches_the_format_nusb_and_scan_rs_use() {
        // Same literal expectation as
        // etcher_usbboot::scan::tests::location_path_matches_nusbs_port_key's
        // `"PCIROOT(0)#PCI(1400)#USBROOT(0):[10]"` check: `"{bus_id}:{port_chain:?}"`.
        assert_eq!(usb_port_key("1", "2.1"), Some("001:[2, 1]".to_string()));
        assert_eq!(usb_port_key("1", "0"), Some("001:[]".to_string()));
        assert_eq!(usb_port_key("1", ""), Some("001:[]".to_string()));
        assert_eq!(usb_port_key("not-a-number", "2.1"), None);
        assert_eq!(usb_port_key("1", "2.x"), None);
    }

    #[test]
    fn parses_typed_lsblk() {
        let json = br#"{"blockdevices": [
          {"name":"/dev/sda","type":"disk","size":512110190592,"model":"Samsung SSD 860","vendor":"ATA     ","tran":"sata","rm":false,"hotplug":false,"ro":false,"log-sec":512,"mountpoint":null,"label":null,
           "children":[{"name":"/dev/sda1","type":"part","size":536870912,"mountpoint":"/boot/efi","label":null},
                       {"name":"/dev/sda2","type":"part","size":511571771392,"mountpoint":"/","label":null}]},
          {"name":"/dev/sdb","type":"disk","size":31914983424,"model":"Ultra","vendor":"SanDisk ","tran":"usb","rm":true,"hotplug":true,"ro":false,"log-sec":512,"mountpoint":null,"label":null,
           "children":[{"name":"/dev/sdb1","type":"part","size":31913934848,"mountpoint":"/media/user/USB","label":"USB"}]},
          {"name":"/dev/loop0","type":"loop","size":4096,"mountpoint":"/snap/x","label":null}
        ]}"#;
        let drives = parse(json).unwrap();
        // `loop0` is now parsed too (see `to_drive`'s doc comment on why):
        // `lib.rs::list()`'s `ETCHER_ALLOW_VIRTUAL_DRIVES`-gated filter, not
        // this raw parse, is what normally keeps it out of a real listing.
        assert_eq!(drives.len(), 3);
        let (sda, sdb, loop0) = (&drives[0], &drives[1], &drives[2]);
        assert!(sda.is_system);
        assert_eq!(sda.description, "ATA Samsung SSD 860");
        assert_eq!(sda.mountpoints.len(), 2);
        assert!(!sdb.is_system && sdb.is_usb && sdb.is_removable);
        assert_eq!(sdb.size, 31_914_983_424);
        assert_eq!(sdb.mountpoints[0].label.as_deref(), Some("USB"));
        assert_eq!(sdb.bus_type.as_deref(), Some("USB"));
        assert!(loop0.is_virtual);
        assert!(
            !loop0.is_system,
            "a virtual drive is never a system drive, even unmounted and non-removable"
        );
    }

    #[test]
    fn virtio_vendor_id_is_not_a_name() {
        let json = br#"{"blockdevices": [
          {"name":"/dev/vda","type":"disk","size":1099511627776,"model":null,"vendor":"0x1af4","tran":null,"rm":false,"hotplug":false,"ro":false,"log-sec":512,"mountpoint":null,"label":null}
        ]}"#;
        assert_eq!(parse(json).unwrap()[0].description, "/dev/vda");
    }

    #[test]
    fn parses_old_string_lsblk() {
        let json = br#"{"blockdevices": [
          {"name":"/dev/mmcblk0","type":"disk","size":"15931539456","model":null,"vendor":null,"tran":null,"rm":"0","hotplug":"0","ro":"0","log-sec":"512","mountpoint":null,"label":null}
        ]}"#;
        let drives = parse(json).unwrap();
        assert_eq!(drives[0].size, 15_931_539_456);
        assert!(drives[0].is_card);
        assert!(
            !drives[0].is_system,
            "an SD card without system mounts is a target"
        );
    }

    #[test]
    fn a_mounted_virtual_drive_still_counts_as_a_system_drive() {
        // zram reports `type: disk` (unlike loop's `type: loop`), so it
        // reaches `to_drive` either way; `/dev/zram0` makes it virtual by
        // name. A real swap zram device, or an nbd-backed root, must not
        // lose system-drive protection just because it's virtual.
        let json = br#"{"blockdevices": [
          {"name":"/dev/zram0","type":"disk","size":2147483648,"model":null,"vendor":null,"tran":null,"rm":false,"hotplug":false,"ro":false,"log-sec":4096,"mountpoint":"[SWAP]","label":null}
        ]}"#;
        let drives = parse(json).unwrap();
        assert!(drives[0].is_virtual);
        assert!(
            drives[0].is_system,
            "a mounted (swap) virtual drive is still a system drive"
        );
    }
}
