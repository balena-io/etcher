//! A real end-to-end flash test on macOS: creates a small raw disk image,
//! attaches it with `hdiutil` as a virtual block device, then runs a real
//! `etcher flash` against it exactly as a user would against a USB stick —
//! the admin prompt aside, this is the first automated test to drive the
//! actual macOS write path (`authopen`, unmount, `DKIOCSYNCHRONIZE`, verify)
//! instead of a plain file or an in-memory target.
//!
//! `etcher_drives::list()`/`find()` normally skip `hdiutil`-attached images
//! as "virtual" (see `crates/etcher-drives/src/lib.rs`), so this test sets
//! `ETCHER_ALLOW_VIRTUAL_DRIVES=1` for the `etcher` process it spawns, which
//! is the one thing that exists purely to make this kind of test possible.
//!
//! Opt-in: needs a real macOS host with `hdiutil` (not CI, and not the
//! Claude Code sandbox — `hdiutil attach` needs DiskArbitration/IOKit, which
//! the sandbox blocks).
//! ```sh
//! cargo test -p etcher-cli --test e2e_macos_flash -- --ignored
//! ```

#![cfg(target_os = "macos")]

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

fn etcher(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_etcher"))
        .args(args)
        .env("ETCHER_ALLOW_VIRTUAL_DRIVES", "1")
        // Agents run without a TTY: nothing may prompt.
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A block device backed by a temp raw disk image, attached with `hdiutil`
/// and detached on drop so a failing assertion still cleans it up.
struct VirtualDrive {
    device: String, // "/dev/diskN"
    _backing: tempfile::TempPath,
}

impl VirtualDrive {
    fn create(size_bytes: u64) -> Self {
        let backing = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        std::fs::File::create(&backing)
            .unwrap()
            .set_len(size_bytes)
            .unwrap();

        let output = Command::new("hdiutil")
            .args([
                "attach",
                "-nomount",
                "-imagekey",
                "diskimage-class=CRawDiskImage",
                backing.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "hdiutil attach failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let device = stdout
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().next())
            .unwrap_or_else(|| panic!("hdiutil attach printed no device path: {stdout:?}"))
            .to_string();
        assert!(
            device.starts_with("/dev/disk"),
            "unexpected hdiutil attach output: {stdout:?}"
        );
        Self {
            device,
            _backing: backing,
        }
    }

    fn raw(&self) -> String {
        self.device.replacen("/dev/disk", "/dev/rdisk", 1)
    }
}

impl Drop for VirtualDrive {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil")
            .args(["detach", &self.device])
            .output();
    }
}

#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn flash_a_real_virtual_drive() {
    let fixture_image = fixture("images/etcher-test.img");
    let fixture_bytes = std::fs::read(&fixture_image).unwrap();
    // A few MiB of headroom over the 5 MiB fixture image.
    let drive = VirtualDrive::create(16 * 1024 * 1024);

    let output = etcher(&[
        "--json",
        "flash",
        fixture_image.to_str().unwrap(),
        "--to",
        &drive.device,
        "--yes",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    // Independent check from outside the process: etcher's own flash already
    // verifies by reading back as it writes, so re-read the raw device here
    // too and compare against the fixture. The raw device needs reads in
    // sector-sized chunks; `read_to_end`'s small initial buffer growth (e.g.
    // 32 bytes) isn't a multiple of the sector size and fails with EINVAL, so
    // read into a single buffer already sized to the whole fixture instead.
    let mut written = vec![0u8; fixture_bytes.len()];
    std::fs::File::open(drive.raw())
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(written, fixture_bytes);
}
