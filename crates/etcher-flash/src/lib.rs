//! The Etcher write pipeline: one reader fanned out to many destinations,
//! with retries on transient errors and read-back verification.
//!
//! Port of etcher-sdk's `pipeSourceToDestinations` / `decompressThenFlash`
//! (`etcher-sdk/lib/multi-write.ts`). One thread reads and hashes the source;
//! each destination gets its own writer thread fed through a bounded channel,
//! so a slow or failing drive never stalls or breaks the others.

mod retry;
mod target;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crossbeam_channel::{Sender, bounded};
use etcher_core::{
    CHUNK_SIZE, CancelToken, ErrorCode, EtcherError, Event, EventSink, FlashPhase,
    PROGRESS_INTERVAL, ProgressTracker, Result,
};
use etcher_image::{BlockMap, Image};
use xxhash_rust::xxh3::Xxh3;

pub use target::{FileTarget, Target, TargetReader};

/// xxHash3 seed: ASCII "ETCH", the same seed etcher-sdk uses (`XXHASH_SEED`).
const HASH_SEED: u64 = 0x4554_4348;

#[derive(Clone, Debug)]
pub struct FlashOptions {
    /// Read every destination back and compare against the source.
    pub verify: bool,
    /// Chunks buffered per destination before the reader blocks.
    pub buffers: usize,
    /// Retries for transient write errors before giving up on a destination.
    pub retries: u32,
}

