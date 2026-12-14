use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use etcher_core::{ErrorCode, EtcherError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use zip::{CompressionMethod, ZipArchive};

use crate::format::{COMPRESSION_EXTENSIONS, Format, is_image_name, sniff};
use crate::growing::{DownloadState, GrowingReader};
use crate::meta::{BlockMap, Manifest};
use crate::partition::PartitionTable;
use crate::peek::{BoxRead, CountingReader, peek, read_full};
use crate::{NO_MATCHING_FILE_MSG, xz_index, zip_stream};

/// Bytes of the decompressed image read to find the partition table. Enough
/// for an MBR plus a GPT header and 128 entries on 4K-sector disks.
const PARTITION_PROBE: usize = 64 * 1024;
/// Guard against pathological nesting (`.gz.gz.gz…`).
const MAX_LAYERS: usize = 8;

/// What Etcher knows about an image before writing it. Mirrors etcher-sdk's
/// `Metadata` (`etcher-sdk/lib/source-destination/metadata.ts`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceMetadata {
    pub name: String,
    /// Uncompressed size in bytes, if known.
    pub size: Option<u64>,
    /// True if `size` is a lower bound (e.g. from the partition table).
    pub is_size_estimated: bool,
    /// Size of the compressed data, if the image is compressed.
    pub compressed_size: Option<u64>,
    pub is_compressed: bool,
    /// Layers around the raw image, outermost first.
    pub formats: Vec<Format>,
    pub partition_table: Option<PartitionTable>,
    pub manifest: Option<Manifest>,
    pub block_map: Option<BlockMap>,
    pub blockmapped_size: Option<u64>,
    pub logo: Option<String>,
    pub instructions: Option<String>,
    /// True if the archive carries Etcher metadata (`.meta/`).
    pub is_etch: bool,
}

#[derive(Clone, Debug)]
enum Layer {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    /// Entry of a top-level zip, read directly from its offset in the file.
    ZipEntry {
        data_offset: u64,
        compressed_size: u64,
        method: u16,
    },
    /// Entry of a zip nested in another layer, found by streaming.
    StreamZip {
        name: String,
    },
}

/// Where [`Image::reader`] reads the outermost (possibly still-growing) file
/// from.
#[derive(Debug)]
enum Root {
    File,
    /// Backed by a file a background download thread is still writing to
    /// (see [`Image::open_growing`]).
    Growing(Arc<DownloadState>),
}

/// An opened image source. Cheap to keep around: [`Image::reader`] reopens
/// the file each time, so the same image can be read for writing and again
/// for verification.
#[derive(Debug)]
pub struct Image {
    path: PathBuf,
    layers: Vec<Layer>,
    metadata: SourceMetadata,
    root: Root,
}

/// Streaming reader of the raw disk image.
pub struct ImageReader {
    inner: BoxRead,
    root_position: Arc<AtomicU64>,
}

impl ImageReader {
    /// Bytes consumed from the outermost file so far.
    pub fn root_position(&self) -> u64 {
        self.root_position.load(Ordering::Relaxed)
    }

    /// Shared counter for [`Self::root_position`], for use from other threads.
    pub fn root_position_handle(&self) -> Arc<AtomicU64> {
        self.root_position.clone()
    }
}

impl Read for ImageReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

fn invalid(msg: impl Into<String>) -> EtcherError {
    EtcherError::new(ErrorCode::InvalidSource, msg)
}

fn unsupported(msg: impl Into<String>) -> EtcherError {
    EtcherError::new(ErrorCode::UnsupportedFormat, msg)
}

/// Maps decoder errors: `Unsupported` becomes a format error, the rest invalid source.
fn decode_err(context: &str, e: io::Error) -> EtcherError {
    if e.kind() == io::ErrorKind::Unsupported {
        unsupported(e.to_string())
    } else {
        invalid(format!("{context}: {e}"))
    }
}

