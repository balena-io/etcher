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

/// Combines both pieces of work from this session: the pipelined
/// download+flash (`fetch_streaming` / `Image::open_growing`) and a real
/// write to a macOS block device (`authopen`). `etcher flash <url> --to
/// /dev/diskN --yes` downloads from a local HTTP server and writes straight
/// to the `hdiutil`-attached virtual drive, through the same pipelined path
/// `flash_from_url_overlaps_downloading_with_writing` (in `cli.rs`) proves
/// overlaps rather than running sequentially — this test is the real-device
/// counterpart, not a second proof of the overlap itself.
#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn flash_a_real_virtual_drive_from_a_url() {
    let fixture_bytes = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let url = serve_once(fixture_bytes.clone());
    // A few MiB of headroom over the 5 MiB fixture image.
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
    std::fs::File::open(drive.raw())
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(written, fixture_bytes);
}

/// Clone's real-hardware counterpart to `flash_a_real_virtual_drive`: reads
/// the whole `hdiutil`-attached virtual drive and writes it to a file,
/// through `etcher_drives::open_for_read` + `etcher_flash::TargetReader` —
/// the read-only path neither `flash` nor any existing test exercises.
#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn clone_a_real_virtual_drive() {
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
        "the rest of the virtual drive should read back as zero"
    );
}

/// `clone --from X --to X` (the same drive on both sides) must be refused
/// before anything is read or written, not silently truncate the drive to
/// whatever happened to already be on it. Compares the cooked (`/dev/diskN`)
/// `--from` against the raw (`/dev/rdiskN`) `--to` spelling of the same
/// drive, since that's the real reason the comparison happens after `find`
/// (which already treats the two spellings as the same `Drive`) instead of
/// a bare string comparison of the two arguments.
#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn clone_refuses_the_source_drive_as_a_destination() {
    let drive = VirtualDrive::create(4 * 1024 * 1024);
    let raw = drive.raw();
    let output = etcher(&[
        "--json",
        "clone",
        "--from",
        &drive.device,
        "--to",
        &raw,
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

/// Clone's drive-to-drive path: `OpenDrives::open` with no `ImageRequirements
/// .path` (there's no image, just a drive size), the destination unmount,
/// and verification through a `BlockDevice` `Target` on both ends — none of
/// which `clone_a_real_virtual_drive` (drive-to-file) or any flash test
/// exercises.
#[test]
#[ignore = "needs a real macOS host with hdiutil; see the module doc comment"]
fn clone_a_real_virtual_drive_to_another_virtual_drive() {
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
    std::fs::File::open(dest.raw())
        .unwrap()
        .read_exact(&mut written)
        .unwrap();
    assert_eq!(&written[..fixture_bytes.len()], &fixture_bytes[..]);
    assert!(
        written[fixture_bytes.len()..].iter().all(|&b| b == 0),
        "the rest of the destination drive should read back as zero"
    );
}
