//! The channel between the unprivileged terminal UI and the elevated `etcher helper`.
//!
//! The terminal UI listens on a loopback TCP port and writes a random 256-bit token
//! to a file only the user can read (0600 in a 0700 folder). It then starts
//! the helper elevated, passing the port and the token file's path, never
//! the token itself, because command lines are visible to other processes.
//! The helper connects, sends the token, and the terminal UI accepts exactly one
//! connection that presents it. Everything after that is NDJSON:
//! [`Request`]s one way, [`crate::Event`]s the other, except that after a
//! [`Request::Flash`] the terminal UI streams the image itself as binary frames
//! ([`FrameSender`] / [`Connection::into_image_stream`]). The helper never
//! opens the image: macOS privacy protection would stop root reading the
//! user's Downloads folder anyway, and a root process that opens whatever
//! path it is given is a confused deputy waiting to happen.
//!
//! This replaces Etcher's helper WebSocket, which any local process could
//! connect to (`etcher/lib/util/api.ts`: `ETCHER_SERVER_ID` is never checked).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{ErrorCode, EtcherError, Result};

/// Messages from the terminal UI to the helper.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    /// First message on the connection, sent by the helper to prove it was
    /// started by this terminal UI.
    Hello { token: String },
    /// Write the image that follows as frames to `devices` (device paths as
    /// listed by `etcher drives list`).
    Flash {
        image: StreamedImage,
        devices: Vec<String>,
        verify: bool,
    },
    /// Read `source_device` raw and write it to `destination`. Unlike
    /// `Flash`, nothing streams from the terminal UI to the helper first —
    /// the helper opens the source drive itself (already privileged, same
    /// as any `Flash` destination), so this message is enough to start.
    Clone {
        source_device: String,
        destination: CloneDestination,
        /// Ignored (forced off) when `destination` is `File`: there's
        /// nothing to read back and compare against over a one-way stream.
        verify: bool,
    },
    /// Stops whatever `Flash` or `Clone` request is running. For `Flash`
    /// (and a `Clone` with a `Drive` destination), this rides in on the
    /// image-frame stream itself (`FrameSender::cancel`); a `Clone` with a
    /// `File` destination has no such stream running the other way, so the
    /// helper keeps listening for this message on the main connection for
    /// as long as the request is in flight.
    Cancel,
}

/// Where a [`Request::Clone`]'s bytes end up.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CloneDestination {
    /// The helper opens this drive itself and writes to it directly, same
    /// as a `Flash` destination — both ends are already privileged, so
    /// there's no user-supplied path for the helper to blindly trust here.
    Drive { device: String },
    /// The helper never learns this file's path at all: it only gets a
    /// second loopback address (a fresh [`HelperListener`] the terminal UI
    /// opens just for this) to connect to and stream the source drive's
    /// bytes back over, so the file itself is opened and written by the
    /// unprivileged side that's already allowed to touch the user's
    /// filesystem — the same reasoning as "the helper never opens the
    /// image" for `Flash`, just in the opposite direction.
    File { addr: String, token_path: String },
}

/// Sent back over a `File` clone's data connection once every byte has been
/// written and flushed to disk, so the helper's `finish()` doesn't report
/// success before the file is actually durable.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CloneFileWritten;

/// What the helper needs to know about the image the terminal UI streams to it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct StreamedImage {
    pub name: String,
    /// Where the terminal UI read it from: shown to the user and used to refuse
    /// writing to the drive that holds it. The helper never opens it.
    pub path: String,
    pub size: Option<u64>,
    pub is_size_estimated: bool,
    pub compressed_size: Option<u64>,
    pub recommended_drive_size: Option<u64>,
    /// Mapped byte ranges from the image's `.bmap`, if it has one: writing
    /// skips everything outside them (etcher-sdk's sparse writes). Sorted,
    /// merged, non-overlapping.
    pub block_map: Option<Vec<MappedRange>>,
}

/// One merged, mapped byte range (`start..end`) from an image's block map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MappedRange {
    pub start: u64,
    pub end: u64,
}

impl From<(u64, u64)> for MappedRange {
    fn from((start, end): (u64, u64)) -> Self {
        Self { start, end }
    }
}

