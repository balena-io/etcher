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
    /// `None` only on Windows, for a device with no driver bound at all:
    /// nusb cannot see those (see [`driverless`]), so it was found through
    /// cfgmgr32 instead and cannot be opened until a driver is installed.
    pub(crate) info: Option<nusb::DeviceInfo>,
}

impl CmDevice {
    /// *(Windows)* True when no WinUSB driver is bound to this device, so
    /// [`crate::boot`] cannot open it until
    /// [`crate::install_winusb_driver`] has run — the check front ends use
    /// to decide whether to offer that (elevated) install first, rather
    /// than inferring it from [`crate::boot`]'s error after the fact.
    ///
    /// A device nusb could not see at all (no driver: the usual
    /// out-of-the-box case) needs one; so does one nusb sees with a driver
    /// other than WinUSB. `usbccgp` is the exception: a composite parent
    /// whose interfaces may each have WinUSB bound, which nusb can open —
    /// so it is left to [`crate::boot`] to report on, not reported as
    /// missing here (a false "missing" would mean a needless UAC prompt).
    #[cfg(windows)]
    pub fn needs_driver(&self) -> bool {
        !self
            .info
            .as_ref()
            .and_then(|i| i.driver())
            .is_some_and(|driver| {
                driver.eq_ignore_ascii_case("winusb") || driver.eq_ignore_ascii_case("usbccgp")
            })
    }
}

fn port_key_from(bus_id: &str, port_chain: &[u8]) -> String {
    format!("{bus_id}:{port_chain:?}")
}

fn port_key(info: &nusb::DeviceInfo) -> String {
    port_key_from(info.bus_id(), info.port_chain())
}

/// Scans currently attached USB devices for one in Raspberry Pi boot ROM
/// mode (`VENDOR_ID`, a product id from [`Soc::from_product_id`]).
///
/// Meant to be polled on its own interval, independently of and in
/// parallel with [`etcher_drives::list`] — a Compute Module may be plugged
/// in after a front end's drive list is already open, and once `usbboot`'s
/// handshake finishes the device stops showing up here and starts showing
/// up there instead.
///
/// On Windows this also reports boot-ROM devices with no driver bound at
/// all, which nusb's own enumeration misses (see [`driverless`]), with
/// [`CmDevice::needs_driver`] true.
pub fn scan() -> Result<Vec<CmDevice>> {
    let devices = nusb::list_devices()
        .wait()
        .map_err(|err| EtcherError::new(ErrorCode::Io, format!("listing USB devices: {err}")))?;

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut found: Vec<CmDevice> = devices
        .filter(|info| info.vendor_id() == devices::VENDOR_ID)
        .filter_map(|info| {
            let soc = Soc::from_product_id(info.product_id())?;
            Some(CmDevice {
                port_key: port_key(&info),
                soc,
                info: Some(info),
            })
        })
        .collect();

    #[cfg(windows)]
    for (port_key, soc) in driverless::list() {
        if !found.iter().any(|d| d.port_key == port_key) {
            found.push(CmDevice {
                port_key,
                soc,
                info: None,
            });
        }
    }
    Ok(found)
}

/// Parses the vendor/product id out of a USB device instance id
/// (`USB\VID_0A5C&PID_2711\<serial>`); `None` for anything else, including
/// an interface of a composite device (`USB\VID_…&PID_…&MI_01\…`).
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn parse_instance_id(id: &str) -> Option<(u16, u16)> {
    let rest = id
        .get(..8)?
        .eq_ignore_ascii_case("USB\\VID_")
        .then(|| &id[8..])?;
    let (vid, rest) = rest.split_at_checked(4)?;
    let rest = rest
        .get(..5)?
        .eq_ignore_ascii_case("&PID_")
        .then(|| &rest[5..])?;
    let (pid, rest) = rest.split_at_checked(4)?;
    if !rest.starts_with('\\') {
        return None;
    }
    Some((
        u16::from_str_radix(vid, 16).ok()?,
        u16::from_str_radix(pid, 16).ok()?,
    ))
}

/// The same `(bus_id, port_chain)` nusb's Windows backend derives from a
/// device's `DEVPKEY_Device_LocationPaths` (its `parse_location_path`,
/// mirrored here so a driverless device's port key matches the one nusb
/// reports for the same port once a driver is bound): everything up to
/// and including `#USBROOT(n)` is the bus, each following `#USB(n)` one
/// hop of the port chain.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn parse_location_path(s: &str) -> Option<(String, Vec<u8>)> {
    const USBROOT: &str = "#USBROOT(";
    let start = s.find(USBROOT)?;
    let close = s[start + USBROOT.len()..].find(')')?;
    let (bus, mut rest) = s.split_at(start + USBROOT.len() + close + 1);
    let mut chain = Vec::new();
    while let Some((_, next)) = rest.split_once("#USB(") {
        let (port, next) = next.split_once(')')?;
        chain.push(port.parse().ok()?);
        rest = next;
    }
    Some((bus.to_owned(), chain))
}

