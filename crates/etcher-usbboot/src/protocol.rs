//! The wire protocol itself, generic over [`Transport`] and [`Blobs`] so it
//! can run against a fake in unit tests — there is no real Compute Module
//! available in CI or this sandbox, so these tests are the only automated
//! coverage this crate's protocol logic gets. Ported from
//! `node-raspberrypi-usbboot`'s `lib/index.ts` (`sendSize`/`epRead`/
//! `epWrite`/`fileServer`), itself "heavily based on"
//! `raspberrypi/usbboot`'s `main.c`.
//!
//! Two phases, run in order by `boot.rs`:
//! 1. [`push_second_stage`]: the device is in boot ROM mode (freshly
//!    connected, nothing loaded yet) and expects exactly one push of its
//!    second-stage loader (`bootcode.bin`/`bootcode4.bin`), then
//!    disconnects and reattaches running it.
//! 2. [`file_server`]: the now-running second-stage loader asks for
//!    whatever files it wants by name, in a loop that ends when it sends
//!    an empty filename *or* the device disconnects
//!    ([`etcher_core::ErrorCode::Unplugged`] from a read — matching
//!    upstream's own loop, which ends on Done, `LIBUSB_ERROR_NO_DEVICE`,
//!    or `LIBUSB_ERROR_IO` alike). On real hardware this is the common
//!    case, not an edge case: the device detaches once more to reattach
//!    as mass storage, often without bothering to send an empty-filename
//!    Done first. Any other read error retries after `retry_delay`
//!    (upstream: a fixed 100 ms), up to [`MAX_READ_ATTEMPTS`] times.
//!
//! This crate can't observe the very last step of the real sequence (the
//! device detaching once more and reattaching as a mass-storage device):
//! that's `etcher_drives::list` picking it up as an ordinary drive, not
//! this protocol loop finishing. So progress reported here tops out at
//! "file serving done", not 100% — see `boot.rs`.

use std::thread::sleep;
use std::time::Duration;

use etcher_core::{CancelToken, ErrorCode, EtcherError, Result};

use crate::transport::Transport;

/// Upstream retries a failed file-request read indefinitely; this crate
/// caps it instead, so a genuinely wedged device fails loudly rather than
/// spinning forever.
const MAX_READ_ATTEMPTS: u32 = 50;

/// The 260-byte file-request message: a 4-byte little-endian command,
/// then a 256-byte (not necessarily fully used) null-terminated filename.
const FILE_MESSAGE_SIZE: u32 = 4 + 256;

/// Looks up a blob by exact filename. The real implementation
/// ([`crate::blobs::BlobSet`]) serves the vendored firmware files; a fake
/// one stands in for tests.
///
/// Fallible and owned, not `Option<&[u8]>`: most blobs are embedded and
/// this is a cheap `.to_vec()`, but the two legacy kernel images are
/// fetched over the network on first use and cached (see `fetch.rs`),
/// which can fail and never had a `&self`-lifetime slice to hand back in
/// the first place.
pub trait Blobs {
    fn get(&self, filename: &str) -> Result<Option<Vec<u8>>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileCommand {
    GetFileSize,
    ReadFile,
    Done,
}

impl FileCommand {
    fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(FileCommand::GetFileSize),
            1 => Some(FileCommand::ReadFile),
            2 => Some(FileCommand::Done),
            _ => None,
        }
    }
}

/// `sendSize`: a vendor control OUT transfer with no data stage, encoding
/// `size` across `value` (low 16 bits) and `index` (high bits) — the only
/// way this protocol moves a 32-bit size to the device without a data
/// stage.
fn send_size(t: &mut impl Transport, size: u32) -> Result<()> {
    t.control_out((size & 0xffff) as u16, (size >> 16) as u16)
}

/// `epRead`: a vendor control IN transfer, `len` encoded the same way as
/// [`send_size`] (upstream reuses the size encoding for the read length
/// too, even though a control transfer's `wLength` field alone could
/// normally hold up to 65535 bytes — this protocol never reads more than
/// a few hundred bytes at a time, so the high bits are always 0 in
/// practice, but ported as-is rather than simplified).
fn ep_read(t: &mut impl Transport, len: u32) -> Result<Vec<u8>> {
    t.control_in((len & 0xffff) as u16, (len >> 16) as u16, len as u16)
}

