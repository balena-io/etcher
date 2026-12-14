use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which part of a flash is running. Matches etcher-sdk's progress `type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FlashPhase {
    Decompressing,
    Flashing,
    Verifying,
    Finished,
}

/// A progress snapshot. Field names follow etcher-sdk's `MultiDestinationProgress`
/// (`etcher-sdk/lib/multi-write.ts`) so the Etcher UI can be ported directly,
/// except that etcher-sdk's `type` is called `phase` here, because `type`
/// tags the enclosing [`crate::Event`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FlashProgress {
    pub phase: FlashPhase,
    /// Bytes processed in this phase (uncompressed).
    pub position: u64,
    /// Bytes read from the outermost (possibly compressed) source.
    pub root_position: u64,
    /// Current speed, bytes per second.
    pub speed: f64,
    /// Average speed since the phase started, bytes per second.
    pub average_speed: f64,
    /// Uncompressed image size, if known.
    pub size: Option<u64>,
    /// Size of the outermost compressed file, if the source is compressed.
    pub compressed_size: Option<u64>,
    /// Number of destinations still being written.
    pub active: usize,
    /// Number of destinations that have failed.
    pub failed: usize,
    /// 0-100. Falls back to the compressed position if the size is unknown.
    pub percentage: Option<f64>,
    /// Estimated seconds remaining.
    pub eta: Option<f64>,
}

/// Turns raw byte counters into [`FlashProgress`] snapshots, computing speed
/// over a short sliding window (2 seconds, as etcher-sdk's `SPEED_WINDOW`).
#[derive(Debug)]
pub struct ProgressTracker {
    phase: FlashPhase,
    size: Option<u64>,
    compressed_size: Option<u64>,
    started: Instant,
    samples: Vec<(Instant, u64)>,
}

const SPEED_WINDOW: Duration = Duration::from_secs(2);

impl ProgressTracker {
    pub fn new(phase: FlashPhase, size: Option<u64>, compressed_size: Option<u64>) -> Self {
        Self {
            phase,
            size,
            compressed_size,
            started: Instant::now(),
            samples: Vec::new(),
        }
    }

    pub fn snapshot(
        &mut self,
        position: u64,
        root_position: u64,
        active: usize,
        failed: usize,
    ) -> FlashProgress {
        let now = Instant::now();
        self.samples.push((now, position));
        self.samples
            .retain(|(t, _)| now.duration_since(*t) <= SPEED_WINDOW);
        let speed = match (self.samples.first(), self.samples.last()) {
            (Some((t0, p0)), Some((t1, p1))) if t1 > t0 => {
                (p1 - p0) as f64 / t1.duration_since(*t0).as_secs_f64()
            }
            _ => 0.0,
        };
        let elapsed = now.duration_since(self.started).as_secs_f64();
        let average_speed = if elapsed > 0.0 {
            position as f64 / elapsed
        } else {
            0.0
        };

        let percentage = match (self.size, self.compressed_size) {
            (Some(size), _) if size > 0 => Some(position as f64 / size as f64 * 100.0),
            (None, Some(csize)) if csize > 0 => Some(root_position as f64 / csize as f64 * 100.0),
            _ => None,
        }
        .map(|p| p.min(100.0));

        let eta = percentage.and_then(|p| {
            if p > 0.0 && elapsed > 0.0 {
                Some(elapsed * (100.0 - p) / p)
            } else {
                None
            }
        });

        FlashProgress {
            phase: self.phase,
            position,
            root_position,
            speed,
            average_speed,
            size: self.size,
            compressed_size: self.compressed_size,
            active,
            failed,
            percentage,
            eta,
        }
    }
}
