//! Shared client side of the elevated-helper IPC protocol: waits for
//! `etcher helper` to connect, sends it the flash request, streams the
//! image, and relays its events. Built whenever the terminal UI or the GUI
//! is, since both drive a `etcher helper` subprocess the same way once it's
//! spawned — the only difference between them is *how* the helper gets
//! spawned (a terminal `sudo` prompt vs. a graphical `pkexec`/UAC one, see
//! `crate::elevate`) and what each front end does with the relayed
//! `Event`s. Lifted out of the terminal UI's own `flash.rs` unchanged
//! (aside from `tx: Tx`/`Msg` becoming plain callbacks), not rewritten, so
//! the two front ends can't drift apart on this.
#![cfg_attr(not(any(feature = "tui", feature = "gui")), allow(dead_code))]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(feature = "gui")]
use etcher_core::CancelToken;
#[cfg(feature = "gui")]
use etcher_core::ipc::{CloneDestination, CloneFileWritten};
use etcher_core::ipc::{FrameSender, HelperListener, Request as IpcRequest, StreamedImage};
use etcher_core::{CHUNK_SIZE, ErrorCode, EtcherError, Event};
use etcher_drives::ImageRequirements;
use etcher_image::Image;

use crate::elevate::Elevated;

/// How long to wait for the helper to connect once it has been authorised.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(300);

/// What to write where, after the caller confirmed.
pub struct Request {
    pub image: ImageRequirements,
    pub devices: Vec<String>,
    /// Set when `image`'s file is a URL download that may still be
    /// streaming in: `(state, total)` from the caller's own
    /// `etcher_image::StreamingDownload`, cheap to copy (an `Arc` clone and
    /// a `u64`) so `Request` doesn't need to own the download itself — the
    /// caller keeps that alive (and reusable across a retry after a failed
    /// or cancelled flash) for as long as the image stays selected. `None`
    /// for a plain local pick. Lets [`feed`]'s `stream_image` open a
    /// growing file and keep pipelining the rest of the download while
    /// flashing, instead of needing the whole thing to finish first.
    pub download: Option<(Arc<etcher_image::DownloadState>, u64)>,
}

/// The running flash or clone, for cancelling it.
#[derive(Clone, Default)]
pub struct Handle {
    /// Set once the helper has connected. `Flash`, and a `Clone` with a
    /// drive destination, ride their cancel on this (the same channel the
    /// image/no-op frames already flow over).
    frames: Arc<Mutex<Option<FrameSender>>>,
    /// Set for a `Clone` with a file destination, which has no frame
    /// channel of its own (the UI never streams anything *to* the helper
    /// for that request): a plain clone of the main connection's writer,
    /// used to send a `Request::Cancel` line directly.
    control: Arc<Mutex<Option<TcpStream>>>,
    cancelled: Arc<AtomicBool>,
}

impl Handle {
    /// Asks the helper to stop. It finishes the current chunk, then reports
    /// a `CANCELLED` failure. A no-op before the helper has connected (the
    /// caller has no `Handle` to call this on yet in that case anyway).
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        // Also reaches the helper after the image has been sent (verifying).
        if let Some(frames) = &*self.frames.lock().unwrap_or_else(|e| e.into_inner()) {
            let _ = frames.cancel();
        }
        if let Some(stream) = &*self.control.lock().unwrap_or_else(|e| e.into_inner()) {
            let _ = send_cancel(stream);
        }
    }
}

/// Sends a bare `Request::Cancel` line on an already-connected stream,
/// without needing the whole [`Connection`] wrapper (which the caller may
/// have already handed off to the event-relaying loop by the time a cancel
/// comes in).
fn send_cancel(stream: &TcpStream) -> std::io::Result<()> {
    send_line(stream, &IpcRequest::Cancel)
}

/// Writes one NDJSON line to a cloned handle of an already-connected
/// stream — the same wire format [`Connection::send`] uses, for a caller
/// that only has a bare `TcpStream`, not the whole wrapper.
fn send_line<T: serde::Serialize>(stream: &TcpStream, value: &T) -> std::io::Result<()> {
    let mut stream = stream.try_clone()?;
    let mut line = serde_json::to_vec(value).expect("message serialises");
    line.push(b'\n');
    stream.write_all(&line)
}

