//! `etcher helper`: the elevated half of the terminal UI. Started by the UI
//! through `sudo` (UAC on Windows), it connects back over
//! [`etcher_core::ipc`], takes one flash or clone request, re-checks it as
//! if the UI were untrusted, and does the write — or, for a clone to a
//! file, streams the source drive's bytes back to the UI instead, so the
//! file itself is opened and written unprivileged (see
//! [`etcher_core::ipc::CloneDestination::File`]) — sending events back. It
//! never opens a user-supplied file itself. It exits when the request ends
//! or the UI goes away.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use etcher_core::ipc::{CloneDestination, CloneFileWritten, Request, StreamedImage, connect_to_ui};
use etcher_core::{CancelToken, ErrorCode, EtcherError, Event, EventSink, NdjsonSink, Result};
use etcher_drives::ImageRequirements;
use etcher_flash::{FlashOptions, Source, Target, TargetReader};

use crate::Exit;
use crate::write::OpenDrives;

pub fn run(connect: &str, token_file: &Path, background: bool) -> Result<Exit> {
    if background {
        fork_into_background()?;
    }
    detach();
    let mut conn = connect_to_ui(connect, token_file)?;
    // Report everything over the connection from here on, crashes included:
    // the UI cannot see our output.
    let events = Arc::new(NdjsonSink::new(conn.writer()?));
    report_panics(events.clone());

    let result = (|| {
        let request = conn.recv::<Request>()?.ok_or_else(|| {
            EtcherError::new(ErrorCode::Cancelled, "Etcher closed the connection")
        })?;
        match request {
            Request::Flash {
                image,
                devices,
                verify,
                allow_system,
            } => {
                let cancel = CancelToken::new();
                let (stream, root_position) = conn.into_image_stream(cancel.clone());
                let source = Source {
                    size: image.size,
                    compressed_size: image.compressed_size,
                    reader: Box::new(stream),
                    root_position,
                    block_map: image
                        .block_map
                        .as_ref()
                        .map(|ranges| ranges.iter().map(|&r| r.into()).collect()),
                };
                flash(
                    &image,
                    source,
                    &devices,
                    verify,
                    allow_system,
                    &*events,
                    &cancel,
                )
            }
            Request::Clone {
                source_device,
                destination,
                verify,
                allow_system,
            } => {
                let cancel = CancelToken::new();
                // Unlike `Flash`, nothing streams from the terminal UI to
                // this helper here, so there's no frame channel to carry a
                // cancel signal on. Nothing else reads `conn` from here on
                // (`events` already has its own cloned writer handle), so a
                // background thread can keep watching the same connection
                // for a `Request::Cancel` line for as long as the clone
                // runs.
                let watch_cancel = cancel.clone();
                std::thread::spawn(move || {
                    let mut conn = conn;
                    loop {
                        match conn.recv::<Request>() {
                            Ok(Some(Request::Cancel)) => {
                                watch_cancel.cancel();
                                return;
                            }
                            Ok(Some(_)) => continue,
                            Ok(None) | Err(_) => return,
                        }
                    }
                });
                clone(
                    &source_device,
                    &destination,
                    verify,
                    allow_system,
                    &*events,
                    &cancel,
                )
            }
            _ => Err(EtcherError::new(
                ErrorCode::Precondition,
                "expected a flash or clone request",
            )),
        }
    })();

    match result {
        Ok(()) => Ok(Exit::Success),
        Err(error) => {
            tracing::error!(%error, "flash failed");
            events.emit(Event::Failed {
                error: error.clone(),
            });
            Err(error)
        }
    }
}

/// Returns to `sudo` at once (it waits for the command it ran) and carries on
/// in a child with no terminal, so the UI can take the terminal back while
/// the helper connects to it.
fn fork_into_background() -> Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: called before any thread is started, so forking is sound;
        // the parent leaves without running destructors.
        match unsafe { libc::fork() } {
            -1 => {
                return Err(EtcherError::io(
                    "starting the helper",
                    std::io::Error::last_os_error(),
                ));
            }
            0 => {}
            _ => unsafe { libc::_exit(0) },
        }
        // Let go of the terminal (or sudo's pty): logs go to `--log-file`.
        let null = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/null")
            .map_err(|e| EtcherError::io("opening /dev/null", e))?;
        use std::os::fd::AsRawFd;
        for fd in 0..=2 {
            // SAFETY: duplicating a valid descriptor onto stdio.
            unsafe { libc::dup2(null.as_raw_fd(), fd) };
        }
    }
    Ok(())
}

/// Leaves the launching terminal's session and ignores hang-ups, so the
/// helper survives whatever started it.
fn detach() {
    #[cfg(unix)]
    // SAFETY: plain libc calls with no pointers.
    unsafe {
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
        libc::setsid();
    }
}

/// Sends a `Failed` event for a panic before the helper dies.
fn report_panics(events: Arc<NdjsonSink<std::net::TcpStream>>) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = format!("the helper crashed: {info}");
        tracing::error!("{message}");
        events.emit(Event::Failed {
            error: EtcherError::new(ErrorCode::ChildDied, message),
        });
        default(info);
    }));
}

