//! A file that's still being written to by a background download, and a
//! reader that tails it: blocks past the current end of file until either
//! more bytes arrive or the download reaches a terminal state, instead of
//! returning a premature `Ok(0)` the way reading a plain, finished file
//! would. This is what lets `Image::open` and the flash pipeline start
//! working through a download before it's finished, while still reading
//! it as an ordinary sequential `Read` — no change needed on their side
//! beyond the source of bytes.
//!
//! Only sequential access is supported (no seeking): that's all a
//! growing-file consumer needs, and it's much simpler than making an
//! arbitrary byte range block-until-available. A consumer that needs to
//! seek near the end of the file (a top-level zip's central directory, via
//! the `zip` crate) would block until the download is essentially done
//! anyway, gaining nothing — see `url_source`'s module doc for why a
//! top-level zip from a URL instead goes through the same local-header
//! streaming scanner nested zips already use.

use std::io::{self, Read};
use std::sync::{Arc, Condvar, Mutex};

use etcher_core::{EtcherError, Result};

#[derive(Default, Debug)]
struct Progress {
    /// Bytes confirmed written to the backing file so far.
    written: u64,
    /// `None` while still downloading; `Some` once it's reached a final
    /// state, successful or not (including cancellation).
    outcome: Option<std::result::Result<(), EtcherError>>,
}

/// Shared between the download thread (which calls [`advance`](Self::advance)
/// and [`finish`](Self::finish)) and any number of [`GrowingReader`]s tailing
/// the same file.
#[derive(Debug)]
pub struct DownloadState {
    progress: Mutex<Progress>,
    changed: Condvar,
}

impl DownloadState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            progress: Mutex::new(Progress::default()),
            changed: Condvar::new(),
        })
    }

    /// A state that's already finished — used when there's nothing to
    /// pipeline (no `Content-Length`, so the whole file was downloaded
    /// before any reader could start).
    pub fn finished(outcome: Result<()>) -> Arc<Self> {
        let state = Self::new();
        state.finish(outcome);
        state
    }

    /// Called by the download thread after each chunk is durably written.
    pub fn advance(&self, written: u64) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.written = written;
        self.changed.notify_all();
    }

    /// Called by the download thread exactly once, when it stops for any
    /// reason: done, a network error, or cancellation.
    pub fn finish(&self, outcome: Result<()>) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.outcome = Some(outcome);
        self.changed.notify_all();
    }

    /// Non-blocking: has the download reached a terminal state yet
    /// (success, error, or cancellation)? For a caller that wants to show
    /// an in-progress download UI (a spinner, a Cancel button) until the
    /// download has actually finished, not just until enough of it has
    /// arrived to read metadata from.
    pub fn is_finished(&self) -> bool {
        let progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.outcome.is_some()
    }

    /// Blocks until more than `position` bytes have been written, or the
    /// download has reached a terminal state. Returns the bytes confirmed
    /// written and, if finished, the outcome.
    fn wait_past(&self, position: u64) -> (u64, Option<Result<()>>) {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        while progress.written <= position && progress.outcome.is_none() {
            progress = self
                .changed
                .wait(progress)
                .unwrap_or_else(|e| e.into_inner());
        }
        (progress.written, progress.outcome.clone())
    }
}

/// Tails a file a download is still writing to. Reading past the current
/// end blocks (see the module doc) instead of returning early; once the
/// download finishes, it behaves like a normal, complete file — including
/// surfacing the download's own error, if it had one, as this reader's.
pub struct GrowingReader {
    file: std::fs::File,
    position: u64,
    state: Arc<DownloadState>,
}

impl GrowingReader {
    pub fn open(path: &std::path::Path, state: Arc<DownloadState>) -> Result<Self> {
        let file = std::fs::File::open(path)
            .map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
        Ok(Self {
            file,
            position: 0,
            state,
        })
    }
}

impl Read for GrowingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.file.read(buf)?;
            if n > 0 {
                self.position += n as u64;
                return Ok(n);
            }
            // At the current end of file: wait for more, or the end.
            let (written, outcome) = self.state.wait_past(self.position);
            if written > self.position {
                continue; // More has been written since; the next read sees it.
            }
            return match outcome {
                Some(Ok(())) => Ok(0), // Genuinely finished.
                Some(Err(e)) => Err(io::Error::other(e)),
                None => unreachable!("wait_past only returns once written or outcome changed"),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Duration;

    #[test]
    fn reads_bytes_written_after_the_read_started() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("growing");
        std::fs::write(&path, b"").unwrap();
        let state = DownloadState::new();

        let mut reader = GrowingReader::open(&path, state.clone()).unwrap();
        let writer_path = path.clone();
        let writer_state = state.clone();
        let writer = std::thread::spawn(move || {
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .open(&writer_path)
                .unwrap();
            for chunk in [b"hello ", b"world!"] {
                std::thread::sleep(Duration::from_millis(20));
                file.write_all(chunk).unwrap();
                file.flush().unwrap();
                writer_state.advance(file.metadata().unwrap().len());
            }
            writer_state.finish(Ok(()));
        });

        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        writer.join().unwrap();
        assert_eq!(out, b"hello world!");
    }

    #[test]
    fn a_failed_download_is_surfaced_to_the_reader() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("growing");
        std::fs::write(&path, b"partial").unwrap();
        let state = DownloadState::new();
        state.finish(Err(EtcherError::new(
            etcher_core::ErrorCode::InvalidSource,
            "connection dropped",
        )));

        let mut reader = GrowingReader::open(&path, state).unwrap();
        let mut buf = [0u8; 7];
        reader.read_exact(&mut buf).unwrap(); // the 7 bytes already on disk read fine
        let err = reader.read(&mut buf).unwrap_err();
        assert!(err.to_string().contains("connection dropped"));
    }

    #[test]
    fn an_already_finished_download_never_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("growing");
        std::fs::write(&path, b"done").unwrap();
        let state = DownloadState::finished(Ok(()));

        let mut reader = GrowingReader::open(&path, state).unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, b"done");
    }
}
