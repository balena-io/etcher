//! Getting an already-open fd for one device path from `/usr/libexec/authopen`,
//! so the process asking for it never needs to be root itself (the privilege
//! direction in `docs/architecture.md`, 2026-11-30).
//!
//! `authopen` is itself setuid root, but its job is narrow: check (or ask
//! for) authorization for a `sys.openfile.*` right scoped to *one fully
//! qualified path*, open that path itself, and hand the fd back — not run
//! anything else as root. With `-stdoutpipe` the fd comes back over a Unix
//! socket as an `SCM_RIGHTS` ancillary message (`recvmsg(2)`), which is a
//! real capability handoff: holding it lets us read/write that one file,
//! nothing else. `authopen` tries a direct, unprivileged open first and
//! only falls back to an Authorization Services prompt if that fails, so a
//! path the caller could already open (used by this module's tests) never
//! prompts.
//!
//! Used by [`crate::macos::open_device`] instead of a plain `open(2)`:
//! confirmed 2026-11-30 against a real raw disk that this clears the TCC
//! EPERM that blocked `sudo etcher flash`, not just the `sudo` prompt, so
//! Etcher no longer needs to run elevated at all to flash on macOS.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use etcher_core::{ErrorCode, EtcherError, Result};

/// Asks `authopen` to open `path` and hands back the resulting fd as a
/// [`File`]. `write` requests `O_RDWR` (never `-w`, which truncates — wrong
/// for a device that already holds a partition table).
pub(crate) fn open(path: &str, write: bool) -> Result<File> {
    let (ours, theirs) =
        UnixStream::pair().map_err(|e| EtcherError::io("creating a socket for authopen", e))?;

    // authopen(1): `-o flags` takes raw open(2) flags, numeric.
    let mode = if write { libc::O_RDWR } else { libc::O_RDONLY };

    let mut child = Command::new("/usr/libexec/authopen")
        .arg("-stdoutpipe")
        .arg("-o")
        .arg(mode.to_string())
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::from(OwnedFd::from(theirs)))
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| EtcherError::io("starting authopen", e))?;

    let received = recv_fd(&ours);
    let status = child
        .wait()
        .map_err(|e| EtcherError::io("waiting for authopen", e))?;

    match received {
        Ok(fd) if status.success() => {
            // SAFETY: `fd` is a fresh, valid, owned descriptor read from the
            // SCM_RIGHTS message below; nothing else holds or closes it.
            Ok(unsafe { File::from_raw_fd(fd) })
        }
        Ok(fd) => {
            // authopen sent an fd but still reported failure: don't trust it.
            // SAFETY: `fd` was just received and nothing else owns it yet.
            unsafe {
                libc::close(fd);
            }
            Err(authopen_failed(&mut child, status))
        }
        Err(e) if status.success() => Err(EtcherError::io(
            "reading the file descriptor back from authopen",
            e,
        )),
        Err(_) => Err(authopen_failed(&mut child, status)),
    }
}

/// Builds an error from authopen's exit status and stderr. A denied or
/// cancelled authorization prompt is [`ErrorCode::Cancelled`]; anything else
/// (missing right, no such file, authopen itself missing) is an I/O error.
fn authopen_failed(
    child: &mut std::process::Child,
    status: std::process::ExitStatus,
) -> EtcherError {
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        use std::io::Read;
        let _ = pipe.read_to_string(&mut stderr);
    }
    let stderr = stderr.trim();
    let message = if stderr.is_empty() {
        format!("authopen exited with {status}")
    } else {
        format!("authopen: {stderr}")
    };
    let denied = stderr.to_ascii_lowercase().contains("authorization")
        || stderr.to_ascii_lowercase().contains("denied");
    if denied {
        EtcherError::new(ErrorCode::Cancelled, message)
    } else {
        EtcherError::new(ErrorCode::Io, message)
    }
}

/// Reads one file descriptor back over `sock` as an `SCM_RIGHTS` ancillary
/// message, alongside the one data byte authopen sends with it.
fn recv_fd(sock: &UnixStream) -> io::Result<RawFd> {
    let mut data = [0u8; 1];
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr() as *mut c_void,
        iov_len: data.len(),
    };

    // SAFETY: a plain size computation, no pointers involved.
    let cmsg_space = unsafe { libc::CMSG_SPACE(size_of::<RawFd>() as u32) } as usize;
    let mut cmsg_buf = vec![0u8; cmsg_space];

    // SAFETY: a zeroed msghdr is a valid starting point; every field used
    // below is set before the call.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cmsg_buf.as_mut_ptr() as *mut c_void;
    msg.msg_controllen = cmsg_buf.len() as _;

    // SAFETY: `msg` is fully initialised above and `sock` is a valid,
    // connected socket we own.
    let n = unsafe { libc::recvmsg(sock.as_raw_fd(), &mut msg, 0) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    if n == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "authopen closed the connection without sending a descriptor",
        ));
    }

    // SAFETY: `msg` was populated by the successful recvmsg call above.
    let cmsg = unsafe { libc::CMSG_FIRSTHDR(&msg) };
    if cmsg.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "authopen sent no file descriptor",
        ));
    }
    // SAFETY: `cmsg` is non-null, pointing at a header `recvmsg` filled in.
    let (level, kind) = unsafe { ((*cmsg).cmsg_level, (*cmsg).cmsg_type) };
    if level != libc::SOL_SOCKET || kind != libc::SCM_RIGHTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "authopen sent an unexpected control message",
        ));
    }
    // SAFETY: `cmsg_type` is `SCM_RIGHTS`, so its data is one `RawFd`;
    // `read_unaligned` covers `CMSG_DATA` not promising `RawFd` alignment.
    let fd = unsafe { libc::CMSG_DATA(cmsg).cast::<RawFd>().read_unaligned() };
    Ok(fd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A path this process can already open directly: authopen's own
    /// pre-check succeeds, so no Authorization Services prompt appears,
    /// which is what makes this runnable unattended.
    #[test]
    fn round_trips_a_readable_writable_file() {
        if !std::path::Path::new("/usr/libexec/authopen").exists() {
            eprintln!("skipping: no authopen on this machine");
            return;
        }
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"hello from etcher").unwrap();
        tmp.flush().unwrap();

        let mut file = open(tmp.path().to_str().unwrap(), true).unwrap();
        let mut buf = String::new();
        file.read_to_string(&mut buf).unwrap();
        assert_eq!(buf, "hello from etcher");

        file.write_all(b" appended").unwrap();
    }

    #[test]
    fn missing_path_is_an_error() {
        if !std::path::Path::new("/usr/libexec/authopen").exists() {
            eprintln!("skipping: no authopen on this machine");
            return;
        }
        let err = open("/no/such/path/etcher-authopen-test", true).unwrap_err();
        assert_eq!(err.code, ErrorCode::Io);
    }
}
