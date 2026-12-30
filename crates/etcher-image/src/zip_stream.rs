//! Streaming zip reader for archives nested inside other compression
//! (e.g. `image.img.zip.gz`), where the central directory can't be reached.
//! Like etcher-sdk's `StreamZipSource`, it picks the first matching entry.

use std::io::{self, BufRead, BufReader, Read};

use flate2::bufread::DeflateDecoder;

use crate::format::is_image_name;
use crate::peek::{BoxRead, copy_capped};

const LOCAL_HEADER_SIG: u32 = 0x0403_4b50;
const DATA_DESCRIPTOR_SIG: u32 = 0x0807_4b50;
/// How much decompressed output a single skipped (non-matching) streamed
/// entry may produce before [`find_entry`] gives up on the whole archive —
/// generous for a legitimate "other file in this zip" entry, which is
/// never the multi-gigabyte disk image this format wraps (that one always
/// matches and is read through the regular, size-bounded path instead).
const MAX_SKIPPED_ENTRY_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) struct StreamEntry {
    pub name: String,
    pub size: Option<u64>,
    pub reader: BoxRead,
}

/// Advances through local file headers until an entry matching `wanted`
/// (or, if `None`, any disk image) is found.
pub(crate) fn find_entry(inner: BoxRead, wanted: Option<&str>) -> io::Result<Option<StreamEntry>> {
    let mut r = BufReader::with_capacity(1 << 16, inner);
    loop {
        let mut hdr = [0u8; 30];
        if r.read_exact(&mut hdr).is_err() || u32_at(&hdr, 0) != LOCAL_HEADER_SIG {
            // Reached the central directory (or garbage): no match.
            return Ok(None);
        }
        let flags = u16_at(&hdr, 6);
        let method = u16_at(&hdr, 8);
        let mut csize = u32_at(&hdr, 18) as u64;
        let mut usize_ = u32_at(&hdr, 22) as u64;
        let name_len = u16_at(&hdr, 26) as usize;
        let extra_len = u16_at(&hdr, 28) as usize;
        let mut name = vec![0u8; name_len];
        r.read_exact(&mut name)?;
        let name = String::from_utf8_lossy(&name).into_owned();
        let mut extra = vec![0u8; extra_len];
        r.read_exact(&mut extra)?;
        apply_zip64_extra(&extra, &mut usize_, &mut csize);
        let has_descriptor = flags & 0x08 != 0;
        let sizes_known = !has_descriptor || csize != 0;

        let matches = match wanted {
            Some(w) => name == w,
            None => is_image_name(&name),
        };
        if matches {
            if method != 0 && method != 8 {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("unsupported compression method: {method}"),
                ));
            }
            let size = sizes_known.then_some(usize_);
            let reader: BoxRead = match (method, sizes_known) {
                (8, true) => Box::new(DeflateDecoder::new(r.take(csize))),
                (8, false) => Box::new(DeflateDecoder::new(r)),
                (_, true) => Box::new(r.take(csize)),
                (_, false) => {
                    return Err(io::Error::new(
                        io::ErrorKind::Unsupported,
                        "stored zip entry without a known size cannot be streamed",
                    ));
                }
            };
            return Ok(Some(StreamEntry { name, size, reader }));
        }

        // Skip this entry's data.
        if sizes_known {
            io::copy(&mut (&mut r).take(csize), &mut io::sink())?;
        } else if method == 8 {
            // Deflate is self-terminating; the bufread decoder only consumes what it uses.
            // Capped: an unknown-size entry has no `csize` to bound this by,
            // so without a cap a crafted small input that decompresses to
            // an enormous output would make this spend unbounded CPU/I-O
            // discarding it while just looking for a different entry.
            copy_capped(&mut DeflateDecoder::new(&mut r), MAX_SKIPPED_ENTRY_BYTES)?;
        } else {
            return Ok(None);
        }
        if has_descriptor {
            skip_data_descriptor(&mut r)?;
        }
    }
}

