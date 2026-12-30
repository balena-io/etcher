//! Ported from etcher-sdk's format specs (`etcher-sdk/tests/*.spec.ts`),
//! using the same fixtures (`tests/fixtures`, copied from etcher-sdk `tests/data`).

use std::io::Read;
use std::path::PathBuf;

use etcher_core::ErrorCode;
use etcher_image::{Format, Image, NO_MATCHING_FILE_MSG, PartitionTable, PartitionTableKind};

fn fixture(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(rel)
}

fn read_all(image: &Image) -> Vec<u8> {
    let mut out = Vec::new();
    image.reader().unwrap().read_to_end(&mut out).unwrap();
    out
}

fn reference() -> Vec<u8> {
    std::fs::read(fixture("images/etcher-test.img")).unwrap()
}

fn expected_partitions(rel: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(fixture(rel)).unwrap()).unwrap()
}

fn assert_partitions(table: &Option<PartitionTable>, kind: PartitionTableKind, rel: &str) {
    let table = table.as_ref().expect("partition table");
    assert_eq!(table.kind, kind);
    assert_eq!(
        serde_json::to_value(&table.partitions).unwrap(),
        expected_partitions(rel)
    );
}

#[test]
fn raw_mbr_image() {
    let image = Image::open(fixture("images/etcher-test.img")).unwrap();
    let meta = image.metadata();
    assert_eq!(meta.size, Some(5_242_880));
    assert!(!meta.is_size_estimated);
    assert!(!meta.is_compressed);
    assert_eq!(meta.compressed_size, None);
    assert_eq!(meta.name, "etcher-test.img");
    assert_partitions(
        &meta.partition_table,
        PartitionTableKind::Mbr,
        "images/etcher-test-partitions.json",
    );
    assert_eq!(read_all(&image), reference());
}

#[test]
fn iso_is_raw() {
    let image = Image::open(fixture("images/etcher-test.iso")).unwrap();
    assert!(image.metadata().formats.is_empty());
    assert_eq!(image.metadata().size, Some(5_242_880));
}

#[test]
fn gzip() {
    let path = fixture("gz/etcher-test.img.gz");
    let image = Image::open(&path).unwrap();
    let meta = image.metadata();
    assert_eq!(meta.formats, vec![Format::Gzip]);
    assert_eq!(meta.size, Some(5_242_880));
    assert!(meta.is_size_estimated);
    assert_eq!(
        meta.compressed_size,
        Some(std::fs::metadata(&path).unwrap().len())
    );
    assert_eq!(meta.name, "etcher-test.img");
    assert_partitions(
        &meta.partition_table,
        PartitionTableKind::Mbr,
        "images/etcher-test-partitions.json",
    );
    assert_eq!(read_all(&image), reference());
}

#[test]
fn gzip_gpt() {
    let image = Image::open(fixture("images/etcher-gpt-test.img.gz")).unwrap();
    assert_partitions(
        &image.metadata().partition_table,
        PartitionTableKind::Gpt,
        "images/etcher-gpt-test-partitions.json",
    );
}

#[test]
fn bzip2() {
    for name in ["bz2/etcher-test.img.bz2", "bz2/etcher-test-9.img.bz2"] {
        let image = Image::open(fixture(name)).unwrap();
        let meta = image.metadata();
        assert_eq!(meta.formats, vec![Format::Bzip2]);
        // Estimated from the partition table: the end of the last partition.
        assert_eq!(meta.size, Some(1_114_112 + 1_048_576));
        assert!(meta.is_size_estimated);
        assert_eq!(read_all(&image), reference(), "{name}");
    }
}

#[test]
fn xz_size_from_index() {
    let image = Image::open(fixture("xz/etcher-test.img.xz")).unwrap();
    let meta = image.metadata();
    assert_eq!(meta.formats, vec![Format::Xz]);
    assert_eq!(meta.size, Some(5_242_880));
    assert!(!meta.is_size_estimated);
    assert_eq!(read_all(&image), reference());
}

#[test]
fn xz_detected_by_content() {
    for name in [
        "unrecognized/xz-without-extension",
        "unrecognized/xz-with-invalid-extension.foo",
    ] {
        let image = Image::open(fixture(name)).unwrap();
        assert_eq!(image.metadata().formats, vec![Format::Xz], "{name}");
        assert_eq!(read_all(&image), reference(), "{name}");
    }
}

#[test]
fn zip_variants() {
    for (name, compressed) in [
        ("zip/zip-directory-etcher-test-only.zip", 7791),
        ("zip/zip-directory-etcher-test-and-misc.zip", 7791),
        ("zip/zip-deflate.zip", 8850),
    ] {
        let image = Image::open(fixture(name)).unwrap();
        let meta = image.metadata();
        assert_eq!(meta.formats, vec![Format::Zip]);
        assert_eq!(meta.size, Some(5_242_880), "{name}");
        assert!(!meta.is_size_estimated);
        assert_eq!(meta.compressed_size, Some(compressed), "{name}");
        assert_partitions(
            &meta.partition_table,
            PartitionTableKind::Mbr,
            "images/etcher-test-partitions.json",
        );
        assert_eq!(read_all(&image), reference(), "{name}");
    }
}

