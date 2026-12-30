//! A real end-to-end flash/clone test on Linux: creates a small raw disk
//! image, attaches it with `losetup` as a loop device, then runs real
//! `etcher flash`/`etcher clone` against it exactly as a user would against
//! a USB stick — the root requirement aside, this drives the actual Linux
//! write path (`O_DIRECT`, unmount, verify) and the new read-only clone path
//! (`O_DIRECT` without `O_EXCL`) instead of a plain file or an in-memory
//! target. Mirrors `e2e_macos_flash.rs`'s `hdiutil`-backed tests; see that
//! file's doc comment for the design this one follows.
//!
//! `etcher_drives::list()`/`find()` normally skip loop devices as "virtual"
//! (`/dev/loop*`, see `crates/etcher-drives/src/linux.rs` and
//! `crates/etcher-drives/src/lib.rs`), so this test sets
//! `ETCHER_ALLOW_VIRTUAL_DRIVES=1` for the `etcher` process it spawns, same
//! opt-in the macOS tests use for `hdiutil`-attached images.
//!
//! Opt-in: needs root and `losetup` (`CAP_SYS_ADMIN`), so a privileged
//! Linux container, not a plain `cargo test` on a dev machine and not CI.
//! ```sh
//! repo=$(pwd)
//! docker run --rm --privileged -v "$repo:/src:ro" \
//!     -v "$repo/scripts/container-checks:/check:ro" \
//!     rust:1-bookworm /check/e2e.sh
//! ```
//! (`scripts/container-checks/e2e.sh` copies the read-only mount to a
//! writable workspace, builds, then runs `cargo test ... -- --ignored`.)
//!
//! **Not yet real hardware**: a loop device is virtual, same tier as the
//! macOS tests' `hdiutil` images — it proves the privileged code path
//! works, not that a real USB stick does. That's a separate, later step
//! (a VM with real device passthrough).

#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

/// See `tests/cli.rs`'s own copy of this function for why: without it, this
/// writes to the real developer machine's actual Etcher settings file.
fn isolated_config_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("etcher-cli-test-config-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn etcher(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_etcher"))
        .args(args)
        .env("ETCHER_ALLOW_VIRTUAL_DRIVES", "1")
        .env("ETCHER_CONFIG_DIR", isolated_config_dir())
        // Agents run without a TTY: nothing may prompt.
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// A loop device backed by a temp raw disk image, detached on drop so a
/// failing assertion still cleans it up. Unlike macOS, Linux has no
/// separate "raw" device path: `device` is what `--from`/`--to` and an
/// outside verification read both use.
struct VirtualDrive {
    device: String, // "/dev/loopN"
    _backing: tempfile::TempPath,
}

impl VirtualDrive {
    fn create(size_bytes: u64) -> Self {
        let backing = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        std::fs::File::create(&backing)
            .unwrap()
            .set_len(size_bytes)
            .unwrap();
        Self::attach(backing)
    }

    /// Like [`Self::create`], but the backing file starts with `content`
    /// already written (zero-padded out to `size_bytes`) — for `clone`
    /// tests, which need something recognisable to read back out.
    fn create_with_content(content: &[u8], size_bytes: u64) -> Self {
        assert!(content.len() as u64 <= size_bytes);
        let backing = tempfile::NamedTempFile::new().unwrap().into_temp_path();
        std::fs::write(&backing, content).unwrap();
        // `write` creates the file at exactly `content`'s length; grow it to
        // the full device size (the new bytes read back as zero).
        std::fs::File::options()
            .write(true)
            .open(&backing)
            .unwrap()
            .set_len(size_bytes)
            .unwrap();
        Self::attach(backing)
    }

