use super::{
    ids::{ServerId, TransferId},
    text_enum,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

text_enum!(TransferDirection {
    Upload => "upload",
    Download => "download",
});

text_enum!(TransferStatus {
    Queued => "queued",
    Running => "running",
    Paused => "paused",
    Completed => "completed",
    Failed => "failed",
    Cancelled => "cancelled",
});

impl TransferStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TransferJob {
    pub id: TransferId,
    pub server_id: Option<ServerId>,
    pub direction: TransferDirection,
    pub status: TransferStatus,
    pub local_path: String,
    pub remote_path: String,
    #[ts(type = "number | null")]
    pub file_size: Option<i64>,
    #[ts(type = "number")]
    pub transferred_bytes: i64,
    pub error_code: Option<String>,
    /// Human-readable reason, available while the app is running.
    pub error_message: Option<String>,
    /// The target exists and the user has to choose what happens.
    pub needs_decision: bool,
    #[ts(type = "number")]
    pub created_at: i64,
    #[ts(type = "number | null")]
    pub started_at: Option<i64>,
    #[ts(type = "number | null")]
    pub completed_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConflictChoice {
    Overwrite,
    KeepBoth,
    Skip,
}
