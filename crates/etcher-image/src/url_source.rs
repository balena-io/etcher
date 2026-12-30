//! Flashing (or inspecting) an image straight from a URL, including
//! Etcher's own `etcher://` deep-link scheme (balenaCloud's "Flash with
//! Etcher" button sends one of these). Downloads to a fresh temp file, then
//! everything else — `Image::open`, bmap, partition probing — works
//! exactly as it does for a local file.
//!
//! This is deliberately not a true streaming source (etcher-sdk's `http.ts`
//! reads the remote file at arbitrary offsets via `Range` requests, never
//! writing it to disk). balenaCloud's own `/download` endpoint — the one
//! behind "Flash with Etcher" — ignores `Range` entirely (confirmed against
//! the live API without a token), so a `Range`-based source would simply
//! fail against the main real-world use case. The tradeoff: nothing is
//! written until the whole file is downloaded, and it needs free disk space
//! equal to the download's size.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use etcher_core::{
    CancelToken, ErrorCode, EtcherError, Event, EventSink, PROGRESS_INTERVAL, Result, Stage,
    StageState,
};

use crate::growing::DownloadState;

/// What a typed-in or passed-in source string turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceInput {
    Path(PathBuf),
    Url(String),
}

/// Recognizes a URL — plain `http(s)://`, or Etcher's own `etcher://` deep
/// link scheme — and returns the real `http(s)://` URL to fetch; anything
/// else is treated as a local path, unchanged.
///
/// Mirrors `etcher.ts`'s `getCommandLineURL`/`selectImageURL`: a trailing
/// slash (a Windows launch quirk) is stripped before the scheme check, and
/// only the `etcher://` prefix is special-cased — nothing after it is
/// decoded or otherwise interpreted. Unlike upstream, an `etcher://` link
/// that doesn't resolve to an `http(s)://` URL is refused outright here,
/// not silently treated as a local path: a web page must not be able to
/// point Etcher at one.
pub fn resolve_source(input: &str) -> Result<SourceInput> {
    let trimmed = input.trim();
    if let Some(rest) = trimmed.strip_prefix("etcher://") {
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        return if is_http_url(rest) {
            Ok(SourceInput::Url(rest.to_string()))
        } else {
            Err(EtcherError::new(
                ErrorCode::InvalidSource,
                format!("{trimmed} is an etcher:// link but not to an http(s) URL; refusing it"),
            ))
        };
    }
    if is_http_url(trimmed) {
        return Ok(SourceInput::Url(trimmed.to_string()));
    }
    Ok(SourceInput::Path(PathBuf::from(input)))
}