impl From<MappedRange> for (u64, u64) {
    fn from(range: MappedRange) -> Self {
        (range.start, range.end)
    }
}

/// Frame header: data length (u32, little-endian) and bytes consumed from
/// the compressed file so far (u64). Length 0 ends the image; `CANCEL` stops.
const FRAME_HEADER: usize = 12;
const FRAME_CANCEL: u32 = u32::MAX;
const MAX_FRAME: u32 = 16 << 20;

/// The most a single NDJSON message (a `Request` or an `Event`) may be
/// before [`Connection::recv`] gives up on it. Real messages are at most a
/// few hundred bytes (an image path, a few flags, a device list); this
/// leaves generous room while still bounding how much memory an
/// unauthenticated loopback peer can make a `recv` call allocate.
const MAX_MESSAGE_LEN: u64 = 1 << 20;

fn ipc_err(msg: impl Into<String>) -> EtcherError {
    EtcherError::new(ErrorCode::ChildDied, msg)
}

/// One end of the channel: newline-delimited JSON over TCP.
pub struct Connection {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
}

impl Connection {
    fn new(stream: TcpStream) -> Result<Self> {
        let writer = stream
            .try_clone()
            .map_err(|e| EtcherError::io("helper connection", e))?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
        })
    }

    pub fn send<T: Serialize>(&mut self, message: &T) -> Result<()> {
        let mut line = serde_json::to_vec(message).expect("messages serialise");
        line.push(b'\n');
        self.writer
            .write_all(&line)
            .and_then(|()| self.writer.flush())
            .map_err(|e| ipc_err(format!("sending to the helper: {e}")))
    }

    /// The next message, or `None` when the other side has closed.
    ///
    /// Reads at most [`MAX_MESSAGE_LEN`] bytes looking for the terminating
    /// newline, via `Read::take`, instead of `BufRead::read_line`'s own
    /// unbounded growth: a peer that connects (pre-authentication, this
    /// runs before the token is even checked) and streams data with no
    /// newline could otherwise make this allocate without bound for as
    /// long as the caller's own read timeout allows, exhausting memory
    /// before ever presenting a token.
    pub fn recv<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        let mut line = String::new();
        match (&mut self.reader).take(MAX_MESSAGE_LEN).read_line(&mut line) {
            Ok(0) => Ok(None),
            Ok(_) if !line.ends_with('\n') => Err(ipc_err(
                "message from the other side was too large or the connection closed mid-message",
            )),
            Ok(_) => serde_json::from_str(&line)
                .map(Some)
                .map_err(|e| ipc_err(format!("bad message from the other side: {e}"))),
            Err(e) => Err(ipc_err(format!("reading from the helper: {e}"))),
        }
    }

    /// A second handle for writing, e.g. to send events from another thread.
    pub fn writer(&self) -> Result<TcpStream> {
        self.writer
            .try_clone()
            .map_err(|e| EtcherError::io("helper connection", e))
    }
}

impl Connection {
    /// A cloneable handle for streaming the image to the helper.
    pub fn frame_sender(&self) -> Result<FrameSender> {
        Ok(FrameSender(std::sync::Arc::new(std::sync::Mutex::new(
            self.writer()?,
        ))))
    }

