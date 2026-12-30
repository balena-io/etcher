//! Step 3 for a drive: check the request here (for friendly errors before
//! any password prompt), start the elevated helper, hand it the request,
//! then read and decompress the image *here* and stream it to the helper,
//! relaying its events to the UI.
//!
//! The UI reads the image because it has the user's permission to (the user
//! picked it); the root helper may not (macOS privacy protection, network
//! drives) and should not open arbitrary paths anyway. The helper re-checks
//! the request itself; nothing here is trusted by it.

use etcher_core::ipc::HelperListener;
use etcher_core::{EtcherError, ErrorCode, Event, FlashPhase, FlashProgress};
use etcher_drives::{Status, StatusInfo};
use ratatui::DefaultTerminal;
use ratatui::style::Stylize;
use ratatui::text::Line;

use super::doc::Doc;
use super::{Msg, Tx, fmt, theme};
use crate::elevate;
use crate::flash_client;

/// What to write where, after the user confirmed. An alias, not a copy: the
/// GUI's flash path builds the same `flash_client::Request`.
pub type Request = flash_client::Request;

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

pub struct FlashStep {
    pub phase: Phase,
    running: Option<flash_client::Handle>,
}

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
            running.cancel();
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

fn launch(
    terminal: &mut DefaultTerminal,
    request: Request,
    tx: Tx,
) -> Result<flash_client::Handle, EtcherError> {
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
    let log_path = flash_client::helper_log_path();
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

    let connected_tx = tx.clone();
    let event_tx = tx;
    Ok(flash_client::feed(
        listener,
        child,
        request,
        image_path,
        log_path,
        move || {
            let _ = connected_tx.send(Msg::FlashConnected);
        },
        move |event| {
            let _ = event_tx.send(Msg::Flash(event));
        },
    ))
}