    fn attach(backing: tempfile::TempPath) -> Self {
        let output = Command::new("losetup")
            .args(["--find", "--show", backing.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "losetup --find --show failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let device = String::from_utf8_lossy(&output.stdout).trim().to_string();
        assert!(
            device.starts_with("/dev/loop"),
            "unexpected losetup output: {device:?}"
        );
        Self {
            device,
            _backing: backing,
        }
    }
}

impl Drop for VirtualDrive {
    fn drop(&mut self) {
        let _ = Command::new("losetup").args(["-d", &self.device]).output();
    }
}

#[test]
#[ignore = "needs root and losetup in a privileged Linux container; see the module doc comment"]
fn flash_a_real_loop_device() {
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
    // verifies by reading back as it writes, so re-read the device here too
    // and compare against the fixture. Unlike macOS's raw character
    // devices, a Linux block device has no alignment requirement for plain
    // buffered reads, so a straightforward `read_exact` is enough.
    let mut written = vec![0u8; fixture_bytes.len()];
    std::fs::File::open(&drive.device)
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(written, fixture_bytes);
}

/// A one-shot HTTP server serving `body` with a `Content-Length`, so
/// `fetch_streaming`'s pipelined path is used (not the no-`Content-Length`
/// fallback). Returns the URL to fetch it from.
fn serve_once(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/etcher-test.img", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        if let Ok((stream, _)) = listener.accept() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            loop {
                let mut header = String::new();
                let _ = reader.read_line(&mut header);
                if header.trim().is_empty() {
                    break;
                }
            }
            let mut stream = stream;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });
    url
}

/// Linux counterpart to `flash_a_real_virtual_drive_from_a_url` (macOS):
/// the pipelined download+flash (`fetch_streaming`/`Image::open_growing`)
/// landing on a real block device through the Linux write path.
#[test]
#[ignore = "needs root and losetup in a privileged Linux container; see the module doc comment"]
fn flash_a_real_loop_device_from_a_url() {
    let fixture_bytes = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let url = serve_once(fixture_bytes.clone());
    let drive = VirtualDrive::create(16 * 1024 * 1024);

    let output = etcher(&["--json", "flash", &url, "--to", &drive.device, "--yes"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let mut written = vec![0u8; fixture_bytes.len()];
    std::fs::File::open(&drive.device)
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(written, fixture_bytes);
}

/// Clone's real-path counterpart to `flash_a_real_loop_device`: reads the
/// whole loop device and writes it to a file, through
/// `etcher_drives::open_for_read` + `etcher_flash::TargetReader` — the
/// Linux read-only path (`O_DIRECT` without `O_EXCL`) neither `flash` nor
/// any existing test exercises.
#[test]
#[ignore = "needs root and losetup in a privileged Linux container; see the module doc comment"]
fn clone_a_real_loop_device() {
    let fixture_bytes = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let size = 16 * 1024 * 1024;
    let drive = VirtualDrive::create_with_content(&fixture_bytes, size);

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("clone-out.img");
    let output = etcher(&[
        "--json",
        "clone",
        "--from",
        &drive.device,
        "--to",
        out.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let written = std::fs::read(&out).unwrap();
    assert_eq!(written.len() as u64, size);
    assert_eq!(&written[..fixture_bytes.len()], &fixture_bytes[..]);
    assert!(
        written[fixture_bytes.len()..].iter().all(|&b| b == 0),
        "the rest of the loop device should read back as zero"
    );
}

/// `clone --from X --to X` (the same loop device on both sides) must be
/// refused before anything is read or written.
#[test]
#[ignore = "needs root and losetup in a privileged Linux container; see the module doc comment"]
fn clone_refuses_the_source_loop_device_as_a_destination() {
    let drive = VirtualDrive::create(4 * 1024 * 1024);
    let output = etcher(&[
        "--json",
        "clone",
        "--from",
        &drive.device,
        "--to",
        &drive.device,
        "--yes",
    ]);
    assert_eq!(
        output.status.code(),
        Some(3),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// Clone's drive-to-drive path: `OpenDrives::open` with no
/// `ImageRequirements.path` (there's no image, just a drive size), the
/// destination unmount, and verification through a `BlockDevice` `Target`
/// on both ends — none of which `clone_a_real_loop_device` (drive-to-file)
/// or any flash test exercises.
#[test]
#[ignore = "needs root and losetup in a privileged Linux container; see the module doc comment"]
fn clone_a_real_loop_device_to_another_loop_device() {
    let fixture_bytes = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let size = 16 * 1024 * 1024;
    let source = VirtualDrive::create_with_content(&fixture_bytes, size);
    let dest = VirtualDrive::create(size);

    let output = etcher(&[
        "--json",
        "clone",
        "--from",
        &source.device,
        "--to",
        &dest.device,
        "--yes",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let mut written = vec![0u8; size as usize];
    std::fs::File::open(&dest.device)
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(&written[..fixture_bytes.len()], &fixture_bytes[..]);
    assert!(
        written[fixture_bytes.len()..].iter().all(|&b| b == 0),
        "the rest of the destination loop device should read back as zero"
    );
}
