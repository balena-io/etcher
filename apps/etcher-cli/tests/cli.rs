//! CLI contract tests: exit codes and `--json` output are what agents rely on.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use etcher_core::{ErrorCode, Event};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

fn etcher(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_etcher"))
        .args(args)
        // Agents run without a TTY: nothing may prompt.
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn events(output: &Output) -> Vec<Event> {
    String::from_utf8(output.stdout.clone())
        .unwrap()
        .lines()
        .map(|line| {
            serde_json::from_str(line).unwrap_or_else(|e| panic!("bad NDJSON line {line:?}: {e}"))
        })
        .collect()
}

#[test]
fn json_flash_emits_ndjson_and_exits_zero() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    let source = fixture("gz/etcher-test.img.gz");
    let output = etcher(&[
        "--json",
        "flash",
        source.to_str().unwrap(),
        "--to",
        out.to_str().unwrap(),
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let events = events(&output);
    assert!(matches!(
        events.last(),
        Some(Event::Done {
            bytes_written: 5_242_880,
            ..
        })
    ));
    assert_eq!(
        std::fs::read(out).unwrap(),
        std::fs::read(fixture("images/etcher-test.img")).unwrap()
    );
}

#[test]
fn existing_destination_needs_yes() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    std::fs::write(&out, b"keep me").unwrap();
    let source = fixture("images/etcher-test.img");
    let output = etcher(&[
        "--json",
        "flash",
        source.to_str().unwrap(),
        "--to",
        out.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(3));
    assert!(matches!(
        events(&output).as_slice(),
        [Event::Failed { error }] if error.code == ErrorCode::Precondition
    ));
    assert_eq!(std::fs::read(&out).unwrap(), b"keep me");
}

#[test]
fn refuses_to_overwrite_source() {
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("image.img");
    std::fs::copy(fixture("images/etcher-test.img"), &image).unwrap();
    let path = image.to_str().unwrap();
    let output = etcher(&["--json", "flash", path, "--to", path, "--yes"]);
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn unsupported_format_fails_with_code() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    let source = fixture("zip/zip-deflate64.zip");
    let output = etcher(&[
        "--json",
        "flash",
        source.to_str().unwrap(),
        "--to",
        out.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(matches!(
        events(&output).as_slice(),
        [Event::Failed { error }] if error.code == ErrorCode::UnsupportedFormat
    ));
}

#[test]
fn inspect_json() {
    let source = fixture("xz/etcher-test.img.xz");
    let output = etcher(&["--json", "image", "inspect", source.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(meta["size"], 5_242_880);
    assert_eq!(meta["formats"], serde_json::json!(["xz"]));
    assert_eq!(meta["partitionTable"]["type"], "mbr");
}

#[test]
fn schema_is_json() {
    let output = etcher(&["schema"]);
    assert_eq!(output.status.code(), Some(0));
    let schema: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(schema["event"]["oneOf"].is_array());
    assert!(schema["sourceMetadata"]["properties"]["size"].is_object());
}

#[test]
fn refuses_device_paths_and_duplicates() {
    let source = fixture("images/etcher-test.img");
    let src = source.to_str().unwrap();
    // Windows raw disk paths are refused on every OS, before anything is opened.
    for device in [
        r"\\.\PhysicalDrive9",
        "//./PhysicalDrive9",
        r"\\?\GLOBALROOT\Device\Harddisk9",
    ] {
        let output = etcher(&["--json", "flash", src, "--to", device, "--yes"]);
        assert_eq!(output.status.code(), Some(3), "{device}");
    }
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("new.img");
    let out = out.to_str().unwrap();
    let output = etcher(&["--json", "flash", src, "--to", out, out]);
    assert_eq!(output.status.code(), Some(3), "same new file twice");
    assert!(!std::path::Path::new(out).exists(), "nothing written");
}

/// `clone --from` naming a drive Etcher can't see (no such device, or a
/// plain path that isn't a device path at all) is a clean precondition
/// error, not a panic or a raw filesystem error — this doesn't need real
/// hardware, unlike an actual clone (see `e2e_macos_flash.rs`).
#[test]
fn clone_refuses_an_unknown_source_drive() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    for from in ["/dev/disk999999", "/not/a/device/path"] {
        let output = etcher(&[
            "--json",
            "clone",
            "--from",
            from,
            "--to",
            out.to_str().unwrap(),
            "--yes",
        ]);
        assert_eq!(output.status.code(), Some(3), "{from}");
        assert!(!out.exists(), "nothing written for {from}");
    }
}

/// Plays the terminal UI: starts `etcher helper`, which must connect back with the
/// token, take the request and refuse it (tests run without root, and the
/// device does not exist), reporting the failure over the channel.
#[test]
fn helper_talks_the_ipc_protocol_and_refuses_bad_requests() {
    use etcher_core::ipc::{HelperListener, Request, StreamedImage};
    use std::time::Duration;

    let listener = HelperListener::new().unwrap();
    let log_dir = tempfile::tempdir().unwrap();
    let log = log_dir.path().join("helper.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_etcher"))
        .args([
            "-v",
            "helper",
            "--connect",
            &listener.addr().to_string(),
            "--log-file",
        ])
        .arg(&log)
        .arg("--token-file")
        .arg(listener.token_path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut conn = listener.accept(Duration::from_secs(10), || true).unwrap();
    let image = fixture("images/etcher-test.img");
    conn.send(&Request::Flash {
        image: StreamedImage {
            name: "etcher-test.img".into(),
            path: image.display().to_string(),
            size: Some(5_242_880),
            ..Default::default()
        },
        devices: vec!["/dev/etcher-does-not-exist".into()],
        verify: true,
        allow_system: false,
    })
    .unwrap();
    let event: Event = conn.recv().unwrap().expect("an event");
    match event {
        Event::Failed { error } => assert!(
            matches!(
                error.code,
                ErrorCode::Precondition | ErrorCode::InvalidDestination
            ),
            "{error:?}"
        ),
        other => panic!("expected a failure, got {other:?}"),
    }
    assert!(!child.wait().unwrap().success());
    // Its output is discarded (as under sudo), so the log file is the only
    // record: it must say what went wrong.
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.contains("flash failed"), "log was: {logged}");
}

#[test]
fn bare_etcher_without_a_terminal_is_a_usage_error() {
    // Scripts and agents must never land in the terminal UI.
    let output = etcher(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("a command is required"));
}

/// `helper --detach` (how sudo starts it) must return at once and still
/// connect back from the background.
#[cfg(unix)]
#[test]
fn detached_helper_returns_at_once_and_connects() {
    use etcher_core::ipc::{HelperListener, Request};
    use std::time::Duration;

    let listener = HelperListener::new().unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_etcher"))
        .args([
            "helper",
            "--detach",
            "--connect",
            &listener.addr().to_string(),
        ])
        .arg("--token-file")
        .arg(listener.token_path())
        .stdin(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let mut conn = listener.accept(Duration::from_secs(10), || true).unwrap();
    conn.send(&Request::Cancel).unwrap();
    let event: Event = conn.recv().unwrap().expect("an event");
    assert!(matches!(event, Event::Failed { .. }), "{event:?}");
}

#[test]
fn tui_without_a_terminal_fails_cleanly() {
    // `etcher tui` in a script must not panic setting up a screen.
    let output = etcher(&["tui"]);
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs a terminal"));
    let output = etcher(&["--json", "tui"]);
    assert_eq!(output.status.code(), Some(3));
    assert!(matches!(
        events(&output).as_slice(),
        [Event::Failed { error }] if error.code == ErrorCode::Precondition
    ));
}
