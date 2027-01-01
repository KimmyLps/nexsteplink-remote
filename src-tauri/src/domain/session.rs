use super::{
    ids::{ServerId, SessionId},
    text_enum,
};
use serde::Serialize;
use ts_rs::TS;

text_enum!(SessionKind {
    Terminal => "terminal",
    Sftp => "sftp",
    LocalTerminal => "local_terminal",
    Pod => "pod",
    Monitor => "monitor",
});

/// A live session. Closed sessions are removed, so everything listed is active.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionView {
    pub id: SessionId,
    pub kind: SessionKind,
    pub server_id: Option<ServerId>,
}
