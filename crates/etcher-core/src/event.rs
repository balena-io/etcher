use std::io::Write;
use std::sync::Mutex;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{EtcherError, FlashProgress, Stage};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// Every event Etcher emits. Serialised as one JSON object per line, tagged
/// by `type`. This is the contract shared by `etcher --json`, the elevated
/// helper IPC and remote status replies; `etcher schema` prints its schema.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Log {
        level: LogLevel,
        message: String,
    },
    Progress(FlashProgress),
    StageChanged(Stage),
    /// One destination failed; the others carry on.
    DestinationFailed {
        destination: String,
        error: EtcherError,
    },
    /// The operation finished. `failed` lists destinations that did not complete.
    Done {
        bytes_written: u64,
        successful: Vec<String>,
        failed: Vec<String>,
    },
    /// The whole operation failed.
    Failed {
        error: EtcherError,
    },
}

/// Receives events. Implementations must be cheap and must not block for long,
/// because the flash pipeline calls them from its reader thread.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: Event);
}

impl<F: Fn(Event) + Send + Sync> EventSink for F {
    fn emit(&self, event: Event) {
        self(event)
    }
}

/// Discards all events.
pub struct NullSink;

impl EventSink for NullSink {
    fn emit(&self, _event: Event) {}
}

/// Writes events as newline-delimited JSON.
pub struct NdjsonSink<W: Write + Send>(Mutex<W>);

impl<W: Write + Send> NdjsonSink<W> {
    pub fn new(writer: W) -> Self {
        Self(Mutex::new(writer))
    }
}

impl<W: Write + Send> EventSink for NdjsonSink<W> {
    fn emit(&self, event: Event) {
        let mut writer = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // A broken stdout should not abort a flash, so write errors are ignored.
        if serde_json::to_writer(&mut *writer, &event).is_ok() {
            let _ = writer.write_all(b"\n");
            let _ = writer.flush();
        }
    }
}
