//! Several apps released together: everything is built first, then one yes covers the changes.

use super::ids::{RoundId, TrackId};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use ts_rs::TS;

pub const MAX_ROUND: usize = 50;

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundItem {
    pub track_id: TrackId,
    /// Missing when the pull answers it.
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundInput {
    /// In the order they are done.
    pub items: Vec<RoundItem>,
    /// Stops the round when one of them fails, instead of carrying on with the rest.
    pub stops_on_failure: bool,
}

impl RoundInput {
    pub fn check(&self) -> AppResult<()> {
        let tracks: HashSet<_> = self.items.iter().map(|item| item.track_id).collect();
        if tracks.len() != self.items.len() {
            return Err(AppError::validation("The same environment is in twice."));
        }
        if !(2..=MAX_ROUND).contains(&tracks.len()) {
            return Err(AppError::validation("Choose between 2 and 50 apps."));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RoundState {
    /// Runs each app up to the change that needs a yes.
    Preparing,
    /// Waits for the one yes.
    Asking,
    /// Changes what the yes covered, one app after another.
    Changing,
    /// Stopped between two apps, by the user or by a failure.
    Halted,
    Done,
}

impl RoundState {
    pub fn is_moving(self) -> bool {
        matches!(self, Self::Preparing | Self::Changing)
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundTrack {
    pub track_id: TrackId,
    pub tag: Option<String>,
    /// Its run belongs to this round. Before that it is in the queue.
    pub has_started: bool,
    /// Why it couldn't even start.
    pub error: Option<AppError>,
}

/// Where the apps themselves are is in their own runs.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Round {
    pub id: RoundId,
    pub state: RoundState,
    /// The user wants it to stop before the next app.
    pub is_stopping: bool,
    /// Why it is halted: the user said so, rather than a failure.
    pub is_halted_by_user: bool,
    /// Something is left that carrying on would do.
    pub can_carry_on: bool,
    /// The one being worked on, counted from 0 in the list that the state is about.
    pub at: usize,
    pub tracks: Vec<RoundTrack>,
    /// Those whose change waits for the yes, or was covered by it.
    pub ready: Vec<TrackId>,
    pub went_back: bool,
}

/// What the user saw running in the workloads of one app when they said yes.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundSeen {
    pub track_id: TrackId,
    pub seen: Vec<String>,
}
