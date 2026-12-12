//! Step 3 for a drive: check the request here (for friendly errors before
//! any password prompt), start the elevated helper, hand it the request,
//! then read and decompress the image *here* and stream it to the helper,
//! relaying its events to the UI.
//!
//! The UI reads the image because it has the user's permission to (the user
//! picked it); the root helper may not (macOS privacy protection, network
//! drives) and should not open arbitrary paths anyway. The helper re-checks
//! the request itself; nothing here is trusted by it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use etcher_core::ipc::{FrameSender, HelperListener, Request as IpcRequest, StreamedImage};
use etcher_core::{CHUNK_SIZE, EtcherError, ErrorCode, Event, FlashPhase, FlashProgress};
use etcher_drives::{ImageRequirements, Status, StatusInfo};
use etcher_image::Image;
use ratatui::DefaultTerminal;
use ratatui::style::Stylize;
use ratatui::text::Line;

use super::doc::Doc;
use super::elevate::{self, Elevated};
use super::{Msg, Tx, fmt, theme};

/// How long to wait for the helper to connect once it has been authorised.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(300);

/// What to write where, after the user confirmed.
pub struct Request {
    pub image: ImageRequirements,
    pub devices: Vec<String>,
    pub allow_system: bool,
}

pub enum Phase {
    Idle {
        note: Option<String>,
    },
    /// Waiting for the helper to connect after the password prompt.
    Authorising {
        device: String,
    },
    Running {
        device: String,
        progress: Option<FlashProgress>,
        failures: Vec<String>,
    },
    Done {
        successful: Vec<String>,
        failed: Vec<String>,
        bytes: u64,
    },
    Failed {
        message: String,
    },
}

/// The running flash, for cancelling it.
#[derive(Clone, Default)]
struct Handle {
    /// Set once the helper has connected.
    frames: Arc<Mutex<Option<FrameSender>>>,
    cancelled: Arc<AtomicBool>,
}

pub struct FlashStep {
    pub phase: Phase,
    running: Option<Handle>,
}

/// A failure while reading the image, reported instead of the helper's
/// "cancelled" that follows it.
type SourceError = Arc<Mutex<Option<EtcherError>>>;

/// Etcher's warnings, worded for a confirmation.
pub fn warning_text(status: &StatusInfo) -> String {
    match status.status {
        Status::SystemDrive => "This looks like a system drive (internal and not removable). Writing to it can erase your operating system.".into(),
        Status::LargeDrive => "This is an unusually large drive (over 128 GB). Make sure it is the one you mean to erase.".into(),
        Status::SizeNotRecommended => "This drive is smaller than the image's recommended size.".into(),
        _ => status.label.clone(),
    }
}

impl FlashStep {
    pub fn new() -> Self {
        Self {
            phase: Phase::Idle { note: None },
            running: None,
        }
    }

    /// Steps 1 and 2 are locked, and quitting refused, while this is true.
    pub fn busy(&self) -> bool {
        matches!(
            self.phase,
            Phase::Authorising { .. } | Phase::Running { .. }
        )
    }

    /// Starts the helper (sudo may take over the terminal for its password
    /// prompt) and the threads that feed it.
    pub fn start(&mut self, terminal: &mut DefaultTerminal, request: Request, tx: Tx) {
        let device = request.devices.join(", ");
        match launch(terminal, request, tx) {
            Ok(handle) => {
                self.running = Some(handle);
                self.phase = Phase::Authorising { device };
            }
            Err(e) if e.code == ErrorCode::Cancelled => {
                self.phase = Phase::Idle {
                    note: Some(e.message),
                }
            }
            Err(e) => self.phase = Phase::Failed { message: e.message },
        }
    }

    /// Asks the helper to stop. It finishes the current chunk, then reports a
    /// `CANCELLED` failure.
    pub fn cancel(&self) {
        if let Some(running) = &self.running {
            running.cancelled.store(true, Ordering::Relaxed);
            // Also reaches the helper after the image has been sent (verifying).
            if let Some(frames) = &*running.frames.lock().unwrap_or_else(|e| e.into_inner()) {
                let _ = frames.cancel();
            }
        }
    }

