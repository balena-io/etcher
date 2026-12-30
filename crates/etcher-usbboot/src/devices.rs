//! USB vendor/product ids and boot profile for a Raspberry Pi SoC waiting in
//! boot ROM mode.
//!
//! The vendor/product ids are ported from
//! `open_device_with_vid`/`open_device_with_serialno` in upstream
//! `raspberrypi/usbboot`'s `main.c` (<https://github.com/raspberrypi/usbboot>),
//! which recognise a device with inline `idVendor`/`idProduct` checks
//! rather than a table. The per-SoC boot profile (blob folder, second-stage
//! file name, step count) is ported from balena's
//! `node-raspberrypi-usbboot` (<https://github.com/balena-io-modules/node-raspberrypi-usbboot>),
//! which this crate's protocol/file-server logic otherwise follows closely
//! — see `protocol.rs`.

/// Broadcom, the vendor id every one of these devices reports.
pub const VENDOR_ID: u16 = 0x0a5c;

/// `iSerialNumber` value a device in boot ROM mode reports (waiting for its
/// second-stage loader). `node-raspberrypi-usbboot` checks for both 0 and
/// 3 here (comment: "cm: 0; cm4: 3").
pub const SERIAL_BOOT_ROM: [u8; 2] = [0, 3];

/// Whether `serial` (a device's `iSerialNumber` string descriptor index,
/// `None` meaning the device has none — treated the same as `0`) means
/// the device has re-enumerated past boot ROM mode and is now running its
/// second-stage loader.
///
/// Neither upstream source hardcodes the post-second-stage value: `main.c`
/// only ever tests for [`SERIAL_BOOT_ROM`] (`if serial == 0 || serial == 3:
/// send bootcode; else: serve files`), and `node-raspberrypi-usbboot`'s own
/// `attachDevice` is the same shape. Their comments mention `1` as the
/// value this takes on a CM3/CM1, but that's incidental, not a checked
/// constant — a CM4 has been observed reattaching with `4` instead. So this
/// matches upstream's actual logic: anything other than a boot-ROM serial.
pub fn is_second_stage_serial(serial: Option<u8>) -> bool {
    !SERIAL_BOOT_ROM.contains(&serial.unwrap_or(0))
}

/// The SoC a bare boot-ROM-mode device identifies as, by its USB product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Soc {
    /// Product id `0x2763` or `0x2764` (BCM2835/2836/2837 — the original Pi,
    /// Zero, and CM1/CM3 generation). `node-raspberrypi-usbboot` doesn't
    /// distinguish between the two either: both use the same blob folder,
    /// second-stage file name, and step count.
    Bcm283x,
    /// Product id `0x2711` (Compute Module 4 and others).
    Bcm2711,
    /// Product id `0x2712` (Compute Module 5 and others). Detected, but see
    /// [`BootProfile::blobs`] — this crate has no vendored blobs or
    /// boot-ROM/second-stage serial mapping ported for it yet (CM5's own
    /// boot path also differs: it reattaches via a Linux initramfs rather
    /// than the GPU firmware's own mass-storage-gadget mode).
    Bcm2712,
}

impl Soc {
    /// Matches a product id against a known boot-ROM-mode device, `None`
    /// for anything else (including a device that already re-enumerated
    /// past boot ROM mode).
    pub fn from_product_id(product_id: u16) -> Option<Self> {
        match product_id {
            0x2763 | 0x2764 => Some(Soc::Bcm283x),
            0x2711 => Some(Soc::Bcm2711),
            0x2712 => Some(Soc::Bcm2712),
            _ => None,
        }
    }

    /// The boot profile for this SoC, or `None` if this crate doesn't (yet)
    /// support booting it — still detected by [`crate::scan`], but
    /// [`crate::boot`] refuses it with [`etcher_core::ErrorCode::Unsupported`].
    pub fn profile(self) -> Option<BootProfile> {
        match self {
            Soc::Bcm283x => Some(BootProfile {
                blob_folder: "raspberrypi",
                second_stage_file: "bootcode.bin",
                last_step: 40,
            }),
            Soc::Bcm2711 => Some(BootProfile {
                blob_folder: "cm4",
                second_stage_file: "bootcode.bin",
                last_step: 10,
            }),
            Soc::Bcm2712 => None,
        }
    }
}

/// How to boot one SoC generation, ported from the `LAST_STEP`/boot-file
/// values `node-raspberrypi-usbboot` hardcodes per device class.
#[derive(Clone, Copy, Debug)]
pub struct BootProfile {
    /// Subdirectory of `blobs/` this SoC's files live under.
    pub blob_folder: &'static str,
    /// File name of the second-stage loader pushed directly over USB
    /// (as opposed to the files served afterwards on request).
    pub second_stage_file: &'static str,
    /// Step count at which this SoC's handshake is expected to finish
    /// (`node-raspberrypi-usbboot`'s `LAST_STEP`), used only to turn the
    /// in-progress step count into a 0.0..1.0 fraction for progress
    /// reporting — see `protocol.rs`'s module doc for why this crate
    /// can't observe the very last step (reattachment as mass storage)
    /// itself.
    pub last_step: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boot_rom_serials_are_not_second_stage() {
        assert!(!is_second_stage_serial(Some(0)));
        assert!(!is_second_stage_serial(Some(3)));
        assert!(!is_second_stage_serial(None));
    }

    #[test]
    fn any_other_serial_is_second_stage_including_a_cm4s_observed_4() {
        assert!(is_second_stage_serial(Some(1)));
        assert!(is_second_stage_serial(Some(4)));
        assert!(is_second_stage_serial(Some(255)));
    }

    #[test]
    fn recognises_every_known_boot_rom_product_id() {
        assert_eq!(Soc::from_product_id(0x2763), Some(Soc::Bcm283x));
        assert_eq!(Soc::from_product_id(0x2764), Some(Soc::Bcm283x));
        assert_eq!(Soc::from_product_id(0x2711), Some(Soc::Bcm2711));
        assert_eq!(Soc::from_product_id(0x2712), Some(Soc::Bcm2712));
    }

    #[test]
    fn rejects_anything_else() {
        // An ordinary USB stick's product id, and a device that already
        // re-enumerated past boot ROM mode, both have no match here.
        assert_eq!(Soc::from_product_id(0x0000), None);
        assert_eq!(Soc::from_product_id(0xffff), None);
    }

    #[test]
    fn only_bcm2712_has_no_boot_profile() {
        assert!(Soc::Bcm283x.profile().is_some());
        assert!(Soc::Bcm2711.profile().is_some());
        assert!(Soc::Bcm2712.profile().is_none());
    }
}
