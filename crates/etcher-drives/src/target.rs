//! Writing to a whole drive, the equivalent of etcher-sdk's `BlockDevice`
//! destination and `BlockWriteStream` (`etcher-sdk/lib/source-destination/block-device.ts`).

use std::fs::File;
use std::io;

use etcher_flash::Target;

use crate::Drive;
use crate::aligned::{ALIGN, AlignedBuf, round_up};

/// An open drive. Writes and reads bypass the OS cache, so progress is real
/// and verification reads what is actually on the device.
pub struct BlockDevice {
    name: String,
    file: File,
    capacity: u64,
    block: usize,
    buf: AlignedBuf,
    /// Windows mounts new partitions as soon as it sees a partition table,
    /// which then blocks later writes. Like etcher-sdk, hold the first chunk
    /// back and write it last.
    deferred_first: Option<Vec<u8>>,
}

impl BlockDevice {
    pub(crate) fn new(drive: &Drive, file: File) -> Self {
        Self {
            name: drive.device.clone(),
            file,
            capacity: drive.size,
            block: (drive.block_size as usize).clamp(512, ALIGN),
            buf: AlignedBuf::new(etcher_core::CHUNK_SIZE + ALIGN),
            deferred_first: None,
        }
    }

    fn write_aligned(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        // The final chunk of an image may not be a whole number of blocks;
        // pad it with zeros (the bytes after the image are unspecified anyway).
        let len = round_up(data.len(), self.block);
        self.buf.ensure(len);
        let buf = self.buf.as_mut_slice(len);
        buf[..data.len()].copy_from_slice(data);
        buf[data.len()..].fill(0);
        write_all_at(&self.file, buf, offset)
    }
}

impl Target for BlockDevice {
    fn name(&self) -> &str {
        &self.name
    }

    fn capacity(&self) -> Option<u64> {
        Some(self.capacity)
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        if cfg!(windows) && offset == 0 && self.deferred_first.is_none() {
            self.deferred_first = Some(buf.to_vec());
            return Ok(());
        }
        self.write_aligned(offset, buf)
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        let len = round_up(buf.len(), self.block);
        self.buf.ensure(len);
        let aligned = self.buf.as_mut_slice(len);
        read_exact_at(&self.file, aligned, offset)?;
        buf.copy_from_slice(&aligned[..buf.len()]);
        Ok(())
    }

    fn finish(&mut self) -> io::Result<()> {
        if let Some(first) = self.deferred_first.take() {
            self.write_aligned(0, &first)?;
        }
        sync_device(&self.file)
    }
}

/// std's `sync_all` uses `F_FULLFSYNC` on macOS, which raw disk devices
/// reject with ENOTTY. Writes to `/dev/rdiskN` already skip the OS cache, so
/// what's left is the drive's own write cache: flush it with
/// `DKIOCSYNCHRONIZE` from `<sys/disk.h>`.
#[cfg(target_os = "macos")]
fn sync_device(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::FileTypeExt;

    // Tests stand a regular file in for the device.
    let kind = file.metadata()?.file_type();
    if !kind.is_char_device() && !kind.is_block_device() {
        return file.sync_all();
    }

    /// `dk_synchronize_t`. All zeros flushes the whole disk.
    #[repr(C)]
    #[derive(Default)]
    struct DkSynchronize {
        offset: u64,
        length: u64,
        options: u32,
        reserved: [u8; 4],
    }
    /// `_IOW('d', 22, dk_synchronize_t)`.
    const DKIOCSYNCHRONIZE: libc::c_ulong = 0x8018_6416;

    let mut request = DkSynchronize::default();
    // SAFETY: valid descriptor; the argument is a dk_synchronize_t.
    if unsafe { libc::ioctl(file.as_raw_fd(), DKIOCSYNCHRONIZE, &mut request) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    match err.raw_os_error() {
        // A reader that can't flush its cache: a plain fsync is the most
        // that can be done.
        Some(libc::ENOTTY | libc::ENOTSUP | libc::EINVAL) => {
            tracing::debug!(%err, "DKIOCSYNCHRONIZE unsupported; using fsync");
            // SAFETY: valid descriptor.
            if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }
        _ => Err(err),
    }
}

#[cfg(not(target_os = "macos"))]
fn sync_device(file: &File) -> io::Result<()> {
    file.sync_all()
}

#[cfg(unix)]
fn write_all_at(file: &File, buf: &[u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, offset)
}

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn write_all_at(file: &File, mut buf: &[u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_write(buf, offset)?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        offset += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_read(buf, offset)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf = &mut buf[n..];
        offset += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A regular file stands in for a device: alignment and padding still apply.
    #[test]
    fn pads_partial_blocks_and_reads_back() {
        let file = tempfile::tempfile().unwrap();
        let drive = Drive {
            device: "test".into(),
            raw: "test".into(),
            description: String::new(),
            size: 1 << 20,
            block_size: 512,
            bus_type: None,
            mountpoints: vec![],
            is_system: false,
            is_read_only: false,
            is_removable: true,
            is_usb: true,
            is_card: false,
            is_virtual: false,
            usb_port: None,
        };
        let mut dev = BlockDevice::new(&drive, file);
        dev.write_at(0, &[1u8; 1000]).unwrap();
        dev.write_at(4096, &[2u8; 10]).unwrap();
        dev.finish().unwrap();
        let mut back = [0u8; 1000];
        dev.read_at(0, &mut back).unwrap();
        assert!(back.iter().all(|b| *b == 1));
        let mut tail = [9u8; 30];
        dev.read_at(4096, &mut tail).unwrap();
        assert_eq!(&tail[..10], &[2u8; 10]);
        assert!(tail[10..].iter().all(|b| *b == 0), "padding is zeros");
    }
}
