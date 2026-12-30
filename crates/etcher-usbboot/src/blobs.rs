//! The vendored firmware blobs (`blobs/`). Most are embedded into the
//! binary; the two legacy kernel images are fetched lazily instead — see
//! `fetch.rs`'s module doc for why and how.
//!
//! **Not Apache-2.0** — see `NOTICE`. Copied unmodified from balena's
//! `node-raspberrypi-usbboot` (<https://github.com/balena-io-modules/node-raspberrypi-usbboot>,
//! pinned to commit `fc9c60b95863af5044af596450e7a2399ebec2a5`), itself
//! "heavily based on" `raspberrypi/usbboot`. Every binary here was
//! verified against that repo's own reported git blob size (and, for the
//! two second-stage loaders actually pushed over the wire — the ones it
//! matters most to get byte-exact — the git blob SHA-1 too) before being
//! committed or, for the two lazily-fetched files, before their SHA-256
//! was pinned into `fetch::LAZY_BLOBS`.
//!
//! **`blobs/cm4/LICENSE` is an unverified inference, not a confirmed
//! fact** — upstream's `blobs/cm4/` ships no license file of its own at
//! all. `blobs/raspberrypi/LICENSE` (Broadcom 2006 / Raspberry Pi
//! Trading 2015) covers the legacy blobs correctly, since upstream ships
//! it right there; for `cm4/`, this crate instead copied in the newer
//! `blobs/rpi5/LICENSE.firmware` (Raspberry Pi Ltd 2019-2026) on the
//! reasoning that BCM2711 (2019) fits that later license's date range
//! better than the 2006/2015 one — both texts carry the same practical
//! restriction (binary-only, unmodified, Raspberry-Pi-use-only), so this
//! doesn't change what's permitted, but it IS a guess about which
//! upstream copyright notice is the accurate one to reproduce. Confirm
//! with Raspberry Pi/balena before relying on this for anything legal.

use etcher_core::Result;

use crate::fetch::{self, LAZY_BLOBS};
use crate::protocol::Blobs;

/// Legacy BCM2835/2836/2837 (the original Pi, Zero, CM1/CM3 generation).
/// `kernel.img`/`kernel7.img` aren't here — see [`BlobSet::get`].
mod raspberrypi {
    pub const BOOTCODE_BIN: &[u8] = include_bytes!("../blobs/raspberrypi/bootcode.bin");
    pub const START_CD_ELF: &[u8] = include_bytes!("../blobs/raspberrypi/start_cd.elf");
    pub const FIXUP_CD_DAT: &[u8] = include_bytes!("../blobs/raspberrypi/fixup_cd.dat");
    pub const CONFIG_TXT: &[u8] = include_bytes!("../blobs/raspberrypi/config.txt");
    pub const BCM2708_RPI_0_W_DTB: &[u8] =
        include_bytes!("../blobs/raspberrypi/bcm2708-rpi-0-w.dtb");
    pub const BCM2708_RPI_B_DTB: &[u8] = include_bytes!("../blobs/raspberrypi/bcm2708-rpi-b.dtb");
    pub const BCM2708_RPI_B_PLUS_DTB: &[u8] =
        include_bytes!("../blobs/raspberrypi/bcm2708-rpi-b-plus.dtb");
    pub const BCM2708_RPI_CM_DTB: &[u8] = include_bytes!("../blobs/raspberrypi/bcm2708-rpi-cm.dtb");
    pub const BCM2709_RPI_2_B_DTB: &[u8] =
        include_bytes!("../blobs/raspberrypi/bcm2709-rpi-2-b.dtb");
    pub const BCM2710_RPI_3_B_DTB: &[u8] =
        include_bytes!("../blobs/raspberrypi/bcm2710-rpi-3-b.dtb");
    pub const BCM2710_RPI_3_B_PLUS_DTB: &[u8] =
        include_bytes!("../blobs/raspberrypi/bcm2710-rpi-3-b-plus.dtb");
    pub const BCM2710_RPI_CM3_DTB: &[u8] =
        include_bytes!("../blobs/raspberrypi/bcm2710-rpi-cm3.dtb");
    pub const DWC2_DTBO: &[u8] = include_bytes!("../blobs/raspberrypi/overlays/dwc2.dtbo");
}

/// Compute Module 4 (BCM2711).
mod cm4 {
    pub const BOOTCODE_BIN: &[u8] = include_bytes!("../blobs/cm4/bootcode.bin");
    pub const START4_ELF: &[u8] = include_bytes!("../blobs/cm4/start4.elf");
}

