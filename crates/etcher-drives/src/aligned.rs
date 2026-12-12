//! Page-aligned buffers for unbuffered I/O. `O_DIRECT` (Linux), raw
//! `/dev/rdiskN` devices (macOS) and `FILE_FLAG_NO_BUFFERING` (Windows) all
//! need the buffer address, offset and length aligned to the block size.

use std::alloc::{Layout, alloc_zeroed, dealloc};

/// Alignment that satisfies every block size we meet (512 and 4096).
pub(crate) const ALIGN: usize = 4096;

pub(crate) struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
}

// SAFETY: the buffer is uniquely owned heap memory.
unsafe impl Send for AlignedBuf {}

impl AlignedBuf {
    pub(crate) fn new(len: usize) -> Self {
        let len = len.max(ALIGN);
        let layout = Layout::from_size_align(len, ALIGN).expect("valid layout");
        // SAFETY: non-zero size, valid alignment.
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        Self { ptr, len }
    }

    /// Grows (and zeroes) the buffer if it is smaller than `len`.
    pub(crate) fn ensure(&mut self, len: usize) {
        if len > self.len {
            *self = Self::new(len.next_multiple_of(ALIGN));
        }
    }

    pub(crate) fn as_mut_slice(&mut self, len: usize) -> &mut [u8] {
        assert!(len <= self.len);
        // SAFETY: `ptr` is valid for `self.len` bytes and uniquely borrowed.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, len) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this exact layout.
        unsafe { dealloc(self.ptr, Layout::from_size_align_unchecked(self.len, ALIGN)) };
    }
}

/// Rounds `n` up to a whole number of `block` bytes.
pub(crate) fn round_up(n: usize, block: usize) -> usize {
    n.next_multiple_of(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_and_zeroed() {
        let mut buf = AlignedBuf::new(100);
        let slice = buf.as_mut_slice(ALIGN);
        assert_eq!(slice.as_ptr() as usize % ALIGN, 0);
        assert!(slice.iter().all(|b| *b == 0));
        buf.ensure(3 * ALIGN + 1);
        assert_eq!(buf.as_mut_slice(4 * ALIGN).len(), 4 * ALIGN);
        assert_eq!(round_up(513, 512), 1024);
        assert_eq!(round_up(512, 512), 512);
    }
}
