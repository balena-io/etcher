//! The GUI's elevated-helper flash path (Linux and Windows): everything
//! macOS's `App::begin_flash` does in-process, `authopen` aside. Runs a
//! `etcher helper` subprocess over the same IPC `crate::flash_client` the
//! terminal UI drives, started with `crate::elevate::spawn_graphical`
//! instead of a terminal `sudo` prompt — `pkexec` on Linux, the UAC dialog
//! on Windows, both their own windows, so (unlike the terminal UI) nothing
//! here needs to hand a terminal back to anything first.
//!
//! Must run off the egui UI thread: both `spawn_graphical` and
//! `flash_client::feed`'s own setup can block for as long as the
//! authorization prompt is on screen.

use std::path::PathBuf;
use std::sync::Arc;

use etcher_core::{EtcherError, Event};
use etcher_drives::ImageRequirements;
use etcher_image::{DownloadState, SourceMetadata};

use super::Msg;

/// Checks the request, starts the helper (graphically elevated) and the
/// threads that feed it, and reports back on `tx`: [`Msg::FlashHandle`] once
/// started (for the Cancel button), then [`Msg::FlashConnected`] once the
/// helper connects, then [`Msg::Flash`] for every event. A failure before
/// any of that arrives only as `Msg::Flash(Event::Failed { .. })`, same as
/// a failure the helper itself reports — callers don't need to tell the
/// two apart.
///
/// `download`, when the selected image is still a streaming URL download in
/// progress, is a cheap `(Arc<DownloadState>, u64)` snapshot (not the
/// `StreamingDownload` itself — `App` keeps that alive on its own side, so a
/// retry after a failed/cancelled flash can reuse the same still-running
/// download) — see `flash_client::Request::download`.
pub fn begin(
    path: PathBuf,
    metadata: SourceMetadata,
    devices: Vec<String>,
    allow_system: bool,
    download: Option<(Arc<DownloadState>, u64)>,
    tx: std::sync::mpsc::Sender<Msg>,
) {
    std::thread::spawn(move || {
        let result = (|| -> Result<(), EtcherError> {
            let image = ImageRequirements::new(&path, &metadata);
            // Same checks the helper will make, so problems show before the
            // prompt (mirrors `tui::flash::launch`).
            for device in &devices {
                let drive = etcher_drives::find(device)?;
                etcher_drives::check_for_flash(&drive, &image, allow_system)?;
            }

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

            let request = crate::flash_client::Request {
                image,
                devices,
                allow_system,
                download,
            };
            let connected_tx = tx.clone();
            let event_tx = tx.clone();
            let handle = crate::flash_client::feed(
                listener,
                child,
                request,
                path,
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