/// Serves one SoC generation's vendored files by the exact name its
/// second-stage loader requests them under.
pub struct BlobSet {
    folder: &'static str,
}

impl BlobSet {
    pub fn new(folder: &'static str) -> Self {
        Self { folder }
    }
}

impl Blobs for BlobSet {
    fn get(&self, filename: &str) -> Result<Option<Vec<u8>>> {
        if let Some(lazy) = LAZY_BLOBS
            .iter()
            .find(|b| b.folder == self.folder && b.filename == filename)
        {
            return Ok(Some(fetch::fetch(lazy)?));
        }
        let embedded: Option<&'static [u8]> = match (self.folder, filename) {
            ("raspberrypi", "bootcode.bin") => Some(raspberrypi::BOOTCODE_BIN),
            ("raspberrypi", "start_cd.elf") => Some(raspberrypi::START_CD_ELF),
            ("raspberrypi", "fixup_cd.dat") => Some(raspberrypi::FIXUP_CD_DAT),
            ("raspberrypi", "config.txt") => Some(raspberrypi::CONFIG_TXT),
            ("raspberrypi", "bcm2708-rpi-0-w.dtb") => Some(raspberrypi::BCM2708_RPI_0_W_DTB),
            ("raspberrypi", "bcm2708-rpi-b.dtb") => Some(raspberrypi::BCM2708_RPI_B_DTB),
            ("raspberrypi", "bcm2708-rpi-b-plus.dtb") => Some(raspberrypi::BCM2708_RPI_B_PLUS_DTB),
            ("raspberrypi", "bcm2708-rpi-cm.dtb") => Some(raspberrypi::BCM2708_RPI_CM_DTB),
            ("raspberrypi", "bcm2709-rpi-2-b.dtb") => Some(raspberrypi::BCM2709_RPI_2_B_DTB),
            ("raspberrypi", "bcm2710-rpi-3-b.dtb") => Some(raspberrypi::BCM2710_RPI_3_B_DTB),
            ("raspberrypi", "bcm2710-rpi-3-b-plus.dtb") => {
                Some(raspberrypi::BCM2710_RPI_3_B_PLUS_DTB)
            }
            ("raspberrypi", "bcm2710-rpi-cm3.dtb") => Some(raspberrypi::BCM2710_RPI_CM3_DTB),
            ("raspberrypi", "overlays/dwc2.dtbo") => Some(raspberrypi::DWC2_DTBO),
            ("cm4", "bootcode.bin") => Some(cm4::BOOTCODE_BIN),
            ("cm4", "start4.elf") => Some(cm4::START4_ELF),
            _ => None,
        };
        Ok(embedded.map(|data| data.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_the_second_stage_loader_for_each_supported_folder() {
        assert_eq!(
            BlobSet::new("raspberrypi").get("bootcode.bin").unwrap(),
            Some(raspberrypi::BOOTCODE_BIN.to_vec())
        );
        assert_eq!(
            BlobSet::new("cm4").get("bootcode.bin").unwrap(),
            Some(cm4::BOOTCODE_BIN.to_vec())
        );
    }

    #[test]
    fn an_unknown_file_or_folder_is_not_found() {
        assert_eq!(
            BlobSet::new("raspberrypi").get("nonexistent.bin").unwrap(),
            None
        );
        assert_eq!(BlobSet::new("rpi5").get("bootcode5.bin").unwrap(), None);
    }

    #[test]
    fn the_two_second_stage_loaders_are_non_empty_and_distinct() {
        assert!(!raspberrypi::BOOTCODE_BIN.is_empty());
        assert!(!cm4::BOOTCODE_BIN.is_empty());
        assert_ne!(raspberrypi::BOOTCODE_BIN, cm4::BOOTCODE_BIN);
    }

    #[test]
    fn the_two_kernel_images_are_routed_to_the_lazy_fetcher_not_embedded() {
        // Confirms they're not silently missing from BlobSet::get's match
        // arms — they're handled by the LAZY_BLOBS check before it, which
        // this test doesn't exercise over the network (no assertion on
        // the result, just that the lookup recognises the filename as
        // "handled elsewhere" rather than falling through to `None`
        // outright would require network access this test suite doesn't
        // have; see fetch.rs's own tests for what's checked without one).
        assert!(
            LAZY_BLOBS
                .iter()
                .any(|b| b.folder == "raspberrypi" && b.filename == "kernel.img")
        );
        assert!(
            LAZY_BLOBS
                .iter()
                .any(|b| b.folder == "raspberrypi" && b.filename == "kernel7.img")
        );
    }
}
