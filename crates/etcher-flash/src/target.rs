use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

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
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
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
