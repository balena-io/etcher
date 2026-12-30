use std::io::{self, Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) type BoxRead = Box<dyn Read + Send>;

/// Reads up to `n` bytes from `reader` without losing them: returns the bytes
/// and a reader that yields them again followed by the rest of the stream.
pub(crate) fn peek(mut reader: BoxRead, n: usize) -> io::Result<(Vec<u8>, BoxRead)> {
    let mut buf = Vec::with_capacity(n);
    (&mut reader).take(n as u64).read_to_end(&mut buf)?;
    let head = buf.clone();
    Ok((head, Box::new(Cursor::new(buf).chain(reader))))
}

/// Counts bytes read from the outermost source, for progress on compressed images.
pub(crate) struct CountingReader<R> {
    inner: R,
    count: Arc<AtomicU64>,
}

impl<R> CountingReader<R> {
    pub(crate) fn new(inner: R, count: Arc<AtomicU64>) -> Self {
        Self { inner, count }
    }
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// Discards up to `cap` bytes from `reader` (reading past `cap` only far
/// enough to tell there was more), returning how many there actually were.
/// For skipping over data this process doesn't otherwise want — a
/// non-matching zip entry, a partition table's declared gap — but reads
/// out of a decompressor anyway to get past it: without a cap, a crafted
/// small compressed input that decompresses to an enormous (or, for a
/// streamed entry with no declared size, effectively unbounded) output
/// makes this process spend unbounded CPU time and I/O discarding it, a
/// decompression-bomb denial of service against the one open/flash
/// attempt reading it.
pub(crate) fn copy_capped(reader: &mut impl Read, cap: u64) -> io::Result<u64> {
    let copied = io::copy(&mut reader.take(cap + 1), &mut io::sink())?;
    if copied > cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "decompressed more data than expected while skipping past it",
        ));
    }
    Ok(copied)
}

/// Reads until `buf` is full or EOF; returns the number of bytes read.
pub(crate) fn read_full(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}