impl Image {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path)
            .map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
        let file_meta = file
            .metadata()
            .map_err(|e| EtcherError::io(format!("reading {}", path.display()), e))?;
        if file_meta.is_dir() {
            return Err(invalid(format!("{} is a directory", path.display())));
        }
        let file_len = file_meta.len();

        if extension(&path).as_deref() == Some("dmg") && is_dmg(&mut file, file_len) {
            return Err(unsupported("DMG images are not supported yet"));
        }

        let mut head = [0u8; 512];
        let head_len =
            read_full(&mut file, &mut head).map_err(|e| EtcherError::io("reading image", e))?;
        let head = &head[..head_len];

        let mut layers = Vec::new();
        let mut metadata = SourceMetadata::default();
        let mut inner_size = None;
        let mut inner_name = None;

        if sniff(head) == Some(Format::Zip) {
            let entry = open_top_zip(&path, &mut metadata)?;
            inner_size = Some(entry.size);
            inner_name = Some(entry.name);
            metadata.compressed_size = Some(entry.compressed_size);
            layers.push(entry.layer);
        }

        // Walk the remaining layers by streaming, sniffing each decoded stream.
        let stream = open_stream(&path, &layers, Arc::default())?;
        let (layers, mut stream, sniffed_size, sniffed_name) = sniff_layers(stream, layers)?;
        inner_size = sniffed_size.or(inner_size);
        inner_name = sniffed_name.or(inner_name);

        // Partition table from the start of the raw image.
        let mut probe = vec![0u8; PARTITION_PROBE];
        let probe_len =
            read_full(&mut stream, &mut probe).map_err(|e| decode_err("decompressing image", e))?;
        probe.truncate(probe_len);
        metadata.partition_table = if layers.is_empty() {
            let mut read_at = |offset: u64, buf: &mut [u8]| -> io::Result<()> {
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(buf)
            };
            PartitionTable::parse(&probe, Some(&mut read_at))
        } else {
            PartitionTable::parse(&probe, None)
        };
        let table_end = metadata
            .partition_table
            .as_ref()
            .and_then(PartitionTable::last_byte);

        metadata.formats = layers.iter().map(layer_format).collect();
        metadata.is_compressed = !layers.is_empty();
        if metadata.is_compressed && metadata.compressed_size.is_none() {
            metadata.compressed_size = Some(file_len);
        }

        // Size, following etcher-sdk's rules per format.
        let (size, estimated) = if layers.is_empty() {
            (Some(file_len), false)
        } else if let Some(size) = inner_size {
            (Some(size), false)
        } else if layers.len() == 1 {
            match layers[0] {
                Layer::Xz => match xz_index::uncompressed_size(&mut file, file_len) {
                    Ok(size) => (Some(size), false),
                    Err(_) => (table_end, true),
                },
                Layer::Gzip => {
                    // ISIZE trailer: uncompressed size mod 2^32.
                    let mut isize_ = [0u8; 4];
                    let trailer = file_len
                        .checked_sub(4)
                        .and_then(|pos| file.seek(SeekFrom::Start(pos)).ok())
                        .and_then(|_| file.read_exact(&mut isize_).ok());
                    let footer = trailer.map(|_| u32::from_le_bytes(isize_) as u64);
                    (footer.max(table_end), true)
                }
                Layer::Zstd => {
                    let frame = zstd::zstd_safe::get_frame_content_size(head).ok().flatten();
                    (frame.max(table_end), true)
                }
                _ => (table_end, true),
            }
        } else {
            (table_end, true)
        };
        metadata.size = size;
        metadata.is_size_estimated = estimated && size.is_some();

        metadata.name = metadata
            .manifest
            .as_ref()
            .and_then(|m| m.name.clone())
            .or(inner_name)
            .unwrap_or_else(|| strip_compression_extensions(&path));

        Ok(Self {
            path,
            layers,
            metadata,
            root: Root::File,
        })
    }

    /// Opens an image that's still being downloaded into `path` by `state`,
    /// instead of a plain, finished file. `total` is the download's final
    /// size (`Content-Length`): unlike the file's current length, it never
    /// shrinks back down as the file grows, and it's known up front, so it
    /// stands in everywhere [`open`](Self::open) would use the file's own
    /// length.
    ///
    /// Differs from [`open`](Self::open) in three ways, all because the
    /// bytes near the true end of the file may not exist on disk yet, and
    /// seeking to check would block this call on the download finishing,
    /// defeating the point of pipelining:
    /// - no DMG check, and no eager, seeking `ZipArchive` for a top-level
    ///   zip (it needs the whole file for its central directory) — a
    ///   top-level zip goes through the same local-header streaming scanner
    ///   used for one nested inside other compression, which is all a
    ///   growing file can support anyway (no seeking);
    /// - no `.meta/` (logo, instructions, manifest, `image.bmap`) from a
    ///   top-level zip, since reading it needs that same eager path —
    ///   nothing reads it short of a bmap-aware streaming zip reader, not
    ///   built yet. balenaCloud's own zip downloads don't carry one anyway
    ///   (confirmed against the live API), so this doesn't affect the
    ///   primary real-world case;
    /// - no exact size from an xz index, a gzip ISIZE trailer or a zstd
    ///   frame header, and no backup GPT read for a raw, uncompressed
    ///   download: the size falls back to the partition table (marked
    ///   estimated), same as `open` already does for anything it can't get
    ///   an exact size for. A raw, uncompressed download is the one
    ///   exception: its exact size is `total` itself, no estimate needed.
    pub fn open_growing(
        path: impl AsRef<Path>,
        state: Arc<DownloadState>,
        total: u64,
    ) -> Result<Self> {
        let path = path.as_ref().to_path_buf();

        // No separate top-level-zip sniff here (unlike `open`): `sniff_layers`
        // peeks the same first bytes itself and treats a top-level zip the
        // same as a nested one, by design (see the doc comment above).
        let mut metadata = SourceMetadata::default();
        let stream = open_stream_growing(&path, &[], Arc::default(), state.clone())?;
        let (layers, mut stream, inner_size, inner_name) = sniff_layers(stream, Vec::new())?;

        // Partition table from the start of the raw image.
        let mut probe = vec![0u8; PARTITION_PROBE];
        let probe_len =
            read_full(&mut stream, &mut probe).map_err(|e| decode_err("decompressing image", e))?;
        probe.truncate(probe_len);
        metadata.partition_table = PartitionTable::parse(&probe, None);
        let table_end = metadata
            .partition_table
            .as_ref()
            .and_then(PartitionTable::last_byte);

        metadata.formats = layers.iter().map(layer_format).collect();
        metadata.is_compressed = !layers.is_empty();
        if metadata.is_compressed {
            metadata.compressed_size = Some(total);
        }

        let (size, estimated) = if layers.is_empty() {
            (Some(total), false)
        } else if let Some(size) = inner_size {
            (Some(size), false)
        } else {
            (table_end, true)
        };
        metadata.size = size;
        metadata.is_size_estimated = estimated && size.is_some();

        metadata.name = inner_name.unwrap_or_else(|| strip_compression_extensions(&path));

        Ok(Self {
            path,
            layers,
            metadata,
            root: Root::Growing(state),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn metadata(&self) -> &SourceMetadata {
        &self.metadata
    }

    /// True for an image opened with [`Image::open_growing`] whose file may
    /// still be incomplete — callers that would otherwise seek straight into
    /// the backing file (bypassing [`Image::reader`]'s growing-aware
    /// streaming) need to check this first, or they risk reading past
    /// whatever the download has written so far.
    pub fn is_growing(&self) -> bool {
        matches!(self.root, Root::Growing(_))
    }

    /// Opens a fresh streaming reader of the raw disk image.
    pub fn reader(&self) -> Result<ImageReader> {
        let root_position = Arc::new(AtomicU64::new(0));
        let inner = match &self.root {
            Root::File => open_stream(&self.path, &self.layers, root_position.clone())?,
            Root::Growing(state) => open_stream_growing(
                &self.path,
                &self.layers,
                root_position.clone(),
                state.clone(),
            )?,
        };
        Ok(ImageReader {
            inner,
            root_position,
        })
    }
}

/// `(layers found, the stream past them, the inner file's size and name, if
/// a zip entry gave them)`.
type SniffedLayers = (Vec<Layer>, BoxRead, Option<u64>, Option<String>);

/// Walks layers by streaming (gz/bz2/xz/zstd/zip) starting from `stream`,
/// appending each one found to `layers`. Shared by [`Image::open`] (after
/// its eager, seeking top-level-zip special case, if any) and
/// [`Image::open_growing`] (which has no such special case: everything,
/// including a top-level zip, goes through here).
fn sniff_layers(mut stream: BoxRead, mut layers: Vec<Layer>) -> Result<SniffedLayers> {
    let mut inner_size = None;
    let mut inner_name = None;
    loop {
        let (head, rest) = peek(stream, 512).map_err(|e| decode_err("decompressing image", e))?;
        stream = rest;
        let layer = match sniff(&head) {
            None => break,
            Some(Format::Gzip) => Layer::Gzip,
            Some(Format::Bzip2) => Layer::Bzip2,
            Some(Format::Xz) => Layer::Xz,
            Some(Format::Zstd) => Layer::Zstd,
            Some(Format::Zip) => {
                let entry = zip_stream::find_entry(stream, None)
                    .map_err(|e| decode_err("reading zip", e))?
                    .ok_or_else(|| invalid(NO_MATCHING_FILE_MSG))?;
                if extension(Path::new(&entry.name)).as_deref() == Some("dmg") {
                    return Err(unsupported("DMG images are not supported yet"));
                }
                inner_size = entry.size;
                inner_name = Some(base_name(&entry.name));
                stream = entry.reader;
                layers.push(Layer::StreamZip { name: entry.name });
                continue;
            }
            Some(Format::Dmg) => unreachable!("DMG is not sniffed from a stream"),
        };
        stream = wrap(&layer, stream)?;
        // The name and size of an inner zip no longer apply once something wraps it
        // (cannot happen in practice: zip entries must be named like images).
        layers.push(layer);
        if layers.len() > MAX_LAYERS {
            return Err(invalid("too many nested compression layers"));
        }
    }
    Ok((layers, stream, inner_size, inner_name))
}

/// Opens `path` and applies `layers` in order.
fn open_stream(path: &Path, layers: &[Layer], counter: Arc<AtomicU64>) -> Result<BoxRead> {
    let mut file =
        File::open(path).map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
    let mut rest = layers;
    let mut stream: BoxRead = match layers.first() {
        Some(Layer::ZipEntry {
            data_offset,
            compressed_size,
            method,
        }) => {
            rest = &layers[1..];
            file.seek(SeekFrom::Start(*data_offset))
                .map_err(|e| EtcherError::io("seeking zip entry", e))?;
            let raw = CountingReader::new(file, counter).take(*compressed_size);
            match method {
                8 => Box::new(flate2::read::DeflateDecoder::new(raw)),
                _ => Box::new(raw),
            }
        }
        _ => Box::new(CountingReader::new(file, counter)),
    };
    for layer in rest {
        stream = match layer {
            Layer::StreamZip { name } => {
                zip_stream::find_entry(stream, Some(name))
                    .map_err(|e| decode_err("reading zip", e))?
                    .ok_or_else(|| invalid(NO_MATCHING_FILE_MSG))?
                    .reader
            }
            other => wrap(other, stream)?,
        };
    }
    Ok(stream)
}

/// Like [`open_stream`], but reads the outermost file through a
/// [`GrowingReader`] tailing `state` instead of a plain, finished `File`.
/// `layers` can never start with a [`Layer::ZipEntry`] here: `open_growing`
/// never produces one (see its doc comment), since that layer needs seeking
/// a growing file can't support.
fn open_stream_growing(
    path: &Path,
    layers: &[Layer],
    counter: Arc<AtomicU64>,
    state: Arc<DownloadState>,
) -> Result<BoxRead> {
    let reader = GrowingReader::open(path, state)?;
    let mut stream: BoxRead = Box::new(CountingReader::new(reader, counter));
    for layer in layers {
        stream = match layer {
            Layer::StreamZip { name } => {
                zip_stream::find_entry(stream, Some(name))
                    .map_err(|e| decode_err("reading zip", e))?
                    .ok_or_else(|| invalid(NO_MATCHING_FILE_MSG))?
                    .reader
            }
            Layer::ZipEntry { .. } => {
                unreachable!("open_growing never produces a ZipEntry layer")
            }
            other => wrap(other, stream)?,
        };
    }
    Ok(stream)
}

fn wrap(layer: &Layer, stream: BoxRead) -> Result<BoxRead> {
    Ok(match layer {
        Layer::Gzip => Box::new(flate2::read::MultiGzDecoder::new(stream)),
        Layer::Bzip2 => Box::new(bzip2::read::MultiBzDecoder::new(stream)),
        Layer::Xz => Box::new(liblzma::read::XzDecoder::new_multi_decoder(stream)),
        Layer::Zstd => Box::new(
            zstd::stream::read::Decoder::new(stream)
                .map_err(|e| decode_err("opening zstd stream", e))?,
        ),
        Layer::ZipEntry { .. } | Layer::StreamZip { .. } => {
            unreachable!("zip layers are opened in open_stream")
        }
    })
}

fn layer_format(layer: &Layer) -> Format {
    match layer {
        Layer::Gzip => Format::Gzip,
        Layer::Bzip2 => Format::Bzip2,
        Layer::Xz => Format::Xz,
        Layer::Zstd => Format::Zstd,
        Layer::ZipEntry { .. } | Layer::StreamZip { .. } => Format::Zip,
    }
}

struct TopZipEntry {
    layer: Layer,
    name: String,
    size: u64,
    compressed_size: u64,
}

/// Picks the largest disk image in a zip, as etcher-sdk's `RandomAccessZipSource`
/// does, and loads any `.meta/` files next to it into `metadata`.
fn open_top_zip(path: &Path, metadata: &mut SourceMetadata) -> Result<TopZipEntry> {
    let file =
        File::open(path).map_err(|e| EtcherError::io(format!("opening {}", path.display()), e))?;
    let mut archive = ZipArchive::new(file).map_err(|e| invalid(format!("reading zip: {e}")))?;

    let mut best: Option<(usize, u64)> = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index_raw(i)
            .map_err(|e| invalid(format!("reading zip: {e}")))?;
        let name = entry
            .name()
            .map_err(|e| invalid(format!("reading zip: {e}")))?;
        if !entry.is_dir()
            && is_image_name(&name)
            && best.is_none_or(|(_, size)| entry.size() > size)
        {
            best = Some((i, entry.size()));
        }
    }
    let (index, _) = best.ok_or_else(|| invalid(NO_MATCHING_FILE_MSG))?;

    let entry = archive
        .by_index_raw(index)
        .map_err(|e| invalid(format!("reading zip: {e}")))?;
    if entry
        .name()
        .is_ok_and(|n| extension(Path::new(n.as_ref())).as_deref() == Some("dmg"))
    {
        return Err(unsupported("DMG images are not supported yet"));
    }
    let method = method_code(entry.compression());
    if method != 0 && method != 8 {
        return Err(unsupported(format!(
            "unsupported compression method: {method}"
        )));
    }
    let name = entry
        .name()
        .map_err(|e| invalid(format!("reading zip: {e}")))?
        .into_owned();
    let data_offset = entry
        .data_start()
        .ok_or_else(|| invalid("zip entry has no data offset"))?;
    let (size, compressed_size) = (entry.size(), entry.compressed_size());
    drop(entry);

    let dir = name.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let meta_path = |file: &str| {
        if dir.is_empty() {
            format!(".meta/{file}")
        } else {
            format!("{dir}/.meta/{file}")
        }
    };
    metadata.logo = read_zip_string(&mut archive, &meta_path("logo.svg"));
    metadata.instructions = read_zip_string(&mut archive, &meta_path("instructions.markdown"));
    if let Some(bmap) = read_zip_string(&mut archive, &meta_path("image.bmap")) {
        let map =
            BlockMap::parse(&bmap).map_err(|e| invalid(format!("invalid image.bmap: {e}")))?;
        metadata.blockmapped_size = Some(map.mapped_bytes());
        metadata.block_map = Some(map);
    }
    if let Some(manifest) = read_zip_string(&mut archive, &meta_path("manifest.json")) {
        metadata.manifest = Some(
            serde_json::from_str(&manifest)
                .map_err(|_| invalid("Invalid archive manifest.json"))?,
        );
    }
    metadata.is_etch = metadata.logo.is_some()
        || metadata.instructions.is_some()
        || metadata.block_map.is_some()
        || metadata.manifest.is_some();

    Ok(TopZipEntry {
        layer: Layer::ZipEntry {
            data_offset,
            compressed_size,
            method,
        },
        name: base_name(&name),
        size,
        compressed_size,
    })
}

/// Reads a small text entry; `None` if absent or unreadable.
fn read_zip_string(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let index = archive.index_for_name(name)?;
    let entry = archive.by_index_raw(index).ok()?;
    let method = method_code(entry.compression());
    let mut out = String::new();
    // Metadata files are tiny; cap reads to avoid zip bombs.
    let limit = 16 * 1024 * 1024;
    match method {
        0 => entry.take(limit).read_to_string(&mut out).ok()?,
        8 => flate2::read::DeflateDecoder::new(entry)
            .take(limit)
            .read_to_string(&mut out)
            .ok()?,
        _ => return None,
    };
    Some(out)
}

fn method_code(method: CompressionMethod) -> u16 {
    #[allow(unreachable_patterns, deprecated)]
    match method {
        CompressionMethod::Stored => 0,
        CompressionMethod::Unsupported(code) => code,
        _ => u16::MAX,
    }
}

/// DMG (UDIF) files end with a 512-byte "koly" trailer.
fn is_dmg(file: &mut File, len: u64) -> bool {
    let mut sig = [0u8; 4];
    len >= 512
        && file.seek(SeekFrom::Start(len - 512)).is_ok()
        && file.read_exact(&mut sig).is_ok()
        && &sig == b"koly"
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
}

fn base_name(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).to_string()
}

fn strip_compression_extensions(path: &Path) -> String {
    let mut name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    while let Some((stem, ext)) = name.rsplit_once('.') {
        if stem.is_empty() || !COMPRESSION_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) {
            break;
        }
        name = stem.to_string();
    }
    name
}
