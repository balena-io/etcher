//! Reads the uncompressed size of an `.xz` file from its index, without
//! decompressing it (what lzma-native's `parseFileIndex` does for etcher-sdk).
//! See the format spec: https://tukaani.org/xz/xz-file-format.txt

use std::io::{self, Read, Seek, SeekFrom};

const FOOTER_LEN: u64 = 12;
const HEADER_LEN: u64 = 12;

/// Sums the uncompressed sizes of every block in every stream.
pub(crate) fn uncompressed_size<R: Read + Seek>(reader: &mut R, len: u64) -> io::Result<u64> {
    let mut end = len;
    let mut total = 0u64;
    while end > 0 {
        // Skip stream padding (multiples of four zero bytes).
        let mut word = [0u8; 4];
        loop {
            if end < 4 {
                return Err(invalid("truncated xz file"));
            }
            reader.seek(SeekFrom::Start(end - 4))?;
            reader.read_exact(&mut word)?;
            if word == [0; 4] {
                end -= 4;
            } else {
                break;
            }
        }
        if end < HEADER_LEN + FOOTER_LEN {
            return Err(invalid("truncated xz file"));
        }
        let mut footer = [0u8; FOOTER_LEN as usize];
        reader.seek(SeekFrom::Start(end - FOOTER_LEN))?;
        reader.read_exact(&mut footer)?;
        if &footer[10..12] != b"YZ" {
            return Err(invalid("missing xz stream footer"));
        }
        let backward = (u32::from_le_bytes(footer[4..8].try_into().unwrap()) as u64 + 1) * 4;
        let index_start = end
            .checked_sub(FOOTER_LEN + backward)
            .ok_or_else(|| invalid("bad xz backward size"))?;
        let mut index = vec![0u8; backward as usize];
        reader.seek(SeekFrom::Start(index_start))?;
        reader.read_exact(&mut index)?;

        let (uncompressed, blocks_len) = parse_index(&index)?;
        total += uncompressed;
        end = index_start
            .checked_sub(blocks_len + HEADER_LEN)
            .ok_or_else(|| invalid("bad xz index"))?;
    }
    Ok(total)
}

/// Returns (sum of uncompressed sizes, total padded size of the blocks).
fn parse_index(index: &[u8]) -> io::Result<(u64, u64)> {
    if index.first() != Some(&0) {
        return Err(invalid("bad xz index indicator"));
    }
    let mut pos = 1;
    let records = varint(index, &mut pos)?;
    let (mut uncompressed, mut blocks) = (0u64, 0u64);
    for _ in 0..records {
        let unpadded = varint(index, &mut pos)?;
        uncompressed += varint(index, &mut pos)?;
        blocks += unpadded.div_ceil(4) * 4;
    }
    Ok((uncompressed, blocks))
}

fn varint(buf: &[u8], pos: &mut usize) -> io::Result<u64> {
    let mut value = 0u64;
    for shift in (0..63).step_by(7) {
        let byte = *buf.get(*pos).ok_or_else(|| invalid("truncated xz index"))?;
        *pos += 1;
        value |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(invalid("xz varint too long"))
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