    pub fn on_connected(&mut self) {
        if let Phase::Authorising { device } = &self.phase {
            self.phase = Phase::Running {
                device: device.clone(),
                progress: None,
                failures: Vec::new(),
            };
        }
    }

    /// Folds a helper event into the phase.
    pub fn on_event(&mut self, event: Event) {
        match event {
            Event::Progress(p) => {
                if let Phase::Running { progress, .. } = &mut self.phase {
                    *progress = Some(p);
                }
            }
            Event::DestinationFailed { destination, error } => {
                if let Phase::Running { failures, .. } = &mut self.phase {
                    failures.push(format!("{destination}: {}", error.message));
                }
            }
            Event::Done {
                bytes_written,
                successful,
                failed,
            } => {
                self.running = None;
                self.phase = Phase::Done {
                    successful,
                    failed,
                    bytes: bytes_written,
                };
            }
            Event::Failed { error } => {
                self.running = None;
                // The helper never connected: nothing was written.
                let started = !matches!(self.phase, Phase::Authorising { .. });
                self.phase = if error.code == ErrorCode::Cancelled && !started {
                    Phase::Idle {
                        note: Some(error.message),
                    }
                } else if error.code == ErrorCode::Cancelled {
                    Phase::Idle {
                        note: Some(
                            "Flashing was cancelled. The drive is probably unusable until you flash it again."
                                .into(),
                        ),
                    }
                } else {
                    Phase::Failed {
                        message: error.message,
                    }
                };
            }
            _ => {}
        }
    }

    /// One word for the step list.
    pub fn summary(&self) -> String {
        match &self.phase {
            Phase::Idle { .. } => String::new(),
            Phase::Authorising { .. } => "Authorising…".into(),
            Phase::Running { progress, .. } => match progress {
                Some(p) => format!(
                    "{} {}%",
                    if p.phase == FlashPhase::Verifying {
                        "Validating"
                    } else {
                        "Flashing"
                    },
                    p.percentage.unwrap_or(0.0).floor()
                ),
                None => "Starting…".into(),
            },
            Phase::Done { failed, .. } if failed.is_empty() => "Done".into(),
            Phase::Done { .. } => "Finished with errors".into(),
            Phase::Failed { .. } => "Failed".into(),
        }
    }

    /// `ready` says what is missing, if anything; `drive` describes the target.
    pub fn render(&self, doc: &mut Doc, ready: Result<&str, &str>) {
        match &self.phase {
            Phase::Idle { note } => {
                match ready {
                    Ok(drive) => {
                        doc.button("Flash!", true, true, false);
                        doc.blank();
                        doc.text(
                            &format!("Everything on {drive} will be erased."),
                            theme::MUTED,
                        );
                    }
                    Err(missing) => {
                        doc.button("Flash!", false, false, false);
                        doc.blank();
                        doc.text(missing, theme::MUTED);
                    }
                }
                if let Some(note) = note {
                    doc.blank();
                    doc.text(note, theme::WARN);
                }
            }
            Phase::Authorising { device } => {
                doc.text(&format!("Starting the helper for {device}…"), theme::MUTED);
            }
            Phase::Running {
                device,
                progress,
                failures,
            } => {
                let verifying = progress
                    .as_ref()
                    .is_some_and(|p| p.phase == FlashPhase::Verifying);
                let pct = progress.as_ref().and_then(|p| p.percentage).unwrap_or(0.0);
                doc.line(Line::from(format!(
                    "{} {device}… {}",
                    if verifying { "Validating" } else { "Flashing" },
                    progress
                        .as_ref()
                        .and_then(|p| p.percentage)
                        .map(|p| format!("{}%", p.floor()))
                        .unwrap_or_default()
                )));
                doc.line(bar(pct, 40, verifying));
                match progress {
                    Some(p) => doc.text(
                        &format!("{}/s · {}", fmt::bytes(p.speed as u64), fmt::eta(p.eta)),
                        theme::MUTED,
                    ),
                    None => doc.text(&format!("Preparing {device}…"), theme::MUTED),
                }
                for f in failures {
                    doc.wrapped("✘ ", f, theme::ERROR);
                }
                doc.blank();
                doc.text("Esc to cancel", theme::MUTED);
            }
            Phase::Done {
                successful,
                failed,
                bytes,
            } => {
                doc.line(
                    if failed.is_empty() {
                        "Flash complete!"
                    } else {
                        "Flash finished with errors"
                    }
                    .bold(),
                );
                for d in successful {
                    doc.wrapped(
                        "✔ ",
                        &format!("{d}: {} written and verified", fmt::bytes(*bytes)),
                        theme::OK,
                    );
                }
                for d in failed {
                    doc.wrapped("✘ ", d, theme::ERROR);
                }
                doc.text(
                    "The drive has been unmounted and can be removed.",
                    theme::MUTED,
                );
                doc.blank();
                doc.button("Flash another", true, true, false);
            }
            Phase::Failed { message } => {
                doc.wrapped("✘ ", message, theme::ERROR);
                doc.blank();
                doc.button("Back", true, true, false);
            }
        }
    }
}