impl Default for FlashOptions {
    fn default() -> Self {
        Self {
            verify: true,
            buffers: 16,
            retries: retry::DEFAULT_RETRIES,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FlashOutcome {
    pub bytes_written: u64,
    pub successful: Vec<String>,
    pub failed: Vec<(String, EtcherError)>,
    /// xxHash3 (hex) of the image as written.
    pub checksum: String,
}

type Chunk = (u64, Arc<Vec<u8>>, bool);

/// Tests, in one monotonically increasing pass, whether `[start, end)` chunks
/// overlap a sorted, merged, non-overlapping set of mapped ranges. `None`
/// means everything is mapped (no block map: nothing to skip).
struct RangeCursor<'a> {
    ranges: Option<&'a [(u64, u64)]>,
    next: usize,
}

impl<'a> RangeCursor<'a> {
    fn new(ranges: Option<&'a [(u64, u64)]>) -> Self {
        Self { ranges, next: 0 }
    }

    /// Must be called with non-decreasing `start` across calls.
    fn overlaps(&mut self, start: u64, end: u64) -> bool {
        let Some(ranges) = self.ranges else {
            return true;
        };
        while self.next < ranges.len() && ranges[self.next].1 <= start {
            self.next += 1;
        }
        self.next < ranges.len() && ranges[self.next].0 < end
    }
}

struct Writer {
    name: String,
    tx: Option<Sender<Chunk>>,
    written: Arc<AtomicU64>,
}

/// Writes `image` to every target. Returns `Ok` if at least one destination
/// succeeded (check [`FlashOutcome::failed`] for partial failures), or the
/// first error if none did.
pub fn flash(
    image: &Image,
    targets: Vec<Box<dyn Target>>,
    options: &FlashOptions,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<FlashOutcome> {
    let reader = image.reader()?;
    let root_position = reader.root_position_handle();
    let source = Source {
        size: image.metadata().size,
        compressed_size: image.metadata().compressed_size,
        reader: Box::new(reader),
        root_position,
        block_map: image
            .metadata()
            .block_map
            .as_ref()
            .map(BlockMap::mapped_byte_ranges),
    };
    flash_source(source, targets, options, events, cancel)
}

/// A stream of raw image bytes to write, e.g. sent by the terminal UI to the
/// elevated helper so that the helper never opens files itself.
pub struct Source {
    /// Uncompressed size, if known (used for capacity checks and progress).
    pub size: Option<u64>,
    /// Size of the compressed file, for progress when `size` is unknown.
    pub compressed_size: Option<u64>,
    pub reader: Box<dyn std::io::Read + Send>,
    /// Bytes consumed from the compressed file so far.
    pub root_position: Arc<AtomicU64>,
    /// Mapped byte ranges (sorted, merged, non-overlapping) from the image's
    /// `.bmap`, if it has one. Writing and verification skip everything
    /// outside them — etcher-sdk's sparse writes — since bmap's contract is
    /// that unmapped regions are don't-care (unallocated filesystem blocks),
    /// not necessarily zero. `None` means the whole image is written.
    pub block_map: Option<Vec<(u64, u64)>>,
}

/// Like [`flash`], for a [`Source`] stream.
pub fn flash_source(
    source: Source,
    targets: Vec<Box<dyn Target>>,
    options: &FlashOptions,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<FlashOutcome> {
    struct Meta {
        size: Option<u64>,
        compressed_size: Option<u64>,
    }
    let meta = Meta {
        size: source.size,
        compressed_size: source.compressed_size,
    };
    let block_map = source.block_map;
    let mut failed: Vec<(String, EtcherError)> = Vec::new();
    let fail = |name: String, error: EtcherError, failed: &mut Vec<(String, EtcherError)>| {
        events.emit(Event::DestinationFailed {
            destination: name.clone(),
            error: error.clone(),
        });
        failed.push((name, error));
    };

    // Reject destinations that are too small before writing anything.
    let mut usable = Vec::new();
    for target in targets {
        match (meta.size, target.capacity()) {
            (Some(size), Some(capacity)) if capacity < size => {
                let name = target.name().to_string();
                let err = EtcherError::new(
                    ErrorCode::NoSpace,
                    format!("{name} is too small ({capacity} bytes) for this image ({size} bytes)"),
                );
                fail(name, err, &mut failed);
            }
            _ => usable.push(target),
        }
    }
    if usable.is_empty() {
        return Err(failed
            .into_iter()
            .next()
            .map(|(_, e)| e)
            .unwrap_or_else(|| {
                EtcherError::new(ErrorCode::InvalidDestination, "no destinations given")
            }));
    }

    let mut reader = source.reader;
    let root_position = source.root_position;

    let (written_targets, write_failures, bytes, checksum) = std::thread::scope(|scope| {
        let mut writers = Vec::new();
        let mut handles = Vec::new();
        for mut target in usable {
            let (tx, rx) = bounded::<Chunk>(options.buffers.max(1));
            let written = Arc::new(AtomicU64::new(0));
            let name = target.name().to_string();
            writers.push(Writer {
                name: name.clone(),
                tx: Some(tx),
                written: written.clone(),
            });
            let retries = options.retries;
            let cancel = cancel.clone();
            handles.push(scope.spawn(
                move || -> std::result::Result<Box<dyn Target>, EtcherError> {
                    for (offset, chunk, mapped) in rx {
                        cancel.check()?;
                        if mapped {
                            retry::with_retries(retries, || target.write_at(offset, &chunk))
                                .map_err(|e| e.into_etcher(&format!("writing to {name}")))?;
                        }
                        // Counted even when skipped: an unmapped range is
                        // "don't care", not work left to do, so progress
                        // still reaches 100% at the end.
                        written.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    }
                    retry::with_retries(retries, || target.finish())
                        .map_err(|e| e.into_etcher(&format!("syncing {name}")))?;
                    Ok(target)
                },
            ));
        }

        let mut tracker =
            ProgressTracker::new(FlashPhase::Flashing, meta.size, meta.compressed_size);
        let mut hasher = Xxh3::with_seed(HASH_SEED);
        let mut offset = 0u64;
        let mut last_emit = Instant::now();
        let mut ranges = RangeCursor::new(block_map.as_deref());
        let read_result: Result<()> = loop {
            if let Err(e) = cancel.check() {
                break Err(e);
            }
            let mut buf = vec![0u8; CHUNK_SIZE];
            let n = match read_full(&mut reader, &mut buf) {
                Ok(n) => n,
                Err(e) => {
                    break Err(EtcherError::new(
                        ErrorCode::InvalidSource,
                        format!("reading image: {e}"),
                    ));
                }
            };
            if n == 0 {
                break Ok(());
            }
            buf.truncate(n);
            // Unmapped bytes are never written, so they must not enter the
            // checksum either: `verify` only re-reads and hashes the same
            // mapped ranges.
            let mapped = ranges.overlaps(offset, offset + n as u64);
            if mapped {
                hasher.update(&buf);
            }
            let chunk = Arc::new(buf);
            for w in writers.iter_mut() {
                // A send fails only when the writer thread has stopped (its error is collected on join).
                if let Some(tx) = &w.tx
                    && tx.send((offset, chunk.clone(), mapped)).is_err()
                {
                    w.tx = None;
                }
            }
            offset += n as u64;
            if writers.iter().all(|w| w.tx.is_none()) {
                break Ok(());
            }
            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                last_emit = Instant::now();
                let active = writers.iter().filter(|w| w.tx.is_some()).count();
                events.emit(Event::Progress(write_progress(
                    &mut tracker,
                    &writers,
                    &root_position,
                    active,
                    writers.len() - active,
                )));
            }
        };

        for w in writers.iter_mut() {
            w.tx = None;
        }
        let mut ok = Vec::new();
        let mut errs = Vec::new();
        for (w, handle) in writers.iter().zip(handles) {
            match handle.join() {
                Ok(Ok(target)) => ok.push(target),
                Ok(Err(e)) => errs.push((w.name.clone(), e)),
                Err(_) => errs.push((
                    w.name.clone(),
                    EtcherError::new(ErrorCode::Io, "writer thread panicked"),
                )),
            }
        }
        if read_result.is_ok() {
            events.emit(Event::Progress(write_progress(
                &mut tracker,
                &writers,
                &root_position,
                ok.len(),
                errs.len(),
            )));
        }
        read_result.map(|()| (ok, errs, offset, hasher.digest()))
    })?;

    for (name, err) in write_failures {
        fail(name, err, &mut failed);
    }

    let mut successful = Vec::new();
    if options.verify && !written_targets.is_empty() {
        let (good, bad) = verify(
            written_targets,
            bytes,
            checksum,
            meta.size,
            block_map.as_deref(),
            events,
            cancel,
        )?;
        successful = good;
        for (name, err) in bad {
            fail(name, err, &mut failed);
        }
    } else {
        successful.extend(written_targets.iter().map(|t| t.name().to_string()));
    }

    if successful.is_empty() {
        return Err(failed
            .into_iter()
            .next()
            .map(|(_, e)| e)
            .unwrap_or_else(|| EtcherError::new(ErrorCode::Io, "no destination was written")));
    }

    events.emit(Event::Done {
        bytes_written: bytes,
        successful: successful.clone(),
        failed: failed.iter().map(|(n, _)| n.clone()).collect(),
    });
    Ok(FlashOutcome {
        bytes_written: bytes,
        successful,
        failed,
        checksum: format!("{checksum:016x}"),
    })
}

fn write_progress(
    tracker: &mut ProgressTracker,
    writers: &[Writer],
    root_position: &AtomicU64,
    active: usize,
    failed: usize,
) -> etcher_core::FlashProgress {
    // Report the slowest destination still writing, as etcher-sdk does; once
    // all writers have stopped, report the furthest any of them got.
    let live = writers.iter().filter(|w| w.tx.is_some());
    let position = live
        .map(|w| w.written.load(Ordering::Relaxed))
        .min()
        .or_else(|| {
            writers
                .iter()
                .map(|w| w.written.load(Ordering::Relaxed))
                .max()
        })
        .unwrap_or(0);
    tracker.snapshot(
        position,
        root_position.load(Ordering::Relaxed),
        active,
        failed,
    )
}

type VerifyResult = (Vec<String>, Vec<(String, EtcherError)>);

/// Reads each destination back in parallel and compares its hash to the
/// source's. `block_map`, if given, must be the same ranges used while
/// writing: unmapped bytes are read back from the same chunk boundaries so
/// skipped regions are skipped here too, not just left unhashed.
fn verify(
    targets: Vec<Box<dyn Target>>,
    bytes: u64,
    expected: u64,
    size: Option<u64>,
    block_map: Option<&[(u64, u64)]>,
    events: &dyn EventSink,
    cancel: &CancelToken,
) -> Result<VerifyResult> {
    std::thread::scope(|scope| {
        let progress: Vec<Arc<AtomicU64>> = targets.iter().map(|_| Arc::default()).collect();
        let handles: Vec<_> = targets
            .into_iter()
            .zip(&progress)
            .map(|(mut target, done)| {
                let done = done.clone();
                let cancel = cancel.clone();
                scope.spawn(move || -> (String, std::result::Result<(), EtcherError>) {
                    let name = target.name().to_string();
                    let result = (|| {
                        let mut hasher = Xxh3::with_seed(HASH_SEED);
                        let mut buf = vec![0u8; CHUNK_SIZE];
                        let mut offset = 0u64;
                        let mut ranges = RangeCursor::new(block_map);
                        while offset < bytes {
                            cancel.check()?;
                            let len = (bytes - offset).min(CHUNK_SIZE as u64) as usize;
                            if ranges.overlaps(offset, offset + len as u64) {
                                retry::with_retries(retry::DEFAULT_RETRIES, || {
                                    target.read_at(offset, &mut buf[..len])
                                })
                                .map_err(|e| e.into_etcher(&format!("verifying {name}")))?;
                                hasher.update(&buf[..len]);
                            }
                            offset += len as u64;
                            done.store(offset, Ordering::Relaxed);
                        }
                        if hasher.digest() != expected {
                            return Err(EtcherError::new(
                                ErrorCode::Validation,
                                format!("{name}: data read back does not match the image"),
                            ));
                        }
                        Ok(())
                    })();
                    (name, result)
                })
            })
            .collect();

        let mut tracker = ProgressTracker::new(FlashPhase::Verifying, size.or(Some(bytes)), None);
        while handles.iter().any(|h| !h.is_finished()) {
            std::thread::sleep(PROGRESS_INTERVAL);
            let position = progress
                .iter()
                .map(|p| p.load(Ordering::Relaxed))
                .min()
                .unwrap_or(0);
            let active = handles.iter().filter(|h| !h.is_finished()).count();
            events.emit(Event::Progress(tracker.snapshot(position, 0, active, 0)));
        }

        let mut good = Vec::new();
        let mut bad = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok((name, Ok(()))) => good.push(name),
                Ok((name, Err(e))) => bad.push((name, e)),
                Err(_) => bad.push((
                    "unknown".into(),
                    EtcherError::new(ErrorCode::Io, "verifier thread panicked"),
                )),
            }
        }
        cancel.check()?;
        Ok((good, bad))
    })
}

fn read_full(reader: &mut dyn std::io::Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}