    /// Helper side: turns the frames that follow a [`Request::Flash`] into a
    /// byte stream. A background thread keeps reading after the image ends,
    /// so a cancel frame (or the terminal UI going away) also stops verification.
    pub fn into_image_stream(
        mut self,
        cancel: crate::CancelToken,
    ) -> (ImageStream, std::sync::Arc<std::sync::atomic::AtomicU64>) {
        use std::io::Read;
        let root = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (tx, rx) = std::sync::mpsc::sync_channel::<Option<Vec<u8>>>(16);
        let root_writer = root.clone();
        std::thread::spawn(move || {
            let mut ended = false;
            loop {
                let mut header = [0u8; FRAME_HEADER];
                if self.reader.read_exact(&mut header).is_err() {
                    // The terminal UI went away: stop, unless the flash already finished.
                    cancel.cancel();
                    return;
                }
                let len = u32::from_le_bytes(header[..4].try_into().unwrap());
                let position = u64::from_le_bytes(header[4..].try_into().unwrap());
                match len {
                    FRAME_CANCEL => {
                        cancel.cancel();
                        return;
                    }
                    0 => {
                        if !ended {
                            ended = true;
                            let _ = tx.send(None);
                        }
                    }
                    n if n <= MAX_FRAME && !ended => {
                        let mut data = vec![0u8; n as usize];
                        if self.reader.read_exact(&mut data).is_err() {
                            cancel.cancel();
                            return;
                        }
                        root_writer.store(position, std::sync::atomic::Ordering::Relaxed);
                        if tx.send(Some(data)).is_err() {
                            return; // The flash stopped reading.
                        }
                    }
                    _ => {
                        cancel.cancel();
                        return;
                    }
                }
            }
        });
        (
            ImageStream {
                rx,
                buf: Vec::new(),
                pos: 0,
                done: false,
            },
            root,
        )
    }
}

/// Helper side: the image bytes the terminal UI is streaming.
pub struct ImageStream {
    rx: std::sync::mpsc::Receiver<Option<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
    done: bool,
}

impl std::io::Read for ImageStream {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while self.pos == self.buf.len() {
            if self.done {
                return Ok(0);
            }
            match self.rx.recv() {
                Ok(Some(data)) => {
                    self.buf = data;
                    self.pos = 0;
                }
                Ok(None) => self.done = true,
                Err(_) => {
                    // Not `Interrupted`: readers retry that, and this is final.
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::BrokenPipe,
                        "the image stream from Etcher stopped",
                    ));
                }
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// UI side: sends image frames (and cancel) to the helper. Cloneable so the
/// Cancel button can interrupt the streaming thread.
#[derive(Clone)]
pub struct FrameSender(std::sync::Arc<std::sync::Mutex<TcpStream>>);

impl FrameSender {
    fn send(&self, len: u32, position: u64, data: &[u8]) -> Result<()> {
        let mut header = [0u8; FRAME_HEADER];
        header[..4].copy_from_slice(&len.to_le_bytes());
        header[4..].copy_from_slice(&position.to_le_bytes());
        let mut stream = self.0.lock().unwrap_or_else(|e| e.into_inner());
        stream
            .write_all(&header)
            .and_then(|()| stream.write_all(data))
            .map_err(|e| ipc_err(format!("sending the image to the helper: {e}")))
    }

    /// Sends a chunk of the image. `position` is how far into the
    /// (compressed) file the reader is, for progress.
    pub fn data(&self, position: u64, data: &[u8]) -> Result<()> {
        for chunk in data.chunks(MAX_FRAME as usize) {
            self.send(chunk.len() as u32, position, chunk)?;
        }
        Ok(())
    }

    pub fn end(&self) -> Result<()> {
        self.send(0, 0, &[])
    }