/// `epWrite`: announces `data`'s length with [`send_size`], then sends it
/// over the bulk OUT endpoint (a no-op bulk transfer for an empty slice).
fn ep_write(t: &mut impl Transport, data: &[u8]) -> Result<()> {
    send_size(t, data.len() as u32)?;
    t.bulk_out(data)
}

/// Pushes `second_stage` (the SoC's `bootcode.bin`/`bootcode4.bin`/
/// `bootcode5.bin`) to a device still in boot ROM mode. On success, the
/// device disconnects and reattaches running it — the caller
/// (`boot.rs`) is responsible for noticing that and opening a fresh
/// [`Transport`] to continue with [`file_server`].
pub fn push_second_stage(t: &mut impl Transport, second_stage: &[u8]) -> Result<()> {
    // `createBootMessageBuffer`: a 24-byte struct, a little-endian i32
    // length followed by 20 bytes upstream leaves zeroed (an unused
    // signature field).
    let mut boot_message = [0u8; 24];
    boot_message[..4].copy_from_slice(&(second_stage.len() as i32).to_le_bytes());

    ep_write(t, &boot_message)?;
    ep_write(t, second_stage)?;

    let response = ep_read(t, 4)?;
    let code = i32::from_le_bytes(
        response
            .get(..4)
            .ok_or_else(|| {
                EtcherError::new(ErrorCode::Io, "short response pushing second-stage loader")
            })?
            .try_into()
            .unwrap(),
    );
    if code != 0 {
        return Err(EtcherError::new(
            ErrorCode::Io,
            format!("device rejected the second-stage loader (return code {code})"),
        ));
    }
    Ok(())
}

/// Reads one file-request message, retrying a transient error up to
/// [`MAX_READ_ATTEMPTS`] times (sleeping `retry_delay` between attempts).
/// `Ok(None)` means the device disconnected — treated as the loop
/// finishing, not a failure; see the module doc.
fn read_request(t: &mut impl Transport, retry_delay: Duration) -> Result<Option<Vec<u8>>> {
    for attempt in 0..MAX_READ_ATTEMPTS {
        match ep_read(t, FILE_MESSAGE_SIZE) {
            Ok(message) => return Ok(Some(message)),
            Err(err) if err.code == ErrorCode::Unplugged => return Ok(None),
            Err(err) if attempt + 1 == MAX_READ_ATTEMPTS => return Err(err),
            Err(_) => sleep(retry_delay),
        }
    }
    unreachable!("loop above always returns within MAX_READ_ATTEMPTS iterations")
}

