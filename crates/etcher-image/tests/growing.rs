//! `Image::open_growing`: the same fixtures `fixtures.rs` uses, opened
//! against a file a (simulated) download is still writing, instead of a
//! plain, finished one.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use etcher_image::{DownloadState, Format, Image};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

fn reference() -> Vec<u8> {
    std::fs::read(fixture("images/etcher-test.img")).unwrap()
}

fn read_all(image: &Image) -> Vec<u8> {
    let mut out = Vec::new();
    image.reader().unwrap().read_to_end(&mut out).unwrap();
    out
}

/// Copies `src` into a fresh temp file and opens it as an already-finished
/// "growing" download: the simplest case (no actual waiting), but it still
/// exercises `open_growing`'s own sniffing/metadata path, distinct from
/// `Image::open`'s.
fn open_growing_finished(src: &std::path::Path) -> (tempfile::TempDir, Image) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("download");
    std::fs::copy(src, &path).unwrap();
    let total = std::fs::metadata(&path).unwrap().len();
    let state = DownloadState::finished(Ok(()));
    let image = Image::open_growing(&path, state, total).unwrap();
    (dir, image)
}

#[test]
fn raw_image_matches_open() {
    let (_dir, image) = open_growing_finished(&fixture("images/etcher-test.img"));
    let meta = image.metadata();
    assert_eq!(meta.size, Some(5_242_880));
    assert!(!meta.is_size_estimated);
    assert!(!meta.is_compressed);
    assert_eq!(meta.compressed_size, None);
    assert_eq!(read_all(&image), reference());
}

#[test]
fn gzip_matches_open() {
    let path = fixture("gz/etcher-test.img.gz");
    let (_dir, image) = open_growing_finished(&path);
    let meta = image.metadata();
    assert_eq!(meta.formats, vec![Format::Gzip]);
    // Unlike `Image::open`, there's no gzip ISIZE trailer peek here (it
    // needs bytes at the true end of the file, unsafe to assume exist
    // early): the size comes from the partition table instead, which for
    // this fixture's last partition undercounts the true 5 MiB — a real
    // difference from `open`'s own (lucky, exact-by-trailer) answer, and
    // exactly the documented tradeoff of growing mode.
    assert_eq!(meta.size, Some(2_162_688));
    assert!(meta.is_size_estimated);
    assert_eq!(
        meta.compressed_size,
        Some(std::fs::metadata(&path).unwrap().len())
    );
    assert_eq!(read_all(&image), reference());
}

#[test]
fn zip_matches_open() {
    let path = fixture("zip/zip-directory-etcher-test-only.zip");
    let (_dir, image) = open_growing_finished(&path);
    let meta = image.metadata();
    assert_eq!(meta.formats, vec![Format::Zip]);
    // The zip entry's own local header carries its uncompressed size, so
    // this is exact, not estimated, same as a top-level zip through `open`.
    assert_eq!(meta.size, Some(5_242_880));
    assert!(!meta.is_size_estimated);
    assert_eq!(
        meta.compressed_size,
        Some(std::fs::metadata(&path).unwrap().len())
    );
    assert_eq!(read_all(&image), reference());
}

/// Opens a raw image whose file is still being written to by a background
/// thread (real delays, not already finished), proving the whole chain —
/// `Image::open_growing`, its reader, and the `GrowingReader` underneath —
/// actually waits for bytes rather than happening to work only because the
/// file was already complete above.
#[test]
fn blocks_until_the_background_write_catches_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("download");
    std::fs::write(&path, b"").unwrap();
    let data = reference();
    let total = data.len() as u64;
    let state = DownloadState::new();

    // Started before `open_growing`: it blocks reading the first 512 bytes
    // for sniffing, so nothing must wait on the image being open first.
    let writer_path = path.clone();
    let writer_state = state.clone();
    let writer_data = data.clone();
    let writer = std::thread::spawn(move || {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&writer_path)
            .unwrap();
        for chunk in writer_data.chunks(64 * 1024) {
            std::thread::sleep(Duration::from_millis(2));
            file.write_all(chunk).unwrap();
            file.flush().unwrap();
            writer_state.advance(file.metadata().unwrap().len());
        }
        writer_state.finish(Ok(()));
    });

    let image = Image::open_growing(&path, state.clone(), total).unwrap();
    assert_eq!(read_all(&image), data);
    writer.join().unwrap();
}

/// A download that fails partway surfaces as a read error, not a short read.
#[test]
fn a_failed_download_is_surfaced_through_the_image_reader() {
    // More than `open_growing`'s own 512-byte sniff + 64 KiB partition probe
    // need, so opening succeeds and only the later full read (through
    // `reader()`) runs into the cut-off and surfaces the download's error.
    let available = 200 * 1024;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("download");
    std::fs::write(&path, &reference()[..available]).unwrap();
    let state = DownloadState::new();
    state.advance(available as u64);
    state.finish(Err(etcher_core::EtcherError::new(
        etcher_core::ErrorCode::InvalidSource,
        "connection dropped",
    )));

    let image = Image::open_growing(&path, Arc::clone(&state), reference().len() as u64).unwrap();
    let mut reader = image.reader().unwrap();
    let mut out = Vec::new();
    let err = reader.read_to_end(&mut out).unwrap_err();
    assert!(err.to_string().contains("connection dropped"));
}