/// Boot-ROM devices with no driver bound, which nusb cannot list on
/// Windows: it enumerates through `GUID_DEVINTERFACE_USB_DEVICE`, and
/// Windows only enables a device's interfaces once a driver has started
/// it — a device with none (`CM_PROB_FAILED_INSTALL`, code 28, exactly a
/// fresh Compute Module on a machine that has never had a WinUSB driver for
/// it) has no enabled interface at all. Confirmed on real CM4 hardware:
/// with no driver package matching `PID_2711`, nusb never probed the
/// device while Device Manager showed it. cfgmgr32's present-device list
/// does include it, so this walks that instead.
#[cfg(windows)]
mod driverless {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW,
        CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL,
        CM_Locate_DevNodeW, CR_SUCCESS,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_LocationPaths, DEVPROP_TYPE_STRING_LIST, DEVPROPTYPE,
    };

    use super::{parse_instance_id, parse_location_path, port_key_from};
    use crate::devices::{self, Soc};

    /// `(port_key, soc)` for each present boot-ROM device. Best-effort: any
    /// failure just means nothing extra is reported, same as no device.
    pub(super) fn list() -> Vec<(String, Soc)> {
        device_ids()
            .into_iter()
            .filter_map(|id| {
                let (vid, pid) = parse_instance_id(&id)?;
                if vid != devices::VENDOR_ID {
                    return None;
                }
                let soc = Soc::from_product_id(pid)?;
                let (bus, chain) = location_paths(&id)
                    .iter()
                    .find_map(|p| parse_location_path(p))?;
                Some((port_key_from(&bus, &chain), soc))
            })
            .collect()
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Instance ids of every present devnode under the `USB` enumerator.
    fn device_ids() -> Vec<String> {
        let filter = wide("USB");
        let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
        // The list can grow between the size query and the fetch (a device
        // plugged in right then): retry a few times on a too-small buffer.
        for _ in 0..3 {
            let mut len = 0u32;
            // SAFETY: valid out-pointer and NUL-terminated filter.
            if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, filter.as_ptr(), flags) }
                != CR_SUCCESS
            {
                return Vec::new();
            }
            let mut buf = vec![0u16; len as usize];
            // SAFETY: `buf` is valid for `len` u16s.
            let cr =
                unsafe { CM_Get_Device_ID_ListW(filter.as_ptr(), buf.as_mut_ptr(), len, flags) };
            if cr == CR_SUCCESS {
                return split_multi_sz(&buf);
            }
        }
        Vec::new()
    }

    fn location_paths(instance_id: &str) -> Vec<String> {
        let id = wide(instance_id);
        let mut devinst = 0u32;
        // SAFETY: valid out-pointer and NUL-terminated id.
        if unsafe { CM_Locate_DevNodeW(&mut devinst, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
            != CR_SUCCESS
        {
            return Vec::new();
        }
        let mut prop_type: DEVPROPTYPE = 0;
        let mut size = 0u32;
        // SAFETY: size query: null buffer with zero size is the documented
        // way to learn the needed size (returns CR_BUFFER_SMALL).
        unsafe {
            CM_Get_DevNode_PropertyW(
                devinst,
                &DEVPKEY_Device_LocationPaths,
                &mut prop_type,
                std::ptr::null_mut(),
                &mut size,
                0,
            )
        };
        if size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; size.div_ceil(2) as usize];
        // SAFETY: `buf` holds at least `size` bytes.
        let cr = unsafe {
            CM_Get_DevNode_PropertyW(
                devinst,
                &DEVPKEY_Device_LocationPaths,
                &mut prop_type,
                buf.as_mut_ptr() as *mut u8,
                &mut size,
                0,
            )
        };
        if cr != CR_SUCCESS || prop_type != DEVPROP_TYPE_STRING_LIST {
            return Vec::new();
        }
        split_multi_sz(&buf)
    }

    fn split_multi_sz(buf: &[u16]) -> Vec<String> {
        buf.split(|c| *c == 0)
            .take_while(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_boot_rom_instance_id() {
        assert_eq!(
            parse_instance_id(r"USB\VID_0A5C&PID_2711\983F5D06"),
            Some((0x0a5c, 0x2711))
        );
        assert_eq!(
            parse_instance_id(r"usb\vid_0a5c&pid_2763\5&EAAA4C&0&4"),
            Some((0x0a5c, 0x2763))
        );
    }

    #[test]
    fn rejects_interfaces_and_other_ids() {
        assert_eq!(parse_instance_id(r"USB\VID_0A5C&PID_2711&MI_01\6&1"), None);
        assert_eq!(parse_instance_id(r"USB\ROOT_HUB30\4&1af88e2f&0&0"), None);
        assert_eq!(parse_instance_id(r"USBSTOR\Disk&Ven_RPi"), None);
        assert_eq!(parse_instance_id(r"USB\VID_0A5C"), None);
    }

    /// Same expectations as nusb's own `test_parse_location_path`, plus the
    /// exact location path the bot's CM4 reported, so the port key matches
    /// what nusb gives for the same port once a driver is bound.
    #[test]
    fn location_path_matches_nusbs_port_key() {
        assert_eq!(
            parse_location_path(
                "PCIROOT(0)#PCI(0201)#PCI(0000)#USBROOT(0)#USB(23)#USB(2)#USB(1)#USB(3)#USB(4)"
            ),
            Some((
                "PCIROOT(0)#PCI(0201)#PCI(0000)#USBROOT(0)".into(),
                vec![23, 2, 1, 3, 4]
            ))
        );
        let (bus, chain) = parse_location_path("PCIROOT(0)#PCI(1400)#USBROOT(0)#USB(10)").unwrap();
        assert_eq!(
            port_key_from(&bus, &chain),
            "PCIROOT(0)#PCI(1400)#USBROOT(0):[10]"
        );
        assert_eq!(parse_location_path("ACPI(_SB_)#ACPI(PCI0)"), None);
    }
}
