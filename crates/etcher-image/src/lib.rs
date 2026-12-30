//! Image sources for Etcher.
//!
//! [`Image::open`] inspects a file, works out how it is wrapped (gzip, bzip2,
//! xz, zstd, zip, possibly nested) and produces [`SourceMetadata`].
//! [`Image::reader`] then replays those layers to give a streaming reader of
//! the raw disk image. This is the Rust port of etcher-sdk's
//! `getInnerSource()` / `SourceSource` machinery. [`Image::balena`] reads a
//! balenaOS image's boot partition (device type, version, `config.json`).

mod balena;
mod format;
mod growing;
mod image;
mod meta;
mod partition;
mod peek;
mod url_source;
mod xz_index;
mod zip_stream;

pub use balena::{
    BalenaBoot, BalenaConfig, BalenaImage, ConfigCheck, ConfigSummary, Provisioning, check_config,
};
pub use format::{Format, IMAGE_EXTENSIONS, SOURCE_EXTENSIONS, is_image_name};
pub use growing::{DownloadState, GrowingReader};
pub use image::{Image, ImageReader, SourceMetadata};
pub use meta::{BlockMap, BlockRange, Manifest};
pub use partition::{Partition, PartitionTable, PartitionTableKind, PartitionType, ReadAt};
pub use url_source::{
    RequestMethod, SourceInput, StreamingDownload, UrlRequest, fetch_streaming, fetch_to_temp,
    resolve_source,
};

/// Error message when a zip archive has no disk image in it (same text as etcher-sdk).
pub const NO_MATCHING_FILE_MSG: &str = "Can't find a matching file in this zip archive";
