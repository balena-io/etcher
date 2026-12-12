//! `etcher helper`: the elevated half of the terminal UI. Started by the UI
//! through `sudo` (UAC on Windows), it connects back over
//! [`etcher_core::ipc`], takes one flash request, re-checks it as if the UI
//! were untrusted, and writes the image the UI streams to it, sending events
//! back. It never opens the image file itself. It exits when the flash ends
//! or the UI goes away.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use etcher_core::ipc::{Request, StreamedImage, connect_to_ui};
use etcher_core::{CancelToken, EtcherError, ErrorCode, Event, EventSink, NdjsonSink, Result};
use etcher_drives::ImageRequirements;
use etcher_flash::{FlashOptions, Source};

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
        let Request::Flash {
            image,
            devices,
            verify,
            allow_system,
        } = request
        else {
            return Err(EtcherError::new(
                ErrorCode::Precondition,
                "expected a flash request",
            ));
        };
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