#[test]
fn zip_errors() {
    for name in [
        "zip/zip-directory-empty.zip",
        "zip/zip-directory-no-image-only-misc.zip",
    ] {
        let err = Image::open(fixture(name)).unwrap_err();
        assert_eq!(err.message, NO_MATCHING_FILE_MSG, "{name}");
    }
    let err = Image::open(fixture("zip/zip-deflate64.zip")).unwrap_err();
    assert_eq!(err.code, ErrorCode::UnsupportedFormat);
    assert_eq!(err.message, "unsupported compression method: 9");
}

#[test]
fn zip_manifest() {
    let image = Image::open(fixture("metadata/zip/etcher-test-with-manifest.zip")).unwrap();
    let meta = image.metadata();
    let manifest = meta.manifest.as_ref().unwrap();
    assert_eq!(meta.name, "Etcher Test");
    assert_eq!(manifest.version.as_deref(), Some("1.0.0"));
    assert_eq!(manifest.url.as_deref(), Some("https://www.example.com"));
    assert_eq!(
        manifest.support_url.as_deref(),
        Some("https://www.example.com/support/")
    );
    assert_eq!(
        manifest.release_notes_url.as_deref(),
        Some("http://downloads.example.com/release_notes.txt")
    );
    assert_eq!(manifest.checksum_type.as_deref(), Some("md5"));
    assert_eq!(
        manifest.checksum.as_deref(),
        Some("add060b285d512f56c175b76b7ef1bee")
    );
    assert_eq!(manifest.bytes_to_zero_out_from_the_beginning, Some(512));
    assert_eq!(manifest.recommended_drive_size, Some(4_294_967_296));
    assert!(meta.is_etch);
    assert_eq!(meta.compressed_size, Some(7791));
}

#[test]
fn zip_invalid_manifest() {
    let err = Image::open(fixture("metadata/zip/etcher-test-invalid-manifest.zip")).unwrap_err();
    assert_eq!(err.message, "Invalid archive manifest.json");
}

#[test]
fn zip_logo_and_instructions() {
    let logo = Image::open(fixture("metadata/zip/etcher-test-with-logo.zip")).unwrap();
    assert_eq!(
        logo.metadata().logo.as_deref(),
        Some("<svg xmlns=\"http://www.w3.org/2000/svg\">\n  <text>Hello World</text>\n</svg>\n")
    );
    let instructions =
        Image::open(fixture("metadata/zip/etcher-test-with-instructions.zip")).unwrap();
    assert_eq!(
        instructions.metadata().instructions.as_deref(),
        Some("# Example Next Steps\n\nLorem ipsum dolor sit amet.\n")
    );
}

#[test]
fn zip_bmap() {
    let image = Image::open(fixture("metadata/zip/etcher-test-with-bmap.zip")).unwrap();
    let meta = image.metadata();
    let map = meta.block_map.as_ref().unwrap();
    assert_eq!(map.block_size, 4096);
    assert_eq!(map.mapped_blocks_count, 21);
    assert_eq!(map.ranges.len(), 4);
    assert_eq!((map.ranges[3].start, map.ranges[3].end), (1279, 1279));
    assert_eq!(meta.blockmapped_size, Some(21 * 4096));
    assert_eq!(read_all(&image), reference());
}

#[test]
fn nested_archives() {
    for name in ["nested/data.img.zip", "nested/data.img.zip.gz.bz2.xz"] {
        let image = Image::open(fixture(name)).unwrap();
        assert_eq!(image.metadata().name, "data.img", "{name}");
        assert_eq!(read_all(&image), b"some data\n", "{name}");
    }
    let nested = Image::open(fixture("nested/data.img.zip.gz.bz2.xz")).unwrap();
    assert_eq!(
        nested.metadata().formats,
        vec![Format::Xz, Format::Bzip2, Format::Gzip, Format::Zip]
    );
}

#[test]
fn dmg_not_supported_yet() {
    for name in [
        "dmg/etcher-test-zlib.dmg",
        "nested/data.dmg.zip",
        "nested/data.dmg.zip.gz.bz2.xz",
    ] {
        let err = Image::open(fixture(name)).unwrap_err();
        assert_eq!(err.code, ErrorCode::UnsupportedFormat, "{name}");
    }
}

#[test]
fn raw_image_with_dmg_extension() {
    let image = Image::open(fixture("images/raw-image-not-a-dmg.dmg")).unwrap();
    assert_eq!(image.metadata().name, "raw-image-not-a-dmg.dmg");
    assert_eq!(read_all(&image), b"some data\n");
}

#[test]
fn root_position_tracks_compressed_bytes() {
    let path = fixture("xz/etcher-test.img.xz");
    let image = Image::open(&path).unwrap();
    let mut reader = image.reader().unwrap();
    std::io::copy(&mut reader, &mut std::io::sink()).unwrap();
    assert_eq!(
        reader.root_position(),
        std::fs::metadata(&path).unwrap().len()
    );
}
