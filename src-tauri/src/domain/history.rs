use super::{
    ids::{HistoryId, ServerId},
    text_enum,
};
use serde::Serialize;
use ts_rs::TS;

text_enum!(HistoryStatus {
    Connected => "connected",
    Failed => "failed",
    Disconnected => "disconnected",
    Cancelled => "cancelled",
});

/// One finished or running attempt, reduced to what the server list shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Activity {
    pub server_id: ServerId,
    #[ts(type = "number")]
    pub started_at: i64,
    #[ts(type = "number | null")]
    pub latency_ms: Option<i64>,
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HistoryEntry {
    pub id: HistoryId,
    pub server_id: Option<ServerId>,
    pub status: HistoryStatus,
    #[ts(type = "number")]
    pub started_at: i64,
    #[ts(type = "number | null")]
    pub ended_at: Option<i64>,
    #[ts(type = "number | null")]
    pub latency_ms: Option<i64>,
    pub error_code: Option<String>,
}
