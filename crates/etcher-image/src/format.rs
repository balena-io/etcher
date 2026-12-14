use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A container or compression layer around a disk image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Zip,
    Dmg,
}

/// Extensions that identify a disk image inside a zip archive
/// (`SourceDestination.imageExtensions` in etcher-sdk).
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "img",
    "iso",
    "bin",
    "dsk",
    "hddimg",
    "raw",
    "dmg",
    "sdcard",
    "rpi-sdimg",
    "wic",
];

/// Whether a zip entry name looks like a disk image (etcher-sdk's `matchSupportedExtensions`).
pub fn is_image_name(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rfind('.') {
        Some(dot) if dot + 1 < base.len() => {
            IMAGE_EXTENSIONS.contains(&base[dot + 1..].to_ascii_lowercase().as_str())
        }
        _ => false,
    }
}

/// Extensions offered when a user picks an image file: raw images plus the
/// containers Etcher can open. Etcher's list (`etcher/lib/shared/supported-formats.ts`)
/// also has `dmg`, `etch` and `vhd`; they are left out until Etcher can read them.
pub const SOURCE_EXTENSIONS: &[&str] = &[
    "img",
    "iso",
    "bin",
    "dsk",
    "hddimg",
    "raw",
    "sdcard",
    "rpi-sdimg",
    "wic",
    "gz",
    "bz2",
    "xz",
    "zst",
    "zip",
];

/// Identifies a streaming format from its first bytes. DMG is detected
/// separately because its signature lives at the end of the file.
pub(crate) fn sniff(head: &[u8]) -> Option<Format> {
    if head.starts_with(&[0x1f, 0x8b]) {
        Some(Format::Gzip)
    } else if head.starts_with(b"BZh") {
        Some(Format::Bzip2)
    } else if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
        Some(Format::Xz)
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Some(Format::Zstd)
    } else if head.starts_with(b"PK\x03\x04") {
        Some(Format::Zip)
    } else {
        None
    }
}

/// Extensions removed from the file name when deriving an image name.
pub(crate) const COMPRESSION_EXTENSIONS: &[&str] = &["gz", "bz2", "xz", "zst", "zstd", "zip"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_names() {
        assert!(is_image_name("foo/bar.img"));
        assert!(is_image_name("balena.RPI-SDIMG"));
        assert!(!is_image_name("foo/.DS_Store"));
        assert!(!is_image_name("foo/img"));
        assert!(!is_image_name("foo."));
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff(&[0x1f, 0x8b, 8]), Some(Format::Gzip));
        assert_eq!(sniff(b"BZh9"), Some(Format::Bzip2));
        assert_eq!(sniff(b"PK\x03\x04rest"), Some(Format::Zip));
        assert_eq!(sniff(b"\0\0\0\0"), None);
    }
}