/// What to clone where, after the caller confirmed. `gui`-only for now: the
/// terminal UI has no clone screen to drive this from.
#[cfg(feature = "gui")]
pub struct CloneRequest {
    pub source_device: String,
    pub destination: CloneRequestDestination,
}

#[cfg(feature = "gui")]
pub enum CloneRequestDestination {
    /// Both ends already privileged — the helper opens this drive itself,
    /// exactly like a `Flash` destination.
    Drive(String),
    /// Written by this (unprivileged) process once the helper streams the
    /// source drive's bytes back — see
    /// [`etcher_core::ipc::CloneDestination::File`].
    File(PathBuf),
}

/// A failure while reading the image, reported instead of the helper's
/// "cancelled" that follows it.
type SourceError = Arc<Mutex<Option<EtcherError>>>;

/// A fresh log file for this flash's helper, created by us so it is ours to
/// read (the helper, running as root, appends to it). Kept afterwards for
/// troubleshooting.
///
/// The name carries a random component, not just a millisecond timestamp:
/// a predictable name in the shared OS temp directory is one a co-resident
/// local user could plant a symlink at ahead of time (between this
/// unprivileged touch and the privileged helper's later reopen of the same
/// path in `main::init_logging`), making the elevated helper write log
/// lines through it to an attacker-chosen file. Both opens also go through
/// `etcher_core::safe_fs`, which refuses to follow a symlink there even
/// so, as defense in depth.
pub fn helper_log_path() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let random = etcher_core::safe_fs::random_file_suffix();
    let path = std::env::temp_dir().join(format!("etcher-helper-{stamp}-{random}.log"));
    let _ = etcher_core::safe_fs::open_append_no_follow(&path);
    path
}

/// Starts the background thread that waits for the already-spawned helper
/// `child` to connect over `listener`, sends it `request`, streams
/// `image_path` to it, and relays every `Event` via `on_event`.
/// `on_connected` fires once, as soon as the helper's connection is
/// authenticated (before any image bytes are sent) — callers use it to move
/// out of whatever "waiting for the password prompt" state they show.
/// Returns at once with a [`Handle`] for cancelling.
pub fn feed(
    listener: HelperListener,
    child: Elevated,
    request: Request,
    image_path: PathBuf,
    log_path: PathBuf,
    on_connected: impl Fn() + Send + 'static,
    on_event: impl Fn(Event) + Send + 'static,
) -> Handle {
    let handle = Handle::default();
    let thread_handle = handle.clone();
    std::thread::spawn(move || {
        feed_blocking(
            listener,
            child,
            request,
            image_path,
            log_path,
            thread_handle,
            on_connected,
            on_event,
        );
    });
    handle
}

/// Waits for the helper, sends it the request, streams the image and relays
/// its events until the flash ends. Runs on its own thread (see [`feed`]);
/// blocks throughout, so never call this directly from a UI thread.
#[allow(clippy::too_many_arguments)]
fn feed_blocking(
    listener: HelperListener,
    mut child: Elevated,
    request: Request,
    image_path: PathBuf,
    log_path: PathBuf,
    handle: Handle,
    on_connected: impl Fn(),
    on_event: impl Fn(Event),
) {
    let connected = listener
        .accept(CONNECT_TIMEOUT, || child.is_running())
        .and_then(|mut conn| {
            // Dropping the listener deletes the token file.
            drop(listener);
            let image = &request.image;
            conn.send(&IpcRequest::Flash {
                image: StreamedImage {
                    name: image_path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path: image_path.display().to_string(),
                    size: image.size,
                    is_size_estimated: image.is_size_estimated,
                    compressed_size: image.compressed_size,
                    recommended_drive_size: image.recommended_drive_size,
                    block_map: image
                        .block_map
                        .as_ref()
                        .map(|ranges| ranges.iter().map(|&r| r.into()).collect()),
                },
                devices: request.devices,
                verify: true,
            })?;
            let frames = conn.frame_sender()?;
            Ok((conn, frames))
        });
    let (mut conn, frames) = match connected {
        Ok(c) => c,
        Err(error) => {
            on_event(Event::Failed { error });
            child.wait();
            return;
        }
    };
    *handle.frames.lock().unwrap_or_else(|e| e.into_inner()) = Some(frames.clone());
    on_connected();

    // Moved out after the closure above (which only touched `image`/
    // `devices`); cheap to copy, and the caller's own
    // `StreamingDownload` (which owns the download itself) stays alive on
    // its side regardless of what happens here.
    let download = request.download;
    let source_error: SourceError = Arc::default();
    {
        let source_error = source_error.clone();
        let cancelled = handle.cancelled.clone();
        std::thread::spawn(move || {
            stream_image(image_path, download, frames, cancelled, source_error)
        });
    }

    let mut finished = false;
    while let Ok(Some(mut event)) = conn.recv::<Event>() {
        if let Event::Failed { error } = &event
            && error.code == ErrorCode::Cancelled
            && let Some(source) = source_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
        {
            event = Event::Failed { error: source };
        }
        finished |= matches!(event, Event::Done { .. } | Event::Failed { .. });
        on_event(event);
        if finished {
            break;
        }
    }
    if !finished {
        let error = source_error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_else(|| {
                EtcherError::new(
                    ErrorCode::ChildDied,
                    format!("the helper stopped unexpectedly{}", log_tail(&log_path)),
                )
            });
        on_event(Event::Failed { error });
    }
    child.wait();
}