    pub fn cancel(&self) -> Result<()> {
        self.send(FRAME_CANCEL, 0, &[])
    }
}

/// UI side: waits for the elevated helper to connect.
pub struct HelperListener {
    listener: TcpListener,
    token: String,
    dir: PathBuf,
    token_path: PathBuf,
}

impl HelperListener {
    pub fn new() -> Result<Self> {
        let io = |e| EtcherError::io("preparing the helper connection", e);
        let listener = TcpListener::bind("127.0.0.1:0").map_err(io)?;
        let token = random_hex(32)?;
        let dir = std::env::temp_dir().join(format!("etcher-{}", random_hex(8)?));
        create_private_dir(&dir).map_err(io)?;
        let token_path = dir.join("token");
        write_private_file(&token_path, token.as_bytes()).map_err(io)?;
        Ok(Self {
            listener,
            token,
            dir,
            token_path,
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.listener
            .local_addr()
            .expect("bound listener has an address")
    }

    pub fn token_path(&self) -> &Path {
        &self.token_path
    }

    /// Waits up to `timeout` for a connection that presents the token.
    /// `still_waiting` is polled so a cancelled password prompt ends the wait
    /// early. Connections with a wrong token are dropped and ignored.
    pub fn accept(
        &self,
        timeout: Duration,
        mut still_waiting: impl FnMut() -> bool,
    ) -> Result<Connection> {
        let io = |e| EtcherError::io("waiting for the helper", e);
        self.listener.set_nonblocking(true).map_err(io)?;
        let deadline = Instant::now() + timeout;
        loop {
            match self.listener.accept() {
                Ok((stream, peer)) if peer.ip().is_loopback() => {
                    stream.set_nonblocking(false).map_err(io)?;
                    if let Some(conn) = self.authenticate(stream) {
                        return Ok(conn);
                    }
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(io(e)),
            }
            if !still_waiting() {
                return Err(EtcherError::new(
                    ErrorCode::Cancelled,
                    "authorisation was cancelled or the helper failed to start",
                ));
            }
            if Instant::now() >= deadline {
                return Err(EtcherError::new(
                    ErrorCode::Cancelled,
                    "timed out waiting for authorisation",
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn authenticate(&self, stream: TcpStream) -> Option<Connection> {
        stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        let mut conn = Connection::new(stream).ok()?;
        match conn.recv::<Request>() {
            Ok(Some(Request::Hello { token }))
                if constant_time_eq(token.as_bytes(), self.token.as_bytes()) =>
            {
                conn.reader.get_ref().set_read_timeout(None).ok()?;
                Some(conn)
            }
            _ => None,
        }
    }
}

impl Drop for HelperListener {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Helper side: connects to the terminal UI at `addr` (loopback only) and proves
/// itself with the token read from `token_path`.
pub fn connect_to_ui(addr: &str, token_path: &Path) -> Result<Connection> {
    let addr: SocketAddr = addr.parse().map_err(|_| {
        EtcherError::new(ErrorCode::Precondition, format!("{addr} is not an address"))
    })?;
    if !addr.ip().is_loopback() {
        // Never take orders from another machine.
        return Err(EtcherError::new(
            ErrorCode::Precondition,
            "the helper only connects to this machine",
        ));
    }
    let token = std::fs::read_to_string(token_path)
        .map_err(|e| EtcherError::io(format!("reading {}", token_path.display()), e))?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| EtcherError::io("connecting to Etcher", e))?;
    let mut conn = Connection::new(stream)?;
    conn.send(&Request::Hello {
        token: token.trim().to_string(),
    })?;
    Ok(conn)
}

fn random_hex(bytes: usize) -> Result<String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf)
        .map_err(|e| EtcherError::new(ErrorCode::Io, format!("no secure random numbers: {e}")))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(dir)
    }
    // Windows: the per-user temp folder is already private to the user.
    #[cfg(not(unix))]
    std::fs::DirBuilder::new().create(dir)
}

fn write_private_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A peer that never presents a token but keeps streaming data with no
    /// newline must not make `recv` grow its buffer without bound: before
    /// the fix, `BufRead::read_line` kept allocating for as long as the
    /// caller's read timeout allowed, which for `authenticate` is 5
    /// seconds of attacker-controlled data.
    #[test]
    fn recv_refuses_an_oversized_message_instead_of_growing_without_bound() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let sender = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            // More than MAX_MESSAGE_LEN, no newline anywhere in it.
            let chunk = vec![b'a'; 1 << 16];
            for _ in 0..(MAX_MESSAGE_LEN as usize / chunk.len() + 2) {
                if stream.write_all(&chunk).is_err() {
                    break; // The reader gave up and closed its end; fine.
                }
            }
        });
        let (stream, _) = listener.accept().unwrap();
        let mut conn = Connection::new(stream).unwrap();
        let err = conn.recv::<Request>().unwrap_err();
        assert!(err.message.contains("too large"));
        sender.join().unwrap();
    }

    #[test]
    fn helper_with_token_is_accepted() {
        let listener = HelperListener::new().unwrap();
        let addr = listener.addr().to_string();
        let token_path = listener.token_path().to_path_buf();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&token_path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let helper = std::thread::spawn(move || {
            let mut conn = connect_to_ui(&addr, &token_path).unwrap();
            conn.recv::<Request>().unwrap()
        });
        let mut ui = listener.accept(Duration::from_secs(5), || true).unwrap();
        ui.send(&Request::Cancel).unwrap();
        assert!(matches!(helper.join().unwrap(), Some(Request::Cancel)));
    }

    #[test]
    fn image_frames_round_trip_and_cancel() {
        use std::io::Read;
        let listener = HelperListener::new().unwrap();
        let addr = listener.addr().to_string();
        let token_path = listener.token_path().to_path_buf();
        let helper = std::thread::spawn(move || {
            let conn = connect_to_ui(&addr, &token_path).unwrap();
            let cancel = crate::CancelToken::new();
            let (mut stream, root) = conn.into_image_stream(cancel.clone());
            let mut data = Vec::new();
            stream.read_to_end(&mut data).unwrap();
            let position = root.load(std::sync::atomic::Ordering::Relaxed);
            // After the image ends, a cancel frame still gets through.
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(10));
            }
            (data, position)
        });
        let ui = listener.accept(Duration::from_secs(5), || true).unwrap();
        let frames = ui.frame_sender().unwrap();
        frames.data(3, b"abc").unwrap();
        frames.data(7, b"defg").unwrap();
        frames.end().unwrap();
        frames.cancel().unwrap();
        let (data, position) = helper.join().unwrap();
        assert_eq!(data, b"abcdefg");
        assert_eq!(position, 7);
    }

