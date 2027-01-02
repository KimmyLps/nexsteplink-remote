//! Opaque identifiers. Separate types keep one kind of id from being passed as another.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::fmt;
use ts_rs::TS;
use uuid::Uuid;

macro_rules! id_types {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
        #[ts(export, type = "string")]
        pub struct $name(Uuid);

        impl $name {
            #[allow(clippy::new_without_default)]
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            pub fn parse(text: &str) -> AppResult<Self> {
                Uuid::parse_str(text).map(Self).map_err(|_| AppError::validation("Invalid identifier."))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

id_types!(
    ServerId,
    GroupId,
    TagId,
    AttemptId,
    ConnectionId,
    SessionId,
    TransferId,
    TrustRecordId,
    PendingKeyId,
    PromptId,
    HistoryId,
    SnippetId,
    KeptId,
    TabId,
    EventId,
    LocalFolderId,
    TunnelId,
    SyncPairId,
    RancherId,
    ReleaseAppId,
    TrackId,
    ReleaseId,
    RunId,
    RoundId,
    QuestionId,
    SavedLoginId,
    NoteId,
    ChatId,
    LogSourceId,
    LogSetId,
    VpnId,
    DestinationId,
);