/// Starts the background thread that waits for the already-spawned helper
/// `child` to connect, sends it `request`, and relays every `Event` via
/// `on_event` — the `Clone` counterpart of [`feed`]. Unlike a flash, nothing
/// streams from this process to the helper first: for a drive destination
/// the helper does the whole copy itself (both ends already privileged,
/// same trust level as a `Flash` destination); for a file destination, this
/// instead accepts a second connection the helper streams the source
/// drive's bytes back over, and writes them to `path` itself — see
/// [`etcher_core::ipc::CloneDestination::File`]'s doc for why. Returns at
/// once with a [`Handle`] for cancelling.
#[cfg(feature = "gui")]
pub fn feed_clone(
    listener: HelperListener,
    child: Elevated,
    request: CloneRequest,
    log_path: PathBuf,
    on_connected: impl Fn() + Send + 'static,
    on_event: impl Fn(Event) + Send + 'static,
) -> Handle {
    let handle = Handle::default();
    let thread_handle = handle.clone();
    std::thread::spawn(move || {
        feed_clone_blocking(
            listener,
            child,
            request,
            log_path,
            thread_handle,
            on_connected,
            on_event,
        );
    });
    handle
}

/// Runs on its own thread (see [`feed_clone`]); blocks throughout, so never
/// call this directly from a UI thread.
#[cfg(feature = "gui")]
fn feed_clone_blocking(
    listener: HelperListener,
    mut child: Elevated,
    request: CloneRequest,
    log_path: PathBuf,
    handle: Handle,
    on_connected: impl Fn(),
    on_event: impl Fn(Event),
) {
    // A file destination needs its own loopback listener, opened *before*
    // the main request is sent, so its address and token can travel inside
    // that request.
    let data_setup = match &request.destination {
        CloneRequestDestination::File(path) => match HelperListener::new() {
            Ok(data_listener) => Some((data_listener, path.clone())),
            Err(error) => {
                on_event(Event::Failed { error });
                child.wait();
                return;
            }
        },
        CloneRequestDestination::Drive(_) => None,
    };
    let destination_msg = match &request.destination {
        CloneRequestDestination::Drive(device) => CloneDestination::Drive {
            device: device.clone(),
        },
        CloneRequestDestination::File(_) => {
            let (data_listener, _) = data_setup
                .as_ref()
                .expect("data_setup is Some whenever the destination is File");
            CloneDestination::File {
                addr: data_listener.addr().to_string(),
                token_path: data_listener.token_path().display().to_string(),
            }
        }
    };
    let verify = matches!(request.destination, CloneRequestDestination::Drive(_));

    let connected = listener
        .accept(CONNECT_TIMEOUT, || child.is_running())
        .and_then(|mut conn| {
            drop(listener); // deletes the main token file
            conn.send(&IpcRequest::Clone {
                source_device: request.source_device.clone(),
                destination: destination_msg,
                verify,
            })?;
            Ok(conn)
        });
    let mut conn = match connected {
        Ok(c) => c,
        Err(error) => {
            on_event(Event::Failed { error });
            child.wait();
            return;
        }
    };
    // A clone has no image-frame channel for `Handle::cancel` to ride on
    // (see `Handle::control`'s doc) — give it the main connection's writer
    // instead.
    if let Ok(writer) = conn.writer() {
        *handle.control.lock().unwrap_or_else(|e| e.into_inner()) = Some(writer);
    }
    on_connected();

    let file_error: SourceError = Arc::default();
    if let Some((data_listener, path)) = data_setup {
        let file_error = file_error.clone();
        let handle = handle.clone();
        std::thread::spawn(move || write_remote_file(data_listener, path, handle, file_error));
    }

    let mut finished = false;
    while let Ok(Some(mut event)) = conn.recv::<Event>() {
        if let Event::Failed { .. } = &event
            && let Some(file_err) = file_error.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            // A local failure writing the destination file is more specific
            // than whatever the helper reports once this cancels it.
            event = Event::Failed { error: file_err };
        }
        finished |= matches!(event, Event::Done { .. } | Event::Failed { .. });
        on_event(event);
        if finished {
            break;
        }
    }
    if !finished {
        let error = EtcherError::new(
            ErrorCode::ChildDied,
            format!("the helper stopped unexpectedly{}", log_tail(&log_path)),
        );
        on_event(Event::Failed { error });
    }
    child.wait();
}

