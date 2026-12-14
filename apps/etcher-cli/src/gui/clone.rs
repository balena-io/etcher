//! The GUI's elevated-helper clone path (Linux and Windows): the
//! `clone::begin` counterpart of `flash::begin`. Same elevation mechanism
//! (`crate::elevate::spawn_graphical` — `pkexec` on Linux, the UAC dialog on
//! Windows), different IPC shape: `crate::flash_client::feed_clone` instead
//! of `feed`, since a clone has no image for this process to stream to the
//! helper (see `etcher_core::ipc::CloneDestination`'s doc for the full
//! reasoning, especially the file-destination case).

use etcher_core::{EtcherError, Event};

use super::{CloneDestinationKind, Msg};
use crate::flash_client::{CloneRequest, CloneRequestDestination};

/// Checks the request, starts the helper (graphically elevated) and the
/// threads that feed it, and reports back on `tx`: [`Msg::FlashHandle`] once
/// started (for the Cancel button), then [`Msg::FlashConnected`] once the
/// helper connects, then [`Msg::Flash`] for every event — the same message
/// shapes `flash::begin` uses, since both front ends relay through the same
/// `Phase`/progress machinery regardless of which operation produced it.
pub fn begin(
    source_device: String,
    destination: CloneDestinationKind,
    allow_system: bool,
    tx: std::sync::mpsc::Sender<Msg>,
) {
    std::thread::spawn(move || {
        let result = (|| -> Result<(), EtcherError> {
            let destination = match destination {
                CloneDestinationKind::Drive(dest) => {
                    CloneRequestDestination::Drive(dest.drive.device)
                }
                CloneDestinationKind::File(path) => CloneRequestDestination::File(path),
            };

            let program =
                std::env::current_exe().map_err(|e| EtcherError::io("locating Etcher", e))?;
            let listener = etcher_core::ipc::HelperListener::new()?;
            let log_path = crate::flash_client::helper_log_path();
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
            let child = crate::elevate::spawn_graphical(&program, &args)?;

            let request = CloneRequest {
                source_device,
                destination,
                allow_system,
            };
            let connected_tx = tx.clone();
            let event_tx = tx.clone();
            let handle = crate::flash_client::feed_clone(
                listener,
                child,
                request,
                log_path,
                move || {
                    let _ = connected_tx.send(Msg::FlashConnected);
                },
                move |event| {
                    let _ = event_tx.send(Msg::Flash(event));
                },
            );
            let _ = tx.send(Msg::FlashHandle(handle));
            Ok(())
        })();
        if let Err(error) = result {
            let _ = tx.send(Msg::Flash(Event::Failed { error }));
        }
    });
}
