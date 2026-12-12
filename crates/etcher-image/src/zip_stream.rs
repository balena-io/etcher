//! Streaming zip reader for archives nested inside other compression
//! (e.g. `image.img.zip.gz`), where the central directory can't be reached.
//! Like etcher-sdk's `StreamZipSource`, it picks the first matching entry.

use std::io::{self, BufRead, BufReader, Read};

use flate2::bufread::DeflateDecoder;

use crate::format::is_image_name;
use crate::peek::BoxRead;

const LOCAL_HEADER_SIG: u32 = 0x0403_4b50;
const DATA_DESCRIPTOR_SIG: u32 = 0x0807_4b50;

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
            io::copy(&mut DeflateDecoder::new(&mut r), &mut io::sink())?;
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
