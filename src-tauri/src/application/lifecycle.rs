use crate::error::{AppError, AppResult, ErrorCode};
use std::{future::Future, time::Duration};
use tokio::runtime::Handle;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

/// Owns every background task, so shutdown can cancel them and wait for their cleanup.
#[derive(Clone)]
pub struct Lifecycle {
    runtime: Handle,
    tracker: TaskTracker,
    stop: CancellationToken,
}

impl Lifecycle {
    /// Must be called inside a Tokio runtime.
    pub fn new() -> Self {
        Self {
            runtime: Handle::current(),
            tracker: TaskTracker::new(),
            stop: CancellationToken::new(),
        }
    }

    pub fn ensure_running(&self) -> AppResult<()> {
        if self.stop.is_cancelled() {
            return Err(AppError::new(
                ErrorCode::ShuttingDown,
                "Nex Remote is closing.",
            ));
        }
        Ok(())
    }

    /// A token cancelled when the app shuts down.
    pub fn child_token(&self) -> CancellationToken {
        self.stop.child_token()
    }

    pub fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        self.tracker.spawn_on(task, &self.runtime);
    }

    /// Cancels all work. Returns whether everything finished before the deadline.
    pub async fn shutdown(&self, deadline: Duration) -> bool {
        self.stop.cancel();
        self.tracker.close();
        tokio::time::timeout(deadline, self.tracker.wait())
            .await
            .is_ok()
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}
