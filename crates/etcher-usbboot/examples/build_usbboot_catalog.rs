//! Writes the unsigned WinUSB driver package for the release pipeline to
//! sign; see `src/windows_driver.rs`'s own doc comment. Kept as a small,
//! fast-compiling example rather than a CLI subcommand so the release
//! workflow doesn't need to build `etcher-cli` (with its GUI/TUI
//! dependencies) just to get this.

#[cfg(windows)]
fn main() {
    let out_dir = std::env::args_os()
        .nth(1)
        .expect("usage: build_usbboot_catalog <out-dir>");
    etcher_usbboot::write_unsigned_catalog(std::path::Path::new(&out_dir))
        .expect("building the unsigned usbboot driver catalog");
}

#[cfg(not(windows))]
fn main() {
    panic!("build_usbboot_catalog is Windows-only");
}