fn is_http_url(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Downloads `url` into a fresh, private temp directory and returns it
/// (dropping the `TempDir` deletes the file; keep it alive until done with
/// the path) alongside the downloaded file's path.
pub fn fetch_to_temp(
    url: &str,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<(tempfile::TempDir, PathBuf)> {
    if !is_http_url(url) {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{} is not an http(s) URL", redact_url(url)),
        ));
    }
    let display_url = redact_url(url);
    let mut stage = Stage::new("download", "Downloading");
    stage.state = StageState::Active;
    events.emit(Event::StageChanged(stage.clone()));

    // Same agent setup as etcher-cloud's: rustls with bundled webpki roots,
    // since a static agent cannot rely on the target's CA store.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(120)))
        .user_agent(concat!("etcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();

    // A plain GET, no HEAD first: a HEAD request against a signed URL (e.g.
    // a CDN redirect target) can fail even when the GET it's checking for
    // would have succeeded.
    let response = agent.get(url).call().map_err(|e| {
        EtcherError::new(
            ErrorCode::Unreachable,
            format!("cannot reach {display_url}: {e}"),
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{display_url} returned {status}"),
        ));
    }
    let headers = response.headers();
    let size = headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let file_name = headers
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .and_then(attachment_name)
        .or_else(|| url_file_name(url))
        .unwrap_or_else(|| "download".to_string());

    let dir = tempfile::Builder::new()
        .prefix("etcher-download-")
        .tempdir()
        .map_err(|e| EtcherError::io("creating a download folder", e))?;
    let path = dir.path().join(&file_name);
    let mut file = std::fs::File::create(&path)
        .map_err(|e| EtcherError::io(format!("creating {}", path.display()), e))?;

    let mut body = response.into_body().into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    loop {
        cancel.check()?;
        let n = body
            .read(&mut buf)
            .map_err(|e| EtcherError::io(format!("downloading {display_url}"), e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| EtcherError::io(format!("writing {}", path.display()), e))?;
        done += n as u64;
        if last_emit.elapsed() >= PROGRESS_INTERVAL {
            last_emit = Instant::now();
            stage.bytes_done = Some(done);
            stage.bytes_total = size;
            let secs = started.elapsed().as_secs_f64();
            stage.rate = (secs > 0.0).then_some(done as f64 / secs);
            events.emit(Event::StageChanged(stage.clone()));
        }
    }
    // A connection that drops mid-body ends the read loop the same way a
    // clean end-of-body does (`Ok(0)`): without this check, a truncated
    // download would be flashed and then verified against its own (also
    // truncated) hash, passing silently.
    if let Some(expected) = size
        && done != expected
    {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{display_url} closed after {done} of {expected} bytes"),
        ));
    }
    stage.state = StageState::Done;
    stage.bytes_done = Some(done);
    stage.bytes_total = size.or(Some(done));
    events.emit(Event::StageChanged(stage));
    Ok((dir, path))
}

/// A download still filling [`Self::path`] in the background. Build one
/// with [`fetch_streaming`]; pass [`Self::path`] and [`Self::state`] to
/// [`crate::Image::open_growing`] to start reading (and so flashing) it
/// before the download finishes.
///
/// Dropping this cancels the download, if it's still running, and waits for
/// its thread to stop — so a failure anywhere after `fetch_streaming`
/// returns (a flash that fails before the download finishes, say) doesn't
/// leave it running past that point, which matters most for the terminal UI
/// and GUI: both stay alive long after one flash fails, unlike the CLI
/// process. Cancellation is only noticed between reads (see
/// [`download_body`]'s doc comment), so this can still block for as long as
/// one `read()` call on a connection that's gone genuinely silent (no data,
/// no close) — rare, and no worse than `fetch_to_temp`'s own blocking
/// download already risks.
#[derive(Debug)]
pub struct StreamingDownload {
    pub dir: tempfile::TempDir,
    pub path: PathBuf,
    pub state: Arc<DownloadState>,
    /// The download's final size, from `Content-Length`. Unlike the file's
    /// own current length — which is just "bytes written so far" while the
    /// download is still running — this is known up front and never
    /// changes, so it's what [`crate::Image::open_growing`] treats as the
    /// image's real size.
    pub total: u64,
    cancel: CancelToken,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl StreamingDownload {
    /// Signals the download to stop, without waiting for its thread to —
    /// unlike dropping this, which joins (and can block the caller for as
    /// long as one `read()` call takes). A caller that wants to keep the
    /// `StreamingDownload` around (a retry-safe `App` holding it in a field,
    /// say) can use this to unblock a reader waiting on it — e.g. a flash
    /// cancelled while still reading a growing file — without ending the
    /// download's own lifetime right away.
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

impl Drop for StreamingDownload {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts downloading `url` into a fresh temp directory and returns as soon
/// as the response headers are seen, instead of waiting for the whole body
/// — the primitive that lets a consumer start reading (and so flashing)
/// before the download finishes, via [`crate::Image::open_growing`].
///
/// Falls back to the fully-sequential [`fetch_to_temp`] when there's no
/// `Content-Length`: without a known total, nothing downstream could tell a
/// truncated download apart from a finished one, so there would be nothing
/// safe to pipeline against. The returned [`StreamingDownload`] is already
/// finished in that case.
///
/// `events` is shared with the background download thread (which emits its
/// own `Downloading` progress on it, concurrently with whatever the caller
/// emits for reading/flashing), so it must be cheap to clone and safe to use
/// from another thread for as long as the download runs — an `Arc` around
/// the same sink the caller already uses elsewhere keeps every line on one
/// lock, so NDJSON output can't interleave (see `NdjsonSink`).
pub fn fetch_streaming(
    url: &str,
    events: Arc<dyn EventSink>,
    cancel: &CancelToken,
) -> Result<StreamingDownload> {
    if !is_http_url(url) {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{} is not an http(s) URL", redact_url(url)),
        ));
    }
    let display_url = redact_url(url);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(120)))
        .user_agent(concat!("etcher/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let response = agent.get(url).call().map_err(|e| {
        EtcherError::new(
            ErrorCode::Unreachable,
            format!("cannot reach {display_url}: {e}"),
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{display_url} returned {status}"),
        ));
    }
    let headers = response.headers();
    let total = headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let file_name = headers
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .and_then(attachment_name)
        .or_else(|| url_file_name(url))
        .unwrap_or_else(|| "download".to_string());

    let dir = tempfile::Builder::new()
        .prefix("etcher-download-")
        .tempdir()
        .map_err(|e| EtcherError::io("creating a download folder", e))?;
    let path = dir.path().join(&file_name);
    let mut file = std::fs::File::create(&path)
        .map_err(|e| EtcherError::io(format!("creating {}", path.display()), e))?;
    let mut body = response.into_body().into_reader();

    let Some(total) = total else {
        // No `Content-Length`: fall back to downloading the whole thing up
        // front, same loop `fetch_to_temp` uses, but still hand back a
        // `StreamingDownload` so callers have one type to deal with either
        // way.
        let mut stage = Stage::new("download", "Downloading");
        stage.state = StageState::Active;
        events.emit(Event::StageChanged(stage.clone()));
        let outcome = download_body(
            &mut body,
            &mut file,
            &path,
            &display_url,
            None,
            &DownloadState::new(),
            cancel,
            events.as_ref(),
            &mut stage,
        );
        // Propagated directly, not stuffed into a `DownloadState` for a
        // later reader to discover: this already ran synchronously on this
        // thread, so there's no reason to lose the error's real code behind
        // a generic "decompressing image: …" the way a read-time failure
        // necessarily does once it's crossed back through `io::Error`.
        outcome?;
        let total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        return Ok(StreamingDownload {
            dir,
            path,
            state: DownloadState::finished(Ok(())),
            total,
            cancel: cancel.clone(),
            thread: None,
        });
    };

    let mut stage = Stage::new("download", "Downloading");
    stage.state = StageState::Active;
    stage.bytes_total = Some(total);
    events.emit(Event::StageChanged(stage.clone()));

    let state = DownloadState::new();
    let thread = {
        let state = state.clone();
        let cancel = cancel.clone();
        let path = path.clone();
        let display_url = display_url.clone();
        std::thread::spawn(move || {
            let outcome = download_body(
                &mut body,
                &mut file,
                &path,
                &display_url,
                Some(total),
                &state,
                &cancel,
                events.as_ref(),
                &mut stage,
            );
            state.finish(outcome);
        })
    };

    Ok(StreamingDownload {
        dir,
        path,
        state,
        total,
        cancel: cancel.clone(),
        thread: Some(thread),
    })
}