fn flash(
    image: &StreamedImage,
    source: Source,
    devices: &[String],
    verify: bool,
    allow_system: bool,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<()> {
    let requirements = ImageRequirements {
        path: Some(PathBuf::from(&image.path)),
        size: image.size,
        is_size_estimated: image.is_size_estimated,
        compressed_size: image.compressed_size,
        recommended_drive_size: image.recommended_drive_size,
        block_map: None, // only used for size/compatibility checks here
    };
    let (drives, targets) = OpenDrives::open(&requirements, devices, allow_system)?;
    let options = FlashOptions {
        verify,
        ..FlashOptions::default()
    };
    let result = etcher_flash::flash_source(source, targets, &options, events, cancel);
    drives.finish();
    result.map(|_| ())
}

/// Reads `source_device` raw and writes it to `destination`: another drive
/// (same as a `Flash` destination — both ends already privileged, so there's
/// no user-supplied path for the helper to blindly trust) or back over a
/// second connection to the file the UI itself opens (see
/// [`CloneDestination::File`]'s doc for why).
fn clone(
    source_device: &str,
    destination: &CloneDestination,
    verify: bool,
    allow_system: bool,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<()> {
    let source_drive = etcher_drives::find(source_device)?;
    let block_device = etcher_drives::open_for_read(&source_drive)?;
    let root_position = Arc::new(AtomicU64::new(0));
    let source = Source {
        size: Some(source_drive.size),
        compressed_size: None,
        reader: Box::new(TargetReader::new(
            block_device,
            source_drive.size,
            root_position.clone(),
        )),
        root_position,
        block_map: None,
    };

    match destination {
        CloneDestination::Drive { device } => {
            if *device == source_drive.device {
                return Err(EtcherError::new(
                    ErrorCode::InvalidDestination,
                    format!("{device} is the source drive"),
                ));
            }
            let requirements = ImageRequirements {
                size: Some(source_drive.size),
                ..Default::default()
            };
            let (drives, targets) =
                OpenDrives::open(&requirements, std::slice::from_ref(device), allow_system)?;
            let options = FlashOptions {
                verify,
                ..FlashOptions::default()
            };
            let result = etcher_flash::flash_source(source, targets, &options, events, cancel);
            drives.finish();
            result.map(|_| ())
        }
        CloneDestination::File { addr, token_path } => {
            // Verify and retries are both forced off here, not just left at
            // the caller's request: `RemoteFileTarget` can't read anything
            // back to compare against (nothing flows this connection's way
            // except one short "written" acknowledgement at the very end),
            // and resending a chunk after a failed send would duplicate
            // bytes in the UI's file — there's no offset to seek to on a
            // one-way stream. Accepted because a loopback send failing at
            // all effectively means the UI process is gone, so a retry
            // wouldn't have helped anyway.
            let target = RemoteFileTarget::connect(addr, Path::new(token_path))?;
            let options = FlashOptions {
                verify: false,
                retries: 0,
                ..FlashOptions::default()
            };
            let targets: Vec<Box<dyn Target>> = vec![Box::new(target)];
            etcher_flash::flash_source(source, targets, &options, events, cancel).map(|_| ())
        }
    }
}

/// The clone-to-file half of [`clone`]: a [`Target`] that streams writes
/// back to the terminal UI over a second connection instead of touching the
/// filesystem itself, so the user-chosen destination path is never opened
/// by this (possibly root) process. See [`CloneDestination::File`].
struct RemoteFileTarget {
    conn: etcher_core::ipc::Connection,
    frames: etcher_core::ipc::FrameSender,
    ended: bool,
}

impl RemoteFileTarget {
    fn connect(addr: &str, token_path: &Path) -> Result<Self> {
        let conn = connect_to_ui(addr, token_path)?;
        let frames = conn.frame_sender()?;
        Ok(Self {
            conn,
            frames,
            ended: false,
        })
    }
}

fn io_err(error: EtcherError) -> std::io::Error {
    std::io::Error::other(error.message)
}

impl Target for RemoteFileTarget {
    fn name(&self) -> &str {
        "the selected destination"
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> std::io::Result<()> {
        self.frames.data(offset, buf).map_err(io_err)
    }

    fn read_at(&mut self, _offset: u64, _buf: &mut [u8]) -> std::io::Result<()> {
        Err(std::io::Error::other(
            "a file destination can't be read back to verify it over this connection",
        ))
    }

    fn finish(&mut self) -> std::io::Result<()> {
        self.frames.end().map_err(io_err)?;
        self.ended = true;
        // Blocks until the UI confirms the file is flushed, so this doesn't
        // report success before the bytes are actually durable on the
        // user's disk.
        self.conn
            .recv::<CloneFileWritten>()
            .map_err(io_err)?
            .ok_or_else(|| {
                std::io::Error::other("the destination connection closed before confirming")
            })?;
        Ok(())
    }
}

impl Drop for RemoteFileTarget {
    fn drop(&mut self) {
        // If `finish()` never ran (an error or cancellation partway
        // through), tell the UI's reading loop to stop instead of leaving
        // it blocked forever waiting for frames that will never come.
        if !self.ended {
            let _ = self.frames.cancel();
        }
    }
}
