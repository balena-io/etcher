use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// State of one step in a multi-stage job (migration, remote launch).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StageState {
    Pending,
    Active,
    Done,
    Failed,
    /// No acknowledgement within the stall timeout; the caller is retrying.
    Stalled,
    /// The link is expected to drop during this stage (e.g. takeover pivot,
    /// Windows reboot), so a disconnect must not be shown as a failure.
    ExpectedDisconnect,
}

/// One step of a job as shown on the operator's stage timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Stage {
    pub id: String,
    pub title: String,
    pub state: StageState,
    pub bytes_done: Option<u64>,
    pub bytes_total: Option<u64>,
    /// Bytes per second.
    pub rate: Option<f64>,
    /// Seconds remaining.
    pub eta: Option<f64>,
    /// Unix timestamp (milliseconds) of the last acknowledgement from the target.
    pub last_heartbeat_ms: Option<u64>,
}

impl Stage {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            state: StageState::Pending,
            bytes_done: None,
            bytes_total: None,
            rate: None,
            eta: None,
            last_heartbeat_ms: None,
        }
    }
}