/// Copies `body` into `file`, reporting progress on `stage` and advancing
/// `state` after every chunk (so a [`crate::growing::GrowingReader`] tailing
/// `path` can wake up promptly, independent of the slower event-emission
/// cadence). Cancellation is only noticed between reads: a stalled
/// connection blocks in `body.read()` until the peer actually does
/// something, same tradeoff `fetch_to_temp` already makes — acceptable here
/// too, since migration's own low-bandwidth links (1–5 MB/s) must not be
/// mistaken for a stall.
#[allow(clippy::too_many_arguments)]
fn download_body(
    body: &mut impl Read,
    file: &mut std::fs::File,
    path: &std::path::Path,
    display_url: &str,
    total: Option<u64>,
    state: &DownloadState,
    cancel: &CancelToken,
    events: &dyn EventSink,
    stage: &mut Stage,
) -> Result<()> {
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let started = Instant::now();
    let mut last_emit = Instant::now();
    loop {
        cancel.check()?;
        let n = body
            .read(&mut buf)
            .map_err(|e| EtcherError::io(format!("downloading {display_url}"), e))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| EtcherError::io(format!("writing {}", path.display()), e))?;
        done += n as u64;
        state.advance(done);
        if last_emit.elapsed() >= PROGRESS_INTERVAL {
            last_emit = Instant::now();
            stage.bytes_done = Some(done);
            stage.bytes_total = total;
            let secs = started.elapsed().as_secs_f64();
            stage.rate = (secs > 0.0).then_some(done as f64 / secs);
            events.emit(Event::StageChanged(stage.clone()));
        }
    }
    // Mirrors `fetch_to_temp`'s own truncation check: a connection that
    // drops mid-body ends the read loop the same way a clean end does
    // (`Ok(0)`), so without this a truncated download would otherwise be
    // flashed (and verified against its own, also truncated, hash) silently.
    if let Some(expected) = total
        && done != expected
    {
        return Err(EtcherError::new(
            ErrorCode::InvalidSource,
            format!("{display_url} closed after {done} of {expected} bytes"),
        ));
    }
    stage.state = StageState::Done;
    stage.bytes_done = Some(done);
    stage.bytes_total = total.or(Some(done));
    events.emit(Event::StageChanged(stage.clone()));
    Ok(())
}

