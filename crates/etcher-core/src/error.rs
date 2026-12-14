use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub type Result<T, E = EtcherError> = std::result::Result<T, E>;

/// Stable error codes. Front ends map these to user-facing text with
/// [`ErrorCode::user_message`]; agents can match on the serialised code.
///
/// The flashing codes mirror the ones Etcher surfaces in
/// `etcher/lib/gui/app/pages/main/Flash.tsx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// Read-back of a destination did not match the source.
    Validation,
    /// The destination disappeared mid-write (retries exhausted).
    Unplugged,
    /// Generic I/O error.
    Io,
    /// The destination is too small for the image.
    NoSpace,
    /// The source could not be opened or decoded.
    InvalidSource,
    /// The source uses a format Etcher does not support (yet).
    UnsupportedFormat,
    /// The destination was rejected by drive constraints or argument checks.
    InvalidDestination,
    /// The user or caller cancelled the operation.
    Cancelled,
    /// A precondition (such as missing confirmation) was not met.
    Precondition,
    /// The elevated helper exited unexpectedly.
    ChildDied,
    /// The feature is not available on this platform (yet).
    Unsupported,
    /// The remote host's SSH key has not been seen before; `detail` holds its
    /// fingerprint for the user to confirm.
    UnknownHostKey,
    /// The remote host's SSH key differs from the one trusted before: the
    /// connection may be intercepted. Never bypassed automatically.
    HostKeyChanged,
    /// SSH login, or the balenaCloud API token, was refused.
    AuthFailed,
    /// The remote host could not be reached or the connection dropped.
    Unreachable,
}

impl ErrorCode {
    pub fn user_message(self) -> &'static str {
        match self {
            ErrorCode::Validation => {
                "The write has been completed successfully but Etcher detected potential corruption issues when reading the image back from the drive. Please consider writing the image to a different drive."
            }
            ErrorCode::Unplugged => {
                "Looks like Etcher lost access to the drive. Did it get unplugged accidentally?"
            }
            ErrorCode::Io => {
                "Something went wrong while writing to the drive. The drive may be faulty or locked by another process."
            }
            ErrorCode::NoSpace => {
                "Not enough space on the drive. Please insert a larger one and try again."
            }
            ErrorCode::InvalidSource => "The selected image could not be read.",
            ErrorCode::UnsupportedFormat => "The selected image format is not supported.",
            ErrorCode::InvalidDestination => "The selected target cannot be used.",
            ErrorCode::Cancelled => "The operation was cancelled.",
            ErrorCode::Precondition => "A required confirmation or precondition was not met.",
            ErrorCode::Unsupported => "This is not supported on this platform yet.",
            ErrorCode::UnknownHostKey => {
                "Etcher has not connected to this host before. Check its key fingerprint before trusting it."
            }
            ErrorCode::HostKeyChanged => {
                "The host's SSH key has changed since Etcher last connected. Someone may be intercepting the connection; do not continue unless you know why it changed."
            }
            ErrorCode::AuthFailed => {
                "The login was refused. Check the user name and password, key or API token."
            }
            ErrorCode::Unreachable => "The host could not be reached.",
            ErrorCode::ChildDied => {
                "The writer process ended unexpectedly. Please try again, and contact the balena team if the problem persists."
            }
        }
    }
}

/// The error type used across Etcher crates.
#[derive(Clone, Debug, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[error("{message}")]
pub struct EtcherError {
    pub code: ErrorCode,
    pub message: String,
    /// Machine-readable extra for some codes (e.g. the host key fingerprint
    /// for `UNKNOWN_HOST_KEY`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl EtcherError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Wraps an I/O error, prefixing it with some context.
    pub fn io(context: impl std::fmt::Display, err: std::io::Error) -> Self {
        let code = match err.kind() {
            std::io::ErrorKind::StorageFull => ErrorCode::NoSpace,
            _ => ErrorCode::Io,
        };
        Self::new(code, format!("{context}: {err}"))
    }
}
