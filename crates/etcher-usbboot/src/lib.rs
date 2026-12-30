//! Raspberry Pi `usbboot`.
//!
//! A Compute Module (CM1/CM3/CM3+/CM4; CM5 detected but not yet
//! supported, see [`Soc::Bcm2712`]) with no bootloader programmed into
//! its own storage enumerates over USB as a bare SoC in boot ROM mode —
//! not yet a mass-storage or block device, so [`etcher_drives::list`]
//! never sees it. The `usbboot` protocol pushes a second-stage loader
//! (`bootcode.bin`/`bootcode4.bin`), waits for the SoC to re-enumerate,
//! then serves whatever files it asks for by name (`start_cd.elf`,
//! `start4.elf`, device-tree blobs, …) until it has enough to expose its
//! eMMC/SD as a USB mass-storage device. Only after that handshake
//! finishes does it become an ordinary drive, indistinguishable from any
//! other USB stick.
//!
//! This crate is a *precondition*, not a drive type: [`scan`] finds bare
//! SoCs by USB vendor/product id, independently of and in parallel with
//! normal drive enumeration (the Compute Module may be plugged in after a
//! front end's drive list is already open). Front ends poll both and show
//! the union; a device drops out of [`scan`]'s results and shows up in
//! [`etcher_drives::list`] instead once [`boot`] finishes.
//!
//! Protocol and orchestration ([`protocol`], [`boot`], [`transport`])
//! ported from balena's
//! [`node-raspberrypi-usbboot`](https://github.com/balena-io-modules/node-raspberrypi-usbboot)
//! (Apache-2.0), itself "heavily based on" Raspberry Pi's own
//! [`usbboot`](https://github.com/raspberrypi/usbboot) (also Apache-2.0).
//!
//! **The firmware blobs it pushes/serves ([`blobs`]) are NOT Apache-2.0**
//! — see that module's doc and `NOTICE`. Most are embedded in the
//! binary; the two legacy kernel images (~27 MiB together) are instead
//! fetched over the network on first use and cached — see [`fetch`]'s
//! module doc for why.

mod blobs;
mod boot;
mod devices;
mod fetch;
mod protocol;
mod scan;
mod transport;
#[cfg(windows)]
mod windows_driver;

pub use boot::{BootState, boot};
pub use devices::{BootProfile, Soc};
pub use scan::{CmDevice, scan};
#[cfg(windows)]
pub use windows_driver::{bundled_driver_available, install_winusb_driver, write_unsigned_catalog};