    #[test]
    fn wrong_token_is_ignored() {
        let listener = HelperListener::new().unwrap();
        let addr = listener.addr();
        let impostor = std::thread::spawn(move || {
            let mut conn = Connection::new(TcpStream::connect(addr).unwrap()).unwrap();
            conn.send(&Request::Hello {
                token: "guess".into(),
            })
            .unwrap();
        });
        let result = listener.accept(Duration::from_millis(800), || true);
        impostor.join().unwrap();
        assert!(result.is_err(), "an impostor must not be accepted");
    }

    #[test]
    fn helper_refuses_remote_addresses() {
        let err = match connect_to_ui("192.0.2.1:9", Path::new("/nonexistent")) {
            Err(e) => e,
            Ok(_) => panic!("must refuse"),
        };
        assert_eq!(err.code, ErrorCode::Precondition);
    }

    #[test]
    fn cancelled_prompt_ends_the_wait() {
        let listener = HelperListener::new().unwrap();
        let err = match listener.accept(Duration::from_secs(30), || false) {
            Err(e) => e,
            Ok(_) => panic!("nothing connected"),
        };
        assert_eq!(err.code, ErrorCode::Cancelled);
    }

    #[test]
    fn clone_file_destination_round_trips_through_json() {
        let request = Request::Clone {
            source_device: "/dev/disk4".into(),
            destination: CloneDestination::File {
                addr: "127.0.0.1:9".into(),
                token_path: "/tmp/token".into(),
            },
            verify: false,
        };
        let text = serde_json::to_string(&request).unwrap();
        let back: Request = serde_json::from_str(&text).unwrap();
        match back {
            Request::Clone {
                source_device,
                destination: CloneDestination::File { addr, token_path },
                verify,
            } => {
                assert_eq!(source_device, "/dev/disk4");
                assert_eq!(addr, "127.0.0.1:9");
                assert_eq!(token_path, "/tmp/token");
                assert!(!verify);
            }
            other => panic!("expected a File clone request, got {other:?}"),
        }
    }

    #[test]
    fn clone_file_written_acknowledgement_round_trips_over_a_connection() {
        let listener = HelperListener::new().unwrap();
        let addr = listener.addr().to_string();
        let token_path = listener.token_path().to_path_buf();
        let helper = std::thread::spawn(move || {
            let mut conn = connect_to_ui(&addr, &token_path).unwrap();
            conn.recv::<CloneFileWritten>().unwrap().is_some()
        });
        let mut ui = listener.accept(Duration::from_secs(5), || true).unwrap();
        ui.send(&CloneFileWritten).unwrap();
        assert!(helper.join().unwrap());
    }

    #[test]
    fn token_files_are_cleaned_up() {
        let listener = HelperListener::new().unwrap();
        let dir = listener.token_path().parent().unwrap().to_path_buf();
        assert!(dir.exists());
        drop(listener);
        assert!(!dir.exists());
    }
}
