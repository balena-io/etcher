//! Embeds a release-time-signed WinUSB driver package when the release
//! pipeline provides one; see `src/windows_driver.rs`'s own doc comment.

fn main() {
    println!("cargo:rerun-if-env-changed=ETCHER_USBBOOT_DRIVER_DIR");
    println!("cargo:rustc-check-cfg=cfg(signed_usbboot_driver)");

    let dir = std::env::var("ETCHER_USBBOOT_DRIVER_DIR").unwrap_or_default();
    if dir.is_empty() {
        return;
    }
    let dir = std::path::Path::new(&dir);
    let inf = dir.join("raspberrypi_usbboot.inf");
    let cat = dir.join("raspberrypi_usbboot.cat");
    for f in [&inf, &cat] {
        if !f.exists() {
            panic!(
                "ETCHER_USBBOOT_DRIVER_DIR is set but {} is missing — a release build must not \
                 silently ship without the signed usbboot driver package",
                f.display()
            );
        }
    }

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo");
    std::fs::copy(
        &inf,
        std::path::Path::new(&out_dir).join("raspberrypi_usbboot.inf"),
    )
    .expect("copying the signed INF into OUT_DIR");
    std::fs::copy(
        &cat,
        std::path::Path::new(&out_dir).join("raspberrypi_usbboot.cat"),
    )
    .expect("copying the signed catalog into OUT_DIR");
    println!("cargo:rerun-if-changed={}", inf.display());
    println!("cargo:rerun-if-changed={}", cat.display());
    println!("cargo:rustc-cfg=signed_usbboot_driver");
}