/// Accepts the helper's data connection for a `Clone` with a file
/// destination and streams it straight into `path`, unprivileged — see
/// [`etcher_core::ipc::CloneDestination::File`]'s doc for why this exists.
/// A local failure here cancels the whole clone via `handle` and is
/// recorded in `file_error` so the main event loop can report it instead of
/// whatever generic failure the helper reports as a result.
///
/// Known gap, left as-is: if the helper fails (or the request is refused)
/// before it ever reaches this data connection, this thread has no way to
/// hear about that directly and just waits out `CONNECT_TIMEOUT` before
/// giving up silently — harmless (the clone has already been reported
/// failed by then), just not instant.
#[cfg(feature = "gui")]
fn write_remote_file(
    data_listener: HelperListener,
    path: PathBuf,
    handle: Handle,
    file_error: SourceError,
) {
    let result = (|| -> Result<(), EtcherError> {
        let data_conn = data_listener.accept(CONNECT_TIMEOUT, || {
            !handle.cancelled.load(Ordering::Relaxed)
        })?;
        drop(data_listener); // deletes the data connection's own token file
        let ack_writer = data_conn.writer()?;
        let cancel = CancelToken::new();
        let (mut stream, _root_position) = data_conn.into_image_stream(cancel);
        let mut file = std::fs::File::create(&path)
            .map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
        std::io::copy(&mut stream, &mut file)
            .map_err(|e| EtcherError::io(format!("writing {}", path.display()), e))?;
        file.sync_all()
            .map_err(|e| EtcherError::io(format!("flushing {}", path.display()), e))?;
        send_line(&ack_writer, &CloneFileWritten)
            .map_err(|e| EtcherError::io("confirming the clone finished", e))?;
        Ok(())
    })();
    if let Err(error) = result {
        *file_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
        handle.cancel();
    }
}

/// Reads and decompresses the image, sending it to the helper in frames.
fn stream_image(
    path: PathBuf,
    download: Option<(Arc<etcher_image::DownloadState>, u64)>,
    frames: FrameSender,
    cancelled: Arc<AtomicBool>,
    source_error: SourceError,
) {
    let result = (|| -> Result<(), EtcherError> {
        let image = match &download {
            Some((state, total)) => Image::open_growing(&path, state.clone(), *total)?,
            None => Image::open(&path)?,
        };
        let mut reader = image.reader()?;
        let mut buf = vec![0u8; CHUNK_SIZE];
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return frames.cancel();
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(EtcherError::new(
                        ErrorCode::InvalidSource,
                        format!("reading {}: {e}", path.display()),
                    ));
                }
            };
            if n == 0 {
                return frames.end();
            }
            frames.data(reader.root_position(), &buf[..n])?;
        }
    })();
    if let Err(error) = result {
        // If the helper is gone the send failed for that reason, and its own
        // error will be reported; otherwise stop it and report ours.
        if error.code != ErrorCode::ChildDied {
            *source_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
            let _ = frames.cancel();
        }
    }
}

/// The last lines of the helper's log, for an error message.
fn log_tail(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return format!(" (its log, {}, is empty)", path.display());
    }
    let tail = lines[lines.len().saturating_sub(5)..].join("\n");
    format!(". Last log lines ({}):\n{tail}", path.display())
}
