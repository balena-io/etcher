//! Retries for transient I/O errors, ported from etcher-sdk `lib/errors.ts`
//! (`isTransientError`, `RETRY_BASE_TIMEOUT`): up to 5 retries with linear
//! backoff from 100 ms. Exhausted transient errors become `UNPLUGGED`.

use std::io;
use std::time::Duration;

use etcher_core::{ErrorCode, EtcherError};

pub(crate) const DEFAULT_RETRIES: u32 = 5;
const BASE_DELAY: Duration = Duration::from_millis(100);

pub(crate) struct RetryError {
    error: io::Error,
    transient: bool,
}

impl RetryError {
    pub(crate) fn into_etcher(self, context: &str) -> EtcherError {
        if self.transient {
            EtcherError::new(ErrorCode::Unplugged, format!("{context}: {}", self.error))
        } else {
            EtcherError::io(context, self.error)
        }
    }
}

pub(crate) fn with_retries<T>(
    retries: u32,
    mut op: impl FnMut() -> io::Result<T>,
) -> Result<T, RetryError> {
    let mut attempt = 0;
    loop {
        match op() {
            Ok(v) => return Ok(v),
            Err(error) => {
                let transient = is_transient(&error);
                if !transient || attempt >= retries {
                    return Err(RetryError { error, transient });
                }
                attempt += 1;
                tracing::debug!(%error, attempt, "transient I/O error, retrying");
                std::thread::sleep(BASE_DELAY * attempt);
            }
        }
    }
}

/// Errors that tend to clear up when a drive is momentarily busy or re-enumerating.
fn is_transient(error: &io::Error) -> bool {
    let Some(code) = error.raw_os_error() else {
        return false;
    };
    #[cfg(target_os = "linux")]
    let transient = [5 /* EIO */, 16 /* EBUSY */];
    #[cfg(target_os = "macos")]
    let transient = [6 /* ENXIO */, 16 /* EBUSY */];
    #[cfg(windows)]
    let transient = [
        2,    // ERROR_FILE_NOT_FOUND (node: ENOENT)
        21,   // ERROR_NOT_READY
        170,  // ERROR_BUSY
        433,  // ERROR_DEV_NOT_EXIST (node: UNKNOWN, also retried by etcher-sdk)
        1167, // ERROR_DEVICE_NOT_CONNECTED
    ];
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    let transient: [i32; 0] = [];
    transient.contains(&code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_transient_then_succeeds() {
        let mut calls = 0;
        let result = with_retries(5, || {
            calls += 1;
            if calls < 3 {
                Err(io::Error::from_raw_os_error(16)) // EBUSY on Linux and macOS
            } else {
                Ok(calls)
            }
        });
        if cfg!(any(target_os = "linux", target_os = "macos")) {
            assert_eq!(result.ok(), Some(3));
        }
    }

    #[test]
    fn non_transient_fails_immediately() {
        let mut calls = 0;
        let result: Result<(), _> = with_retries(5, || {
            calls += 1;
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "nope"))
        });
        assert!(result.is_err());
        assert_eq!(calls, 1);
    }
}
