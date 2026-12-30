//! Types shared by every Etcher front end (terminal UI, CLI, elevated helper, remote
//! status). Everything here serialises to the NDJSON protocol described in
//! the project plan, so keep it free of OS-specific dependencies.
//! [`ipc`] is the authenticated channel between the terminal UI and the elevated helper.

mod cancel;
mod error;
mod event;
pub mod ipc;
mod progress;
pub mod safe_fs;
mod stage;

pub use cancel::CancelToken;
pub use error::{ErrorCode, EtcherError, Result};
pub use event::{Event, EventSink, LogLevel, NdjsonSink, NullSink};
pub use progress::{FlashPhase, FlashProgress, ProgressTracker};
pub use stage::{Stage, StageState};

/// Chunk size used for reading and writing images (1 MiB, as in etcher-sdk).
pub const CHUNK_SIZE: usize = 1024 * 1024;

/// How often progress events are emitted (4 times per second, as in etcher-sdk).
pub const PROGRESS_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
