use crate::{domain::kept::Snapshot, error::AppResult};
use async_trait::async_trait;
use serde::Deserialize;
use std::sync::Arc;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    Output(Vec<u8>),
    /// The shell ended. The code is missing when it was killed by a signal.
    Exit(Option<u32>),
    /// What a screen that missed something should show. Output goes on from there.
    Snapshot(Snapshot),
}

/// Output side of a remote or local shell.
#[async_trait]
pub trait ShellReader: Send {
    /// `None` once nothing more will arrive. Must be cancel-safe.
    async fn next(&mut self) -> Option<ShellEvent>;
}

#[async_trait]
pub trait ShellWriter: Send + Sync {
    async fn write(&self, data: Vec<u8>) -> AppResult<()>;
    async fn resize(&self, size: TerminalSize) -> AppResult<()>;
    async fn close(&self);
}

pub struct Shell {
    pub reader: Box<dyn ShellReader>,
    pub writer: Arc<dyn ShellWriter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct TerminalSize {
    pub columns: u16,
    pub rows: u16,
}

/// Starts the user's default shell. Deliberately takes no program or arguments. With `reports`, the
/// shell is asked to say how each command ended and which folder it is in.
#[async_trait]
pub trait LocalShell: Send + Sync {
    async fn open(&self, size: TerminalSize, reports: bool) -> AppResult<Shell>;
}

/// Where terminal output goes. Returns `false` once the receiver is gone.
pub trait TerminalSink: Send + Sync {
    fn send(&self, data: Vec<u8>) -> bool;
    /// In order with the output. Only for terminals that are kept.
    fn show(&self, _snapshot: Snapshot) -> bool {
        true
    }
}
