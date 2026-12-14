//! Real-hardware e2e coverage for the GUI's "Clone drive" button
//! (`App::begin_clone_in_process`, see `mod.rs`'s "Clone drive wired up"
//! note), parallel to `tests/e2e_macos_flash.rs`'s CLI-level `etcher clone`
//! tests but driving the GUI's own code path directly instead of spawning
//! the binary. That path was, until this file, the one part of this
//! session's clone work with no test coverage beyond `cargo
//! check`/`clippy` — flagged explicitly as such in `mod.rs`'s module doc.
//!
//! **Run and passing (2026-12-11, the user's own run):** both tests below
//! confirm the macOS in-process path (clone-to-file and clone-to-drive)
//! against a real `hdiutil`-attached virtual drive. Still not a real
//! physical USB stick/SD card, and the Linux/Windows elevated-helper clone
//! path (either destination kind) has no run at all yet.
//!
//! Why a separate file instead of adding to `tests/e2e_macos_flash.rs`:
//! that file is a `tests/` integration test, a separate binary with no
//! access to this crate's internals (`etcher-cli` has no library target —
//! confirmed in `CLAUDE.md` — so an integration test can only spawn the
//! compiled `etcher` binary and inspect its exit code/stdout, never call
//! `App::begin_clone_in_process` directly). A unit test module nested
//! under `gui` (like this one, `snapshot_tests`, `pixel_tests` and
//! `layout_tests` already are) can, since Rust's privacy rules give a
//! child module access to its ancestors' private items.
//!
//! Opt-in, same reasoning as `tests/e2e_macos_flash.rs`: needs a real
//! macOS host with `hdiutil` (not CI, and not the Claude Code sandbox,
//! which blocks the DiskArbitration/IOKit calls `hdiutil attach` needs).
//! ```sh
//! cargo test -p etcher-cli --features gui --bin etcher -- --ignored gui::e2e_macos_clone_tests
//! ```

#![cfg(target_os = "macos")]

use std::io::Read;
use std::process::Command;
use std::time::{Duration, Instant};

use super::*;

/// A block device backed by a temp raw disk image, attached with `hdiutil`
/// and detached on drop. Deliberately a near-duplicate of
/// `tests/e2e_macos_flash.rs`'s own `VirtualDrive`, not a shared helper —
/// that file is a separate `tests/` integration-test binary with no way to
/// share code with this one (a unit test module compiled into the `etcher`
/// binary itself) without a new library crate neither currently needs for
/// anything else.
struct VirtualDrive {
    device: String, // "/dev/diskN"
    _backing: tempfile::TempPath,
}

impl VirtualDrive {
    /// The backing file starts with `content` already written (zero-padded
    /// out to `size_bytes`), so cloning *from* it has something
    /// recognisable to read back out.
    fn create_with_content(content: &[u8], size_bytes: u64) -> Self {
        assert!(content.len() as u64 <= size_bytes);
        let backing = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        std::fs::write(&backing, content).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&backing)
            .unwrap()
            .set_len(size_bytes)
            .unwrap();
        Self::attach(backing)
    }

    fn create(size_bytes: u64) -> Self {
        let backing = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        std::fs::File::create(&backing)
            .unwrap()
            .set_len(size_bytes)
            .unwrap();
        Self::attach(backing)
    }

    fn attach(backing: tempfile::TempPath) -> Self {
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

fn fixture_bytes() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/images/etcher-test.img");
    std::fs::read(&path).unwrap()
}

/// Polls `app.drain()` (the same thing `eframe::App::ui()` does every real
/// frame) until the clone's background thread reports `Done`/`Failed`, or
/// panics after 30s — generous for a few MiB over a loopback-speed virtual
/// drive, but still bounded, so a real regression (the thread wedging
/// instead of reporting) fails the test instead of hanging the suite.
fn wait_for_finish(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.drain();
        if matches!(app.phase, Phase::Done { .. } | Phase::Failed(_)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for the clone to finish"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// `etcher_drives::list()`/`find()` normally skip `hdiutil`-attached images
/// as "virtual" (`crates/etcher-drives/src/lib.rs`) — the same opt-in the
/// CLI e2e tests give the spawned `etcher` process via
/// `ETCHER_ALLOW_VIRTUAL_DRIVES=1`, set here directly on this test's own
/// process instead, since `begin_clone_in_process` calls
/// `etcher_drives::find`/`open_for_read` in-process rather than through a
/// child.
fn allow_virtual_drives() {
    // SAFETY: this test binary doesn't read its environment from any other
    // thread at the same time it's being written here.
    unsafe { std::env::set_var("ETCHER_ALLOW_VIRTUAL_DRIVES", "1") };
}

/// The GUI's clone-to-**file** path, macOS in-process (`authopen`, no
/// helper): reads a real `hdiutil`-attached virtual drive and writes it to
/// a plain file, exactly as clicking "Clone drive" → pick the drive →
/// "Save to file…" would.
#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn gui_clone_drive_to_file_on_a_real_virtual_drive() {
    allow_virtual_drives();
    let bytes = fixture_bytes();
    let size = 16 * 1024 * 1024;
    let drive = VirtualDrive::create_with_content(&bytes, size);

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("clone-out.img");

    let mut app = App::new_without_poller();
    app.begin_clone_in_process(
        drive.device.clone(),
        CloneDestinationKind::File(out.clone()),
        false,
    );
    wait_for_finish(&mut app);

    assert!(
        matches!(&app.phase, Phase::Done { successful, failed, .. } if successful.len() == 1 && failed.is_empty()),
        "expected a clean Done phase, got a phase with {} successful destination(s) failing to match",
        1
    );

    let mut written = vec![0u8; size as usize];
    std::fs::File::open(&out)
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(&written[..bytes.len()], &bytes[..]);
    assert!(
        written[bytes.len()..].iter().all(|&b| b == 0),
        "the rest of the cloned file should read back as zero"
    );
}

/// The GUI's clone-to-**drive** path: both source and destination are real
/// `hdiutil`-attached virtual drives, exactly as "Clone drive" → pick the
/// source → "Choose a drive…" would.
#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn gui_clone_drive_to_drive_on_two_real_virtual_drives() {
    allow_virtual_drives();
    let bytes = fixture_bytes();
    let size = 16 * 1024 * 1024;
    let source = VirtualDrive::create_with_content(&bytes, size);
    let dest = VirtualDrive::create(size);

    let dest_drive = etcher_drives::find(&dest.device).unwrap();
    let dest_assessed = etcher_drives::assess(vec![dest_drive], None).remove(0);

    let mut app = App::new_without_poller();
    app.begin_clone_in_process(
        source.device.clone(),
        CloneDestinationKind::Drive(dest_assessed),
        false,
    );
    wait_for_finish(&mut app);

    assert!(
        matches!(&app.phase, Phase::Done { successful, failed, .. } if successful.len() == 1 && failed.is_empty()),
        "expected a clean Done phase"
    );

    let mut written = vec![0u8; size as usize];
    std::fs::File::open(dest.raw())
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(&written[..bytes.len()], &bytes[..]);
    assert!(
        written[bytes.len()..].iter().all(|&b| b == 0),
        "the rest of the destination drive should read back as zero"
    );
}
