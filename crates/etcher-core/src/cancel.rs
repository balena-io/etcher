use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{ErrorCode, EtcherError};

/// Cheap, cloneable cancellation flag shared between threads.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// Returns an `ECANCELLED` error if cancellation was requested.
    pub fn check(&self) -> crate::Result<()> {
        if self.is_cancelled() {
            Err(EtcherError::new(
                ErrorCode::Cancelled,
                "operation cancelled",
            ))
        } else {
            Ok(())
        }
    }
}
