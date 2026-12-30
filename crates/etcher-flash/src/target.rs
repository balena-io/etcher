use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A destination the pipeline writes to. Block devices (with direct I/O,
/// locking and unmounting) implement this in `etcher-drives`.
pub trait Target: Send {
    /// Identifier shown to users and in events (usually the path).
    fn name(&self) -> &str;

    /// Size in bytes, if fixed (block devices). Files grow as needed.
    fn capacity(&self) -> Option<u64> {
        None
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()>;

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()>;

    /// Flushes and syncs everything written so far.
    fn finish(&mut self) -> io::Result<()>;
}

/// A regular file destination (writing an image to a file, or tests).
pub struct FileTarget {
    name: String,
    file: File,
}

impl FileTarget {
    /// Creates or truncates `path`.
    ///
    /// Goes through `etcher_core::safe_fs` rather than a plain
    /// `OpenOptions::open`: the caller already checked whether an existing
    /// `path` may be overwritten (e.g. `--yes`), but that check is a
    /// point-in-time `stat` that follows a symlink, same as this open
    /// would without the guard. Refusing to follow one here closes the
    /// gap between the two: a local user who swaps `path` for a symlink in
    /// that window gets this open failing, not an unrelated file silently
    /// truncated and overwritten.
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let file = etcher_core::safe_fs::create_truncate_no_follow(path)?;
        Ok(Self {
            name: path.display().to_string(),
            file,
        })
    }
}

impl Target for FileTarget {
    fn name(&self) -> &str {
        &self.name
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.write_all(buf)
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(buf)
    }

    fn finish(&mut self) -> io::Result<()> {
        self.file.flush()?;
        self.file.sync_all()
    }
}

/// Reads any [`Target`] sequentially from the start, as a plain [`Read`] —
/// the reverse direction of writing to one. This is what makes `clone`
/// (drive to file, or drive to drive) possible without any pipeline changes:
/// it feeds a [`Target`]'s own `read_at` into [`crate::Source::reader`], so
/// `flash_source` sees an ordinary byte stream and never knows the bytes
/// came from a drive instead of a decompressed image.
///
/// Only ever reads sector-aligned lengths in practice: `flash_source` always
/// passes `CHUNK_SIZE`-sized buffers (1 MiB, itself sector-aligned), and a
/// drive's own reported `size` is sector-aligned too, so every chunk up to
/// and including the final, possibly shorter one stays aligned. A caller
/// that fed this a small, non-aligned buffer directly could still hit the
/// same `EINVAL` a raw macOS character device gives for unaligned reads —
/// `Target::read_at` implementations align internally, but only up to
/// whatever length they're actually asked to read.
pub struct TargetReader<T> {
    target: T,
    position: u64,
    size: u64,
    /// Bytes read so far, shared with the caller the way `ImageReader`
    /// shares its `root_position`: `flash_source`'s progress reporting
    /// reads this directly, it isn't advanced by `flash_source` itself.
    root_position: Arc<AtomicU64>,
}

impl<T: Target> TargetReader<T> {
    pub fn new(target: T, size: u64, root_position: Arc<AtomicU64>) -> Self {
        Self {
            target,
            position: 0,
            size,
            root_position,
        }
    }
}

impl<T: Target> Read for TargetReader<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.size.saturating_sub(self.position);
        if remaining == 0 {
            return Ok(0);
        }
        let want = (buf.len() as u64).min(remaining) as usize;
        self.target.read_at(self.position, &mut buf[..want])?;
        self.position += want as u64;
        self.root_position.store(self.position, Ordering::Relaxed);
        Ok(want)
    }
}

#[cfg(test)]
mod target_reader_tests {
    use super::*;

    #[test]
    fn reads_a_target_sequentially_and_tracks_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drive");
        // Not a multiple of any typical chunk size, to exercise a short final read.
        let data: Vec<u8> = (0..(3 * 1024 * 1024 + 777))
            .map(|i| (i % 256) as u8)
            .collect();
        let mut target = FileTarget::create(&path).unwrap();
        target.write_at(0, &data).unwrap();

        let root_position = Arc::new(AtomicU64::new(0));
        let mut reader = TargetReader::new(target, data.len() as u64, root_position.clone());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out, data);
        assert_eq!(root_position.load(Ordering::Relaxed), data.len() as u64);

        // Past the end, it behaves like a finished stream, not an error.
        let mut extra = [0u8; 8];
        assert_eq!(reader.read(&mut extra).unwrap(), 0);
    }

    #[test]
    fn stops_at_size_even_if_the_target_holds_more() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("drive");
        // `FileTarget::create` truncates, so populate it afterwards.
        let mut target = FileTarget::create(&path).unwrap();
        target.write_at(0, &[7u8; 4096]).unwrap();
        let root_position = Arc::new(AtomicU64::new(0));
        // Reports a smaller size than the backing file actually has.
        let mut reader = TargetReader::new(target, 100, root_position);
        let mut out = Vec::new();
        reader.read_to_end(&mut out).unwrap();
        assert_eq!(out.len(), 100);
    }
}