/// A progress bar `width` cells wide.
fn bar(percent: f64, width: usize, verifying: bool) -> Line<'static> {
    let filled = ((percent / 100.0) * width as f64)
        .round()
        .clamp(0.0, width as f64) as usize;
    let style = if verifying { theme::OK } else { theme::ACCENT };
    Line::from(vec![
        ratatui::text::Span::styled("█".repeat(filled), style),
        ratatui::text::Span::styled("░".repeat(width - filled), theme::MUTED),
    ])
}

fn launch(terminal: &mut DefaultTerminal, request: Request, tx: Tx) -> Result<Handle, EtcherError> {
    let image_path = request
        .image
        .path
        .clone()
        .ok_or_else(|| EtcherError::new(ErrorCode::Precondition, "select an image first"))?;
    // Same checks the helper will make, so problems show before the prompt.
    for device in &request.devices {
        let drive = etcher_drives::find(device)?;
        etcher_drives::check_for_flash(&drive, &request.image, request.allow_system)?;
    }

    let program = std::env::current_exe().map_err(|e| EtcherError::io("locating Etcher", e))?;
    let listener = HelperListener::new()?;
    let log_path = helper_log_path();
    let args = vec![
        "-v".to_string(),
        "helper".to_string(),
        "--connect".to_string(),
        listener.addr().to_string(),
        "--token-file".to_string(),
        listener.token_path().display().to_string(),
        "--log-file".to_string(),
        log_path.display().to_string(),
    ];
    let purpose = format!("to write to {}", request.devices.join(", "));
    let child = if elevate::needs_terminal() {
        super::suspended(terminal, || elevate::spawn(&program, &args, &purpose))?
    } else {
        elevate::spawn(&program, &args, &purpose)?
    };

    let handle = Handle::default();
    let thread_handle = handle.clone();
    std::thread::spawn(move || {
        feed(
            listener,
            child,
            request,
            image_path,
            log_path,
            thread_handle,
            tx,
        )
    });
    Ok(handle)
}

/// Waits for the helper, sends it the request, streams the image and relays
/// its events until the flash ends.
fn feed(
    listener: HelperListener,
    mut child: Elevated,
    request: Request,
    image_path: PathBuf,
    log_path: PathBuf,
    handle: Handle,
    tx: Tx,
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
            let _ = tx.send(Msg::Flash(Event::Failed { error }));
            child.wait();
            return;
        }
    };
    *handle.frames.lock().unwrap_or_else(|e| e.into_inner()) = Some(frames.clone());
    let _ = tx.send(Msg::FlashConnected);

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
        let _ = tx.send(Msg::Flash(event));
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
        let _ = tx.send(Msg::Flash(Event::Failed { error }));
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

/// A fresh log file for this flash's helper, created by us so it is ours to
/// read (the helper, running as root, appends to it). Kept afterwards for
/// troubleshooting.
fn helper_log_path() -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("etcher-helper-{stamp}.log"));
    let _ = std::fs::File::create(&path);
    path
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
