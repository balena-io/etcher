use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use etcher_core::{CancelToken, ErrorCode, Event, FlashPhase};
use etcher_flash::{FileTarget, FlashOptions, Target, flash};
use etcher_image::Image;

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

fn reference() -> Vec<u8> {
    std::fs::read(fixture("images/etcher-test.img")).unwrap()
}

/// Collects events for assertions.
#[derive(Default, Clone)]
struct Recorder(Arc<Mutex<Vec<Event>>>);

impl Recorder {
    fn sink(&self) -> impl Fn(Event) + Send + Sync + use<> {
        let events = self.0.clone();
        move |e| events.lock().unwrap().push(e)
    }
    fn events(&self) -> Vec<Event> {
        self.0.lock().unwrap().clone()
    }
}

/// In-memory target with optional fault injection.
struct MemTarget {
    name: String,
    data: Arc<Mutex<Vec<u8>>>,
    capacity: Option<u64>,
    fail_after: Option<u64>,
    corrupt_reads: bool,
}

impl MemTarget {
    fn new(name: &str) -> (Self, Arc<Mutex<Vec<u8>>>) {
        let data = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                name: name.into(),
                data: data.clone(),
                capacity: None,
                fail_after: None,
                corrupt_reads: false,
            },
            data,
        )
    }
}

impl Target for MemTarget {
    fn name(&self) -> &str {
        &self.name
    }
    fn capacity(&self) -> Option<u64> {
        self.capacity
    }
    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        if self.fail_after.is_some_and(|limit| offset >= limit) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected failure",
            ));
        }
        let mut data = self.data.lock().unwrap();
        let end = offset as usize + buf.len();
        if data.len() < end {
            data.resize(end, 0);
        }
        data[offset as usize..end].copy_from_slice(buf);
        Ok(())
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let data = self.data.lock().unwrap();
        buf.copy_from_slice(&data[offset as usize..offset as usize + buf.len()]);
        if self.corrupt_reads {
            buf[0] ^= 0xff;
        }
        Ok(())
    }
    fn finish(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn flashes_compressed_image_to_multiple_files() {
    let dir = tempfile::tempdir().unwrap();
    let image = Image::open(fixture("gz/etcher-test.img.gz")).unwrap();
    let outs: Vec<PathBuf> = (0..2)
        .map(|i| dir.path().join(format!("out{i}.img")))
        .collect();
    let targets: Vec<Box<dyn Target>> = outs
        .iter()
        .map(|p| Box::new(FileTarget::create(p).unwrap()) as Box<dyn Target>)
        .collect();

    let recorder = Recorder::default();
    let outcome = flash(
        &image,
        targets,
        &FlashOptions::default(),
        &recorder.sink(),
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(outcome.bytes_written, 5_242_880);
    assert_eq!(outcome.successful.len(), 2);
    assert!(outcome.failed.is_empty());
    for out in &outs {
        assert_eq!(std::fs::read(out).unwrap(), reference());
    }
    let events = recorder.events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Progress(p) if p.phase == FlashPhase::Flashing))
    );
    assert!(matches!(
        events.last(),
        Some(Event::Done {
            bytes_written: 5_242_880,
            ..
        })
    ));
}

#[test]
fn one_failing_destination_does_not_stop_others() {
    let image = Image::open(fixture("xz/etcher-test.img.xz")).unwrap();
    let (good, good_data) = MemTarget::new("good");
    let (mut bad, _) = MemTarget::new("bad");
    bad.fail_after = Some(2 * 1024 * 1024);

    let recorder = Recorder::default();
    let outcome = flash(
        &image,
        vec![Box::new(good), Box::new(bad)],
        &FlashOptions::default(),
        &recorder.sink(),
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(outcome.successful, vec!["good".to_string()]);
    assert_eq!(outcome.failed.len(), 1);
    assert_eq!(outcome.failed[0].0, "bad");
    assert_eq!(outcome.failed[0].1.code, ErrorCode::Io);
    assert_eq!(*good_data.lock().unwrap(), reference());
    assert!(recorder.events().iter().any(
        |e| matches!(e, Event::DestinationFailed { destination, .. } if destination == "bad")
    ));
}

#[test]
fn verification_detects_corruption() {
    let image = Image::open(fixture("images/etcher-test.img")).unwrap();
    let (mut target, _) = MemTarget::new("corrupt");
    target.corrupt_reads = true;
    let err = flash(
        &image,
        vec![Box::new(target)],
        &FlashOptions::default(),
        &|_| {},
        &CancelToken::new(),
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
}

#[test]
fn skipping_verification_ignores_read_back() {
    let image = Image::open(fixture("images/etcher-test.img")).unwrap();
    let (mut target, _) = MemTarget::new("corrupt");
    target.corrupt_reads = true;
    let options = FlashOptions {
        verify: false,
        ..FlashOptions::default()
    };
    assert!(
        flash(
            &image,
            vec![Box::new(target)],
            &options,
            &|_| {},
            &CancelToken::new()
        )
        .is_ok()
    );
}

#[test]
fn rejects_destination_that_is_too_small() {
    let image = Image::open(fixture("images/etcher-test.img")).unwrap();
    let (mut target, data) = MemTarget::new("tiny");
    target.capacity = Some(1024);
    let err = flash(
        &image,
        vec![Box::new(target)],
        &FlashOptions::default(),
        &|_| {},
        &CancelToken::new(),
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::NoSpace);
    assert!(data.lock().unwrap().is_empty(), "nothing should be written");
}

#[test]
fn sparse_write_skips_unmapped_ranges_and_still_verifies() {
    let image = Image::open(fixture("metadata/zip/etcher-test-with-bmap.zip")).unwrap();
    assert!(
        image.metadata().block_map.is_some(),
        "fixture should carry a bmap"
    );
    let full = reference();

    // Pre-fill the destination with a marker byte so unwritten (unmapped)
    // regions are visibly untouched, not quietly zeroed by the target.
    let (target, data) = MemTarget::new("sparse");
    data.lock().unwrap().resize(full.len(), 0xAA);

    let recorder = Recorder::default();
    let outcome = flash(
        &image,
        vec![Box::new(target)],
        &FlashOptions::default(),
        &recorder.sink(),
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(outcome.successful, vec!["sparse".to_string()]);
    assert!(outcome.failed.is_empty());

    let written = data.lock().unwrap().clone();
    assert_eq!(written.len(), full.len());
    assert!(
        written.contains(&0xAA),
        "some bytes should have been left untouched (unmapped)"
    );
    // Mapped bytes must match the image exactly.
    for &(start, end) in &image
        .metadata()
        .block_map
        .as_ref()
        .unwrap()
        .mapped_byte_ranges()
    {
        let (start, end) = (start as usize, end as usize);
        assert_eq!(written[start..end], full[start..end]);
    }
}

#[test]
fn cancellation() {
    let image = Image::open(fixture("images/etcher-test.img")).unwrap();
    let (target, _) = MemTarget::new("t");
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = flash(
        &image,
        vec![Box::new(target)],
        &FlashOptions::default(),
        &|_| {},
        &cancel,
    )
    .unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled);
}
