//! CLI contract tests: exit codes and `--json` output are what agents rely on.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use etcher_core::{ErrorCode, Event};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

/// Serves `body` once, as `200 OK` with a `Content-Length`, to the first
/// connection it gets, then stops. Returns the URL to fetch it from.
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

/// `cross` wraps every Linux target's test binary in its own sandboxing
/// runner (`/linux-runner`, exposed to the test process as `CROSS_RUNNER`) —
/// even the native-equivalent target, not just foreign architectures.
/// Re-invoking that runner from inside a test to spawn another subprocess
/// isn't supported the way a plain cross-compiled binary swap is: these
/// tests get full, unsandboxed coverage from `.github/actions/test` instead
/// (runs natively on each OS, no `cross` involved), so skip them here rather
/// than fight `cross`'s container internals.
fn skip_under_cross() -> bool {
    std::env::var_os("CROSS_RUNNER").is_some()
}

/// A fresh, never-reused directory per invocation — otherwise every test
/// here would read and write the real developer machine's actual Etcher
/// settings file (`telemetry_decided`/`telemetry_enabled` included), since
/// nothing else isolates it the way `settings.rs`'s own unit tests do. Left
/// on disk deliberately (this is a test binary, not a long-running
/// process): a `tempfile::TempDir` tied to this function's return value
/// would delete itself before the child process this env var is handed to
/// has even started.
fn isolated_config_dir() -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("etcher-cli-test-config-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn etcher_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_etcher"));
    cmd.env("ETCHER_CONFIG_DIR", isolated_config_dir());
    cmd
}