fn parse_filename(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// Serves whatever files the device's now-running second-stage loader
/// asks for, by exact filename, from `blobs`, calling `on_step` once per
/// request handled (`step` starts at whatever the caller passes —
/// `node-raspberrypi-usbboot` starts this phase at step 2, after step 0
/// (the second-stage push) and step 1 (the disconnect that follows it)).
/// Returns once the device sends an empty filename (regardless of the
/// command it claims) or disconnects — see the module doc for why a
/// disconnect ends this loop the same as an explicit Done, and why a
/// transient read error instead retries after `retry_delay`. Also returns
/// as soon as `cancel` is set, checked once per request: unlike every
/// other phase of `boot()`, this loop previously had no way for the user's
/// own cancel action to interrupt it at all — a device that kept asking
/// for files (even already-known ones) could keep it running regardless.
pub fn file_server(
    t: &mut impl Transport,
    blobs: &impl Blobs,
    start_step: u32,
    retry_delay: Duration,
    cancel: &CancelToken,
    mut on_step: impl FnMut(u32),
) -> Result<()> {
    let mut step = start_step;
    loop {
        cancel.check()?;
        let Some(message) = read_request(t, retry_delay)? else {
            return Ok(());
        };
        let command_bytes = message.get(..4).ok_or_else(|| {
            EtcherError::new(ErrorCode::Io, "short file-request message from device")
        })?;
        let command = i32::from_le_bytes(command_bytes.try_into().unwrap());
        let filename = parse_filename(message.get(4..).unwrap_or_default());

        if filename.is_empty() {
            return Ok(());
        }

        match FileCommand::from_i32(command) {
            Some(FileCommand::Done) => return Ok(()),
            Some(FileCommand::GetFileSize) => {
                // A lookup failure (the one real case: a network error
                // fetching a lazily-downloaded blob) is propagated, not
                // treated as "not found" — reporting size 0 for a file the
                // device genuinely needs would just surface as a more
                // confusing failure later in its own boot sequence.
                let size = blobs.get(&filename)?.map_or(0, |data| data.len() as u32);
                send_size(t, size)?;
            }
            Some(FileCommand::ReadFile) => match blobs.get(&filename)? {
                Some(data) => ep_write(t, &data)?,
                None => send_size(t, 0)?,
            },
            None => {
                return Err(EtcherError::new(
                    ErrorCode::Io,
                    format!("unrecognised file-request command {command} for {filename:?}"),
                ));
            }
        }

        on_step(step);
        step += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};

    #[derive(Default)]
    struct FakeTransport {
        control_in_responses: VecDeque<Result<Vec<u8>>>,
        sent_control_out: Vec<(u16, u16)>,
        sent_bulk: Vec<Vec<u8>>,
    }

    impl FakeTransport {
        fn push_ok(&mut self, response: Vec<u8>) {
            self.control_in_responses.push_back(Ok(response));
        }

        fn push_err(&mut self, code: ErrorCode) {
            self.control_in_responses
                .push_back(Err(EtcherError::new(code, "fake transport error")));
        }
    }

    impl Transport for FakeTransport {
        fn control_out(&mut self, value: u16, index: u16) -> Result<()> {
            self.sent_control_out.push((value, index));
            Ok(())
        }

        fn control_in(&mut self, _value: u16, _index: u16, _length: u16) -> Result<Vec<u8>> {
            self.control_in_responses.pop_front().unwrap_or_else(|| {
                Err(EtcherError::new(
                    ErrorCode::Io,
                    "no more fake responses queued",
                ))
            })
        }

        fn bulk_out(&mut self, data: &[u8]) -> Result<()> {
            self.sent_bulk.push(data.to_vec());
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeBlobs(HashMap<&'static str, &'static [u8]>);

    impl Blobs for FakeBlobs {
        fn get(&self, filename: &str) -> Result<Option<Vec<u8>>> {
            Ok(self.0.get(filename).map(|data| data.to_vec()))
        }
    }

    fn file_request(command: i32, filename: &str) -> Vec<u8> {
        let mut buf = vec![0u8; 260];
        buf[..4].copy_from_slice(&command.to_le_bytes());
        let name = filename.as_bytes();
        buf[4..4 + name.len()].copy_from_slice(name);
        buf
    }

    #[test]
    fn pushes_the_boot_message_then_the_bootcode_and_checks_the_return_code() {
        let mut t = FakeTransport::default();
        t.push_ok(0i32.to_le_bytes().to_vec());

        let bootcode = b"pretend-bootcode-contents";
        push_second_stage(&mut t, bootcode).unwrap();

        // The boot message is a 24-byte length+signature struct, then the
        // bootcode itself — each `epWrite` is a `send_size` control OUT
        // followed by the bulk OUT payload.
        assert_eq!(
            t.sent_control_out,
            vec![(24, 0), (bootcode.len() as u16, 0)]
        );
        assert_eq!(t.sent_bulk.len(), 2);
        assert_eq!(t.sent_bulk[0].len(), 24);
        assert_eq!(
            i32::from_le_bytes(t.sent_bulk[0][..4].try_into().unwrap()),
            bootcode.len() as i32
        );
        assert_eq!(t.sent_bulk[1], bootcode);
    }

    #[test]
    fn a_nonzero_return_code_is_an_error() {
        let mut t = FakeTransport::default();
        t.push_ok(7i32.to_le_bytes().to_vec());

        let err = push_second_stage(&mut t, b"x").unwrap_err();
        assert_eq!(err.code, ErrorCode::Io);
    }

    #[test]
    fn serves_a_known_files_size_then_its_contents() {
        let mut t = FakeTransport::default();
        t.push_ok(file_request(0, "known.bin"));
        t.push_ok(file_request(1, "known.bin"));
        t.push_ok(file_request(2, ""));

        let blobs = FakeBlobs(HashMap::from([("known.bin", &b"hello"[..])]));
        let mut steps = Vec::new();
        file_server(
            &mut t,
            &blobs,
            2,
            Duration::ZERO,
            &CancelToken::new(),
            |step| steps.push(step),
        )
        .unwrap();

        assert_eq!(steps, vec![2, 3]);
        // GetFileSize replies with send_size(5); ReadFile replies with
        // send_size(5) (epWrite's own length announcement) then the bulk
        // payload.
        assert_eq!(t.sent_control_out, vec![(5, 0), (5, 0)]);
        assert_eq!(t.sent_bulk, vec![b"hello".to_vec()]);
    }

    #[test]
    fn a_missing_file_is_reported_as_size_zero_not_an_error() {
        let mut t = FakeTransport::default();
        t.push_ok(file_request(0, "missing.bin"));
        t.push_ok(file_request(1, "missing.bin"));
        t.push_ok(file_request(2, ""));

        let blobs = FakeBlobs::default();
        file_server(
            &mut t,
            &blobs,
            2,
            Duration::ZERO,
            &CancelToken::new(),
            |_| {},
        )
        .unwrap();

        assert_eq!(t.sent_control_out, vec![(0, 0), (0, 0)]);
        assert!(t.sent_bulk.is_empty());
    }

    #[test]
    fn an_empty_filename_ends_the_loop_regardless_of_command() {
        let mut t = FakeTransport::default();
        // Command 0 (GetFileSize) with an empty filename still means Done.
        t.push_ok(file_request(0, ""));

        let blobs = FakeBlobs::default();
        let mut steps = Vec::new();
        file_server(
            &mut t,
            &blobs,
            2,
            Duration::ZERO,
            &CancelToken::new(),
            |step| steps.push(step),
        )
        .unwrap();

        assert!(steps.is_empty());
    }

    #[test]
    fn a_disconnect_ends_the_loop_the_same_as_an_empty_filename() {
        let mut t = FakeTransport::default();
        t.push_ok(file_request(0, "known.bin"));
        t.push_err(ErrorCode::Unplugged);

        let blobs = FakeBlobs(HashMap::from([("known.bin", &b"hello"[..])]));
        let mut steps = Vec::new();
        file_server(
            &mut t,
            &blobs,
            2,
            Duration::ZERO,
            &CancelToken::new(),
            |step| steps.push(step),
        )
        .unwrap();

        // The GetFileSize request completes normally; the device then
        // disconnects instead of sending an empty-filename Done, which
        // still ends the loop successfully, not as an error.
        assert_eq!(steps, vec![2]);
    }

    #[test]
    fn a_transient_read_error_is_retried() {
        let mut t = FakeTransport::default();
        t.push_err(ErrorCode::Io);
        t.push_err(ErrorCode::Io);
        t.push_ok(file_request(2, ""));

        let blobs = FakeBlobs::default();
        file_server(
            &mut t,
            &blobs,
            2,
            Duration::ZERO,
            &CancelToken::new(),
            |_| {},
        )
        .unwrap();
    }

    /// Before this fix, nothing in `file_server`'s own loop ever checked
    /// for cancellation: a device that kept sending valid, non-empty file
    /// requests could keep it running regardless of the user's cancel
    /// action. A pre-cancelled token must now stop it before it even reads
    /// the first request.
    #[test]
    fn a_cancelled_token_stops_the_loop_even_with_requests_still_pending() {
        let mut t = FakeTransport::default();
        t.push_ok(file_request(2, "endlessly-requested.bin"));

        let blobs = FakeBlobs::default();
        let cancel = CancelToken::new();
        cancel.cancel();
        let err = file_server(&mut t, &blobs, 2, Duration::ZERO, &cancel, |_| {}).unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
    }

    #[test]
    fn a_read_error_that_never_clears_eventually_gives_up() {
        let mut t = FakeTransport::default();
        for _ in 0..MAX_READ_ATTEMPTS {
            t.push_err(ErrorCode::Io);
        }

        let blobs = FakeBlobs::default();
        let err = file_server(
            &mut t,
            &blobs,
            2,
            Duration::ZERO,
            &CancelToken::new(),
            |_| {},
        )
        .unwrap_err();
        assert_eq!(err.code, ErrorCode::Io);
    }
}