fn skip_data_descriptor<R: BufRead>(r: &mut R) -> io::Result<()> {
    // Optional signature, then crc32 + sizes. Assume 32-bit sizes; zip64
    // descriptors in streamed archives are rare enough to not handle here.
    let buf = r.fill_buf()?;
    let skip = if buf.len() >= 4 && u32_at(buf, 0) == DATA_DESCRIPTOR_SIG {
        16
    } else {
        12
    };
    io::copy(&mut r.take(skip), &mut io::sink())?;
    Ok(())
}

fn apply_zip64_extra(extra: &[u8], usize_: &mut u64, csize: &mut u64) {
    let mut pos = 0;
    while pos + 4 <= extra.len() {
        let id = u16_at(extra, pos);
        let len = u16_at(extra, pos + 2) as usize;
        let data = &extra[(pos + 4).min(extra.len())..(pos + 4 + len).min(extra.len())];
        if id == 0x0001 {
            let mut off = 0;
            if *usize_ == 0xffff_ffff && data.len() >= off + 8 {
                *usize_ = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());
                off += 8;
            }
            if *csize == 0xffff_ffff && data.len() >= off + 8 {
                *csize = u64::from_le_bytes(data[off..off + 8].try_into().unwrap());
            }
        }
        pos += 4 + len;
    }
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::DeflateEncoder;
    use std::io::Write as _;

    /// A streamed (unknown-size, data-descriptor-flagged) local file entry
    /// whose name never matches, wrapping a raw Deflate stream of `plain`
    /// (decompresses with no header/trailer, exactly what `DeflateDecoder`
    /// expects here).
    fn streamed_entry(name: &str, plain: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(plain).unwrap();
        let compressed = encoder.finish().unwrap();

        let mut buf = Vec::new();
        buf.extend_from_slice(&LOCAL_HEADER_SIG.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
        buf.extend_from_slice(&0x08u16.to_le_bytes()); // flags: data descriptor
        buf.extend_from_slice(&8u16.to_le_bytes()); // method: deflate
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
        buf.extend_from_slice(&0u32.to_le_bytes()); // crc32 (deferred)
        buf.extend_from_slice(&0u32.to_le_bytes()); // compressed size (deferred)
        buf.extend_from_slice(&0u32.to_le_bytes()); // uncompressed size (deferred)
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes()); // extra field length
        buf.extend_from_slice(name.as_bytes());
        buf.extend_from_slice(&compressed);
        // The data descriptor the flags above promise: crc32 + sizes, no
        // optional signature, so `skip_data_descriptor` consumes exactly
        // these 12 bytes rather than eating into whatever follows.
        buf.extend_from_slice(&[0u8; 12]);
        buf
    }

    #[test]
    fn a_decompression_bomb_skipped_while_searching_is_capped() {
        // Highly compressible, and bigger than MAX_SKIPPED_ENTRY_BYTES: a
        // small crafted input that would otherwise make this decompress
        // (and discard) far more than that looking for a different entry.
        let plain = vec![0u8; (MAX_SKIPPED_ENTRY_BYTES + (1 << 20)) as usize];
        let entry = streamed_entry("not-the-one.bin", &plain);
        let reader: BoxRead = Box::new(io::Cursor::new(entry));

        let err = find_entry(reader, Some("wanted.img")).err().unwrap();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_small_streamed_entry_is_still_skipped_normally() {
        let plain = vec![b'x'; 1024];
        let mut archive = streamed_entry("skip-me.bin", &plain);
        archive.extend_from_slice(&streamed_entry("wanted.img", b"disk image bytes"));
        let reader: BoxRead = Box::new(io::Cursor::new(archive));

        let found = find_entry(reader, Some("wanted.img")).unwrap().unwrap();
        assert_eq!(found.name, "wanted.img");
    }
}
