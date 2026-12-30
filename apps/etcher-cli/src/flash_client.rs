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

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use etcher_core::ipc::{FrameSender, HelperListener, Request as IpcRequest, StreamedImage};
use etcher_core::{CHUNK_SIZE, EtcherError, ErrorCode, Event};
use etcher_drives::ImageRequirements;
use etcher_image::Image;

use crate::elevate::Elevated;

/// How long to wait for the helper to connect once it has been authorised.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(300);

/// What to write where, after the caller confirmed.
pub struct Request {
    pub image: ImageRequirements,
    pub devices: Vec<String>,
    pub allow_system: bool,
}

/// The running flash, for cancelling it.
#[derive(Clone, Default)]
pub struct Handle {
    /// Set once the helper has connected.
    frames: Arc<Mutex<Option<FrameSender>>>,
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
    }
}

/// A failure while reading the image, reported instead of the helper's
/// "cancelled" that follows it.
type SourceError = Arc<Mutex<Option<EtcherError>>>;

/// A fresh log file for this flash's helper, created by us so it is ours to
/// read (the helper, running as root, appends to it). Kept afterwards for
/// troubleshooting.
pub fn helper_log_path() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("etcher-helper-{stamp}.log"));
    let _ = std::fs::File::create(&path);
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
                allow_system: request.allow_system,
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

    let source_error: SourceError = Arc::default();
    {
        let source_error = source_error.clone();
        let cancelled = handle.cancelled.clone();
        std::thread::spawn(move || stream_image(image_path, frames, cancelled, source_error));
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

/// Reads and decompresses the image, sending it to the helper in frames.
fn stream_image(
    path: PathBuf,
    frames: FrameSender,
    cancelled: Arc<AtomicBool>,
    source_error: SourceError,
) {
    let result = (|| -> Result<(), EtcherError> {
        let image = Image::open(&path)?;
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