fn etcher(args: &[&str]) -> Output {
    etcher_cmd()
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
    if skip_under_cross() {
        return;
    }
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
    if skip_under_cross() {
        return;
    }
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
    if skip_under_cross() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("image.img");
    std::fs::copy(fixture("images/etcher-test.img"), &image).unwrap();
    let path = image.to_str().unwrap();
    let output = etcher(&["--json", "flash", path, "--to", path, "--yes"]);
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn unsupported_format_fails_with_code() {
    if skip_under_cross() {
        return;
    }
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
    if skip_under_cross() {
        return;
    }
    let source = fixture("xz/etcher-test.img.xz");
    let output = etcher(&["--json", "image", "inspect", source.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(0));
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(meta["size"], 5_242_880);
    assert_eq!(meta["formats"], serde_json::json!(["xz"]));
    assert_eq!(meta["partitionTable"]["type"], "mbr");
}

#[test]
fn flash_from_url_downloads_then_flashes() {
    if skip_under_cross() {
        return;
    }
    let body = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let url = serve_once(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    let output = etcher(&["--json", "flash", &url, "--to", out.to_str().unwrap()]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(out).unwrap(), body);
    assert!(
        events(&output)
            .iter()
            .any(|e| matches!(e, Event::StageChanged(s) if s.title == "Downloading")),
        "{:?}",
        events(&output)
    );
}

/// Proves the download and the flash actually overlap (download+flash
/// pipelining), not just that `flash <url>` eventually works — which the
/// test above already covers just as well whether or not they overlap.
/// A server sends half the image, then withholds the rest until this test
/// explicitly releases it; meanwhile it polls the destination file for any
/// bytes at all. A non-pipelined implementation downloads the whole image
/// before creating any writer, so it could never grow that file before the
/// release — the poll loop would simply run out its deadline. Either way,
/// the release always happens (so the server, and so the child process,
/// can't hang the test itself), and the real assertion is on `overlapped`.
#[test]
fn flash_from_url_overlaps_downloading_with_writing() {
    if skip_under_cross() {
        return;
    }
    let body = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let half = body.len() / 2;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/etcher-test.img", listener.local_addr().unwrap());

    let release = Arc::new((Mutex::new(false), Condvar::new()));
    let server_release = release.clone();
    let server_body = body.clone();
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
                server_body.len()
            );
            let _ = stream.write_all(&server_body[..half]);
            let _ = stream.flush();

            let (lock, cvar) = &*server_release;
            let mut released = lock.lock().unwrap();
            while !*released {
                let (guard, timeout) = cvar
                    .wait_timeout(released, Duration::from_secs(30))
                    .unwrap();
                released = guard;
                if timeout.timed_out() {
                    break;
                }
            }
            let _ = stream.write_all(&server_body[half..]);
            let _ = stream.flush();
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    let child = etcher_cmd()
        .args([
            "--json",
            "flash",
            &url,
            "--to",
            out.to_str().unwrap(),
            "--yes",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut overlapped = false;
    while Instant::now() < deadline {
        if let Ok(meta) = std::fs::metadata(&out)
            && meta.len() > 0
        {
            overlapped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let (lock, cvar) = &*release;
    *lock.lock().unwrap() = true;
    cvar.notify_all();

    let output = child.wait_with_output().unwrap();
    assert!(
        overlapped,
        "destination file never grew before the download's second half was released"
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&out).unwrap(), body);
}

/// A zip's entry data (what the flash actually reads) ends well before the
/// rest of the file — its central directory and end-of-central-directory
/// record — finishes downloading, so the flash can emit `Done` while the
/// download thread is still writing that trailer and emitting its own
/// `StageChanged`. The CLI contract (`--json`'s last event is always
/// `Done`/`Failed`) depends on that race not leaking through; this
/// regression-tests the `TerminalGate` that closes it.
#[test]
fn flash_from_a_zip_url_keeps_done_as_the_last_event_even_if_the_trailer_lags() {
    if skip_under_cross() {
        return;
    }
    let zip = std::fs::read(fixture("zip/zip-directory-etcher-test-only.zip")).unwrap();
    let reference = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    // Comfortably more than one end-of-central-directory record (22 bytes)
    // plus this zip's one central-directory entry.
    let withheld = 200;
    assert!(zip.len() > withheld);
    let (head, tail) = zip.split_at(zip.len() - withheld);
    let head = head.to_vec();
    let tail = tail.to_vec();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/img.zip", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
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
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                head.len() + tail.len()
            );
            let _ = stream.write_all(&head);
            let _ = stream.flush();
            std::thread::sleep(Duration::from_millis(500));
            let _ = stream.write_all(&tail);
            let _ = stream.flush();
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.img");
    let output = etcher(&[
        "--json",
        "flash",
        &url,
        "--to",
        out.to_str().unwrap(),
        "--yes",
    ]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&out).unwrap(), reference);

    let events = events(&output);
    assert!(
        matches!(events.last(), Some(Event::Done { .. })),
        "{events:?}"
    );
}

#[test]
fn inspect_from_url() {
    if skip_under_cross() {
        return;
    }
    let body = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let url = serve_once(body);
    let output = etcher(&["--json", "image", "inspect", &url]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(meta["size"], 5_242_880);
}

#[test]
fn etcher_scheme_links_are_unwrapped() {
    if skip_under_cross() {
        return;
    }
    let body = std::fs::read(fixture("images/etcher-test.img")).unwrap();
    let url = serve_once(body);
    let link = format!("etcher://{url}");
    let output = etcher(&["--json", "image", "inspect", &link]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn etcher_scheme_to_a_local_path_is_refused() {
    if skip_under_cross() {
        return;
    }
    let output = etcher(&["--json", "image", "inspect", "etcher:///etc/passwd"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(matches!(
        events(&output).as_slice(),
        [Event::Failed { error }] if error.code == ErrorCode::InvalidSource
    ));
}

#[test]
fn schema_is_json() {
    if skip_under_cross() {
        return;
    }
    let output = etcher(&["schema"]);
    assert_eq!(output.status.code(), Some(0));
    let schema: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(schema["event"]["oneOf"].is_array());
    assert!(schema["sourceMetadata"]["properties"]["size"].is_object());
    assert!(schema["drives"]["properties"]["drives"].is_object());
    assert!(schema["drives"]["properties"]["usbboot"].is_object());
}

#[test]
fn refuses_device_paths_and_duplicates() {
    if skip_under_cross() {
        return;
    }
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
    if skip_under_cross() {
        return;
    }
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
    if skip_under_cross() {
        return;
    }
    use etcher_core::ipc::{HelperListener, Request, StreamedImage};
    use std::time::Duration;

    let listener = HelperListener::new().unwrap();
    let log_dir = tempfile::tempdir().unwrap();
    let log = log_dir.path().join("helper.log");
    let mut child = etcher_cmd()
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
fn bare_etcher_with_json_and_no_terminal_is_a_usage_error() {
    if skip_under_cross() {
        return;
    }
    // `--json` callers (scripts, agents) must never land in a UI — the
    // terminal UI needs a TTY, and bare `etcher` falls back to the native
    // GUI without one (a double-click with no args), but neither applies
    // once `--json` says this is a script, not a person.
    let output = etcher(&["--json"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("a command is required"));
}

/// `helper --detach` (how sudo starts it) must return at once and still
/// connect back from the background.
#[cfg(unix)]
#[test]
fn detached_helper_returns_at_once_and_connects() {
    if skip_under_cross() {
        return;
    }
    use etcher_core::ipc::{HelperListener, Request};
    use std::time::Duration;

    let listener = HelperListener::new().unwrap();
    let status = etcher_cmd()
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
    if skip_under_cross() {
        return;
    }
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

#[test]
fn drives_list_json_includes_a_usbboot_array() {
    if skip_under_cross() {
        return;
    }
    // No real Compute Module in CI/this sandbox, so it's always empty here —
    // this only locks in the output's shape (an object with both keys, not
    // the bare `Vec<AssessedDrive>` array it used to be).
    let output = etcher(&["--json", "drives", "list"]);
    assert_eq!(output.status.code(), Some(0));
    let out: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(out["drives"].is_array(), "{out}");
    assert!(out["usbboot"].is_array(), "{out}");
}

#[test]
fn usbboot_refuses_an_unknown_port() {
    if skip_under_cross() {
        return;
    }
    let output = etcher(&["--json", "usbboot", "--to", "nonexistent-port"]);
    assert_eq!(output.status.code(), Some(3));
    assert!(matches!(
        events(&output).as_slice(),
        [Event::Failed { error }] if error.code == ErrorCode::InvalidDestination
    ));
}

#[test]
fn flash_refuses_an_unknown_usbboot_target() {
    if skip_under_cross() {
        return;
    }
    let source = fixture("images/etcher-test.img");
    let output = etcher(&[
        "--json",
        "flash",
        source.to_str().unwrap(),
        "--to",
        "usbboot:nonexistent-port",
        "--yes",
    ]);
    assert_eq!(output.status.code(), Some(3));
    assert!(matches!(
        events(&output).as_slice(),
        [Event::Failed { error }] if error.code == ErrorCode::InvalidDestination
    ));
}