/// The file name in a `Content-Disposition: attachment; filename="…"`
/// header, stripped to a bare name (no `/`, `\`, or `..`).
fn attachment_name(header: &str) -> Option<String> {
    let name = header
        .split(';')
        .find_map(|p| p.trim().strip_prefix("filename="))?
        .trim_matches('"');
    sanitize_file_name(name)
}

/// The last path segment of a URL, as a fallback file name.
fn url_file_name(url: &str) -> Option<String> {
    let without_query = url.split(['?', '#']).next()?;
    let name = without_query.rsplit('/').next()?;
    sanitize_file_name(name)
}

fn sanitize_file_name(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next()?;
    let name = name.trim();
    (!name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(':')
        && name.chars().all(|c| !c.is_control()))
    .then(|| name.to_string())
}

/// Strips userinfo (`user:pass@`) and the query string from a URL, for
/// error messages and events: both can carry tokens or credentials, and
/// must never be logged or persisted (the balena-token invariant extends
/// to any URL a user might paste in, not just balenaCloud's own API calls).
fn redact_url(url: &str) -> String {
    let (before_query, had_query) = match url.split_once('?') {
        Some((a, _)) => (a, true),
        None => (url, false),
    };
    let without_userinfo = match (before_query.find("://"), before_query.rfind('@')) {
        (Some(scheme_end), Some(at)) if at > scheme_end => {
            format!(
                "{}://{}",
                &before_query[..scheme_end],
                &before_query[at + 1..]
            )
        }
        _ => before_query.to_string(),
    };
    if had_query {
        format!("{without_userinfo}?<redacted>")
    } else {
        without_userinfo
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn plain_paths_pass_through() {
        assert_eq!(
            resolve_source("/tmp/image.img").unwrap(),
            SourceInput::Path(PathBuf::from("/tmp/image.img"))
        );
    }

    #[test]
    fn bare_urls_are_recognized() {
        assert_eq!(
            resolve_source("https://example.com/image.img").unwrap(),
            SourceInput::Url("https://example.com/image.img".into())
        );
        assert_eq!(
            resolve_source("HTTP://example.com/image.img").unwrap(),
            SourceInput::Url("HTTP://example.com/image.img".into())
        );
    }

    #[test]
    fn etcher_links_are_unwrapped() {
        assert_eq!(
            resolve_source("etcher://https://example.com/image.img").unwrap(),
            SourceInput::Url("https://example.com/image.img".into())
        );
        // A trailing slash (Windows launch quirk) is stripped, once.
        assert_eq!(
            resolve_source("etcher://https://example.com/image.img/").unwrap(),
            SourceInput::Url("https://example.com/image.img".into())
        );
    }

    #[test]
    fn etcher_links_to_a_local_path_are_refused() {
        let err = resolve_source("etcher:///etc/passwd").unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidSource);
        let err = resolve_source("etcher://not-a-url").unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidSource);
    }

    #[test]
    fn attachment_names_are_sanitized() {
        assert_eq!(
            attachment_name(r#"attachment; filename="os.img.gz""#),
            Some("os.img.gz".into())
        );
        assert_eq!(
            attachment_name(r#"attachment; filename="../../etc/passwd""#),
            Some("passwd".into())
        );
        assert_eq!(attachment_name("attachment"), None);
    }

    #[test]
    fn attachment_names_with_a_drive_letter_are_rejected() {
        // A bare "C:evil.txt" has no `/`/`\` separator, so it would
        // otherwise pass the other checks unchanged — but on Windows,
        // `PathBuf::join` treats a path with a drive prefix and no root as
        // replacing the base path entirely, escaping the download's temp
        // directory. Reject anything containing `:` instead.
        assert_eq!(
            attachment_name(r#"attachment; filename="C:evil.txt""#),
            None
        );
    }

    #[test]
    fn url_file_names_ignore_query_strings() {
        assert_eq!(
            url_file_name("https://example.com/path/image.img?token=abc"),
            Some("image.img".into())
        );
        assert_eq!(
            url_file_name("https://example.com/download"),
            Some("download".into())
        );
    }

    #[test]
    fn urls_are_redacted_for_display() {
        assert_eq!(
            redact_url("https://user:secret@example.com/x?token=abc"),
            "https://example.com/x?<redacted>"
        );
        assert_eq!(
            redact_url("https://example.com/plain"),
            "https://example.com/plain"
        );
    }

    /// A minimal one-shot HTTP server for these tests: reads the request
    /// line, replies with a fixed status/headers/body, then closes.
    struct FakeResponse {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
    }

    fn serve_once(response: FakeResponse) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let _ = write_response(stream, response);
            }
        });
        url
    }

    fn write_response(stream: TcpStream, response: FakeResponse) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header)?;
            if header.trim().is_empty() {
                break;
            }
        }
        let mut stream = stream;
        write!(stream, "HTTP/1.1 {} X\r\n", response.status)?;
        write!(stream, "Content-Length: {}\r\n", response.body.len())?;
        for (name, value) in &response.headers {
            write!(stream, "{name}: {value}\r\n")?;
        }
        write!(stream, "Connection: close\r\n\r\n")?;
        stream.write_all(&response.body)?;
        stream.flush()
    }

    #[test]
    fn downloads_with_content_length_and_disposition() {
        let body = b"hello world".to_vec();
        let url = serve_once(FakeResponse {
            status: 200,
            headers: vec![(
                "Content-Disposition",
                "attachment; filename=\"pi.img\"".to_string(),
            )],
            body: body.clone(),
        });
        let (dir, path) = fetch_to_temp(&url, &|_| {}, &CancelToken::new()).unwrap();
        assert_eq!(path.file_name().unwrap(), "pi.img");
        assert_eq!(std::fs::read(&path).unwrap(), body);
        drop(dir); // explicit: the temp dir outlives the path until here.
    }

    #[test]
    fn falls_back_to_the_url_s_last_segment() {
        let url = serve_once(FakeResponse {
            status: 200,
            headers: vec![],
            body: b"data".to_vec(),
        });
        let full_url = format!("{url}/raspberrypi.img");
        let (_dir, path) = fetch_to_temp(&full_url, &|_| {}, &CancelToken::new()).unwrap();
        assert_eq!(path.file_name().unwrap(), "raspberrypi.img");
    }

    #[test]
    fn a_404_is_a_clear_error() {
        let url = serve_once(FakeResponse {
            status: 404,
            headers: vec![],
            body: b"not found".to_vec(),
        });
        let err = fetch_to_temp(&url, &|_| {}, &CancelToken::new()).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidSource);
    }

    #[test]
    fn redirects_are_followed() {
        let body = b"redirected content".to_vec();
        let target_url = serve_once(FakeResponse {
            status: 200,
            headers: vec![],
            body: body.clone(),
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let redirect_url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let _ = write_response(
                    stream,
                    FakeResponse {
                        status: 302,
                        headers: vec![("Location", format!("{target_url}/image.img"))],
                        body: Vec::new(),
                    },
                );
            }
        });
        let (_dir, path) = fetch_to_temp(&redirect_url, &|_| {}, &CancelToken::new()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
    }

    #[test]
    fn an_already_cancelled_token_stops_the_download() {
        let url = serve_once(FakeResponse {
            status: 200,
            headers: vec![],
            body: vec![0u8; 1024],
        });
        let cancel = CancelToken::new();
        cancel.cancel();
        let err = fetch_to_temp(&url, &|_| {}, &cancel).unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
    }

    #[test]
    fn a_connection_that_closes_early_is_an_error_not_a_short_file() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    let _ = reader.read_line(&mut header);
                    if header.trim().is_empty() {
                        break;
                    }
                }
                let mut stream = stream;
                // Claims 1000 bytes, sends 10, then closes: a truncated body.
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(&[0u8; 10]);
                let _ = stream.flush();
            }
        });
        // ureq itself enforces Content-Length and errors on a short body
        // (confirmed here, not assumed) — before this module's own
        // `done != expected` check even runs. That check is still kept as a
        // second line of defense: it's the only guard left when there's no
        // Content-Length to enforce against (chunked transfer, or none
        // given), which this test doesn't exercise.
        let err = fetch_to_temp(&url, &|_| {}, &CancelToken::new()).unwrap_err();
        assert_eq!(err.code, ErrorCode::Io);
    }

    #[test]
    fn rejects_non_http_urls() {
        let err = fetch_to_temp("ftp://example.com/x", &|_| {}, &CancelToken::new()).unwrap_err();
        assert_eq!(err.code, ErrorCode::InvalidSource);
    }

    /// A server that sends `body` in two halves with a pause between them,
    /// closing after the second. Returns the URL to fetch it from.
    fn serve_in_two_halves(body: Vec<u8>, pause: Duration) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    let _ = reader.read_line(&mut header);
                    if header.trim().is_empty() {
                        break;
                    }
                }
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let half = body.len() / 2;
                let _ = stream.write_all(&body[..half]);
                let _ = stream.flush();
                std::thread::sleep(pause);
                let _ = stream.write_all(&body[half..]);
                let _ = stream.flush();
            }
        });
        url
    }

    #[test]
    fn fetch_streaming_returns_before_the_body_finishes() {
        let body = vec![7u8; 256 * 1024];
        let url = serve_in_two_halves(body.clone(), Duration::from_millis(300));

        let events: Arc<dyn EventSink> = Arc::new(etcher_core::NullSink);
        let started = Instant::now();
        let download = fetch_streaming(&url, events, &CancelToken::new()).unwrap();
        // Returns while the server is still in its pause: a fully-sequential
        // download (`fetch_to_temp`) would still be blocked here.
        assert!(started.elapsed() < Duration::from_millis(300));
        assert_eq!(download.total, body.len() as u64);

        // Reading it through the same `GrowingReader` a real consumer
        // (`Image::open_growing`) would use still gets every byte, waiting
        // out the server's pause rather than seeing a short read.
        let mut reader =
            crate::growing::GrowingReader::open(&download.path, download.state.clone()).unwrap();
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, body);
    }

    #[test]
    fn fetch_streaming_falls_back_without_content_length() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let body = b"no content-length on this one".to_vec();
        let body_for_server = body.clone();
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    let _ = reader.read_line(&mut header);
                    if header.trim().is_empty() {
                        break;
                    }
                }
                let mut stream = stream;
                let _ = write!(stream, "HTTP/1.1 200 X\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(&body_for_server);
                let _ = stream.flush();
            }
        });

        let events: Arc<dyn EventSink> = Arc::new(etcher_core::NullSink);
        let download = fetch_streaming(&url, events, &CancelToken::new()).unwrap();
        assert_eq!(download.total, body.len() as u64);
        assert_eq!(std::fs::read(&download.path).unwrap(), body);
    }

    /// The no-`Content-Length` fallback runs its download synchronously, so
    /// a failure there must come back as `fetch_streaming`'s own `Err`, with
    /// the real error code — not get stuffed into the returned
    /// `StreamingDownload`'s `DownloadState` for a later reader to
    /// rediscover as a generic, differently-coded read error.
    #[test]
    fn fetch_streaming_fallback_surfaces_its_own_error_code() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    let _ = reader.read_line(&mut header);
                    if header.trim().is_empty() {
                        break;
                    }
                }
                // No Content-Length, so the fallback path is taken.
                let _ = write!(stream, "HTTP/1.1 200 X\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(&[0u8; 16]);
                let _ = stream.flush();
            }
        });

        let events: Arc<dyn EventSink> = Arc::new(etcher_core::NullSink);
        let cancel = CancelToken::new();
        cancel.cancel();
        let err = fetch_streaming(&url, events, &cancel).unwrap_err();
        assert_eq!(err.code, ErrorCode::Cancelled);
    }

    #[test]
    fn dropping_cancels_and_joins_an_active_download() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            if let Ok((stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                loop {
                    let mut header = String::new();
                    let _ = reader.read_line(&mut header);
                    if header.trim().is_empty() {
                        break;
                    }
                }
                let mut stream = stream;
                // Claims far more than it will ever send, in small chunks
                // with short pauses: many seconds' worth unless something
                // stops the reader promptly.
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    50 * 1024 * 1024u64
                );
                let chunk = vec![0u8; 8 * 1024];
                loop {
                    if stream.write_all(&chunk).is_err() {
                        break; // the reader side hung up: cancelled.
                    }
                    let _ = stream.flush();
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        });

        let events: Arc<dyn EventSink> = Arc::new(etcher_core::NullSink);
        let cancel = CancelToken::new();
        let download = fetch_streaming(&url, events, &cancel).unwrap();
        let started = Instant::now();
        drop(download);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
    }
}
