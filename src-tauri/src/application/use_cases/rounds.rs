//! Releases several apps in one round, on top of the release of each.

use super::{
    connections::lock,
    releases::{BackPlan, BackTo, ReleaseService, Standing},
};
use crate::{
    application::lifecycle::Lifecycle,
    domain::{ids::*, round::*},
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

/// What going back would do to one app of the round.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RoundBack {
    pub track_id: TrackId,
    /// Missing when it couldn't be worked out.
    pub plan: Option<BackPlan>,
    pub error: Option<AppError>,
}

struct Current {
    view: Round,
    stops_on_failure: bool,
    /// What carrying on goes back to.
    resume: RoundState,
    /// Failures that the user knows about, or doesn't want to stop for.
    known: HashSet<TrackId>,
    seen: HashMap<TrackId, Vec<String>>,
    /// Apps that were told to change already.
    told: HashSet<TrackId>,
    cancel: CancellationToken,
}

impl Current {
    fn halt(&mut self, by_user: bool) {
        self.resume = self.view.state;
        self.view.state = RoundState::Halted;
        self.view.is_stopping = false;
        self.view.is_halted_by_user = by_user;
        let list = self.list();
        self.view.can_carry_on = match self.resume {
            RoundState::Asking => true,
            RoundState::Preparing => self.view.at < list.len() || !self.view.ready.is_empty(),
            _ => self.view.at < list.len(),
        };
    }

    /// The apps that the state goes through.
    fn list(&self) -> Vec<TrackId> {
        match self.view.state {
            RoundState::Preparing => self.view.tracks.iter().map(|one| one.track_id).collect(),
            RoundState::Halted if self.resume == RoundState::Preparing => {
                self.view.tracks.iter().map(|one| one.track_id).collect()
            }
            _ => self.view.ready.clone(),
        }
    }
}

/// How waiting for an app ended.
enum Settled {
    /// Its change waits for a yes.
    Ready,
    Over,
    Trouble,
    /// It waits for the user, who wants the round to stop.
    Paused,
}

pub struct RoundService {
    releases: Arc<ReleaseService>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    current: Mutex<Option<Current>>,
}

fn no_round() -> AppError {
    AppError::not_found("round")
}

impl RoundService {
    pub fn new(
        releases: Arc<ReleaseService>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
    ) -> Arc<Self> {
        Arc::new(Self {
            releases,
            events,
            lifecycle,
            current: Mutex::default(),
        })
    }

    pub fn get(&self) -> Option<Round> {
        lock(&self.current).as_ref().map(|one| one.view.clone())
    }

    /// Changes the round if it is still the same one, and tells the window.
    fn with<T>(
        &self,
        id: RoundId,
        change: impl FnOnce(&mut Current) -> AppResult<T>,
    ) -> AppResult<T> {
        let (result, view) = {
            let mut current = lock(&self.current);
            let round = current
                .as_mut()
                .filter(|one| one.view.id == id)
                .ok_or_else(no_round)?;
            (change(round)?, round.view.clone())
        };
        self.events.publish(EventBody::RoundUpdated(Box::new(view)));
        Ok(result)
    }

    pub async fn start(self: &Arc<Self>, input: RoundInput) -> AppResult<RoundId> {
        self.lifecycle.ensure_running()?;
        input.check()?;
        self.ensure_none_is_open()?;
        let tracks: Vec<_> = input.items.iter().map(|item| item.track_id).collect();
        self.releases.open_round(&tracks).await?;
        self.ensure_none_is_open()?;
        let id = RoundId::new();
        {
            let mut current = lock(&self.current);
            let tracks = input.items.into_iter().map(|item| RoundTrack {
                track_id: item.track_id,
                tag: item.tag,
                has_started: false,
                error: None,
            });
            *current = Some(Current {
                view: Round {
                    id,
                    state: RoundState::Preparing,
                    is_stopping: false,
                    is_halted_by_user: false,
                    can_carry_on: false,
                    at: 0,
                    tracks: tracks.collect(),
                    ready: Vec::new(),
                    went_back: false,
                },
                stops_on_failure: input.stops_on_failure,
                resume: RoundState::Preparing,
                known: HashSet::new(),
                seen: HashMap::new(),
                told: HashSet::new(),
                cancel: self.lifecycle.child_token(),
            });
        }
        self.with(id, |_| Ok(()))?;
        self.drive(id)?;
        Ok(id)
    }

    fn ensure_none_is_open(&self) -> AppResult<()> {
        let current = lock(&self.current);
        let state = current.as_ref().map(|one| one.view.state);
        if state.is_some_and(|state| state != RoundState::Done) {
            return Err(AppError::new(
                ErrorCode::Conflict,
                "Close the round that is open first.",
            ));
        }
        Ok(())
    }

    /// The user's yes to every change they were shown.
    pub fn proceed(self: &Arc<Self>, id: RoundId, seen: Vec<RoundSeen>) -> AppResult<()> {
        self.with(id, |round| {
            if round.view.state != RoundState::Asking {
                return Err(no_round());
            }
            round.seen = seen
                .into_iter()
                .map(|one| (one.track_id, one.seen))
                .collect();
            round.view.state = RoundState::Changing;
            round.view.at = 0;
            Ok(())
        })?;
        self.drive(id)
    }

    /// Stops before the next app. What runs now is left to finish.
    pub fn halt(&self, id: RoundId) -> AppResult<()> {
        self.with(id, |round| {
            match round.view.state {
                RoundState::Asking => round.halt(true),
                state if state.is_moving() => round.view.is_stopping = true,
                _ => {}
            }
            Ok(())
        })?;
        // The one that waits for a run looks again.
        self.releases.nudge();
        Ok(())
    }

    pub fn carry_on(self: &Arc<Self>, id: RoundId) -> AppResult<()> {
        let is_moving = self.with(id, |round| {
            if round.view.state != RoundState::Halted || !round.view.can_carry_on {
                return Err(no_round());
            }
            // The user has seen what went wrong.
            for track in &round.view.tracks {
                let standing = self.releases.standing(track.track_id);
                if track.error.is_some() || standing == Some(Standing::Trouble) {
                    round.known.insert(track.track_id);
                }
            }
            round.view.state = round.resume;
            round.view.can_carry_on = false;
            round.view.is_halted_by_user = false;
            Ok(round.view.state.is_moving())
        })?;
        if is_moving {
            self.drive(id)?;
        }
        Ok(())
    }

    /// The runs stay where they are, each by itself.
    pub fn close(&self, id: RoundId) -> AppResult<()> {
        let mut current = lock(&self.current);
        let round = current.as_ref().filter(|one| one.view.id == id);
        match round.map(|one| one.view.state) {
            None => Ok(()),
            Some(RoundState::Halted | RoundState::Done) => {
                *current = None;
                drop(current);
                self.releases.close_round();
                Ok(())
            }
            Some(_) => Err(AppError::new(ErrorCode::Conflict, "Stop the round first.")),
        }
    }

    /* The work */

    fn drive(self: &Arc<Self>, id: RoundId) -> AppResult<()> {
        let cancel = {
            let current = lock(&self.current);
            let round = current.as_ref().filter(|one| one.view.id == id);
            round.ok_or_else(no_round)?.cancel.clone()
        };
        let service = self.clone();
        self.lifecycle.spawn(async move {
            tokio::select! {
                biased;
                () = cancel.cancelled() => {}
                // Ends with an error only when the round is gone.
                _ = service.work(id) => {}
            }
        });
        Ok(())
    }

    async fn work(&self, id: RoundId) -> AppResult<()> {
        while let Some((track, state)) = self.next(id)? {
            if state == RoundState::Preparing {
                self.begin(id, track).await?;
            } else {
                self.change(id, track)?;
            }
            let settled = self.settle(id, track, state).await?;
            self.with(id, |round| {
                match settled {
                    // It hasn't been dealt with, so carrying on looks at it again.
                    Settled::Paused => {
                        round.halt(true);
                        return Ok(());
                    }
                    Settled::Ready if !round.view.ready.contains(&track) => {
                        round.view.ready.push(track);
                    }
                    _ => {}
                }
                round.view.at += 1;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// The app to work on now. Missing once the round has stopped, for whatever reason.
    fn next(&self, id: RoundId) -> AppResult<Option<(TrackId, RoundState)>> {
        self.with(id, |round| {
            if !round.view.state.is_moving() {
                return Ok(None);
            }
            // An app that was changed earlier may have fallen over in the meantime.
            let new_trouble: Vec<_> = round
                .view
                .tracks
                .iter()
                .filter(|one| one.has_started || one.error.is_some())
                .filter(|one| {
                    one.error.is_some()
                        || self.releases.standing(one.track_id) == Some(Standing::Trouble)
                })
                .map(|one| one.track_id)
                .filter(|track| !round.known.contains(track))
                .collect();
            // One that was mended may fail again.
            round.known.retain(|track| {
                let standing = self.releases.standing(*track);
                standing.is_none_or(|standing| standing == Standing::Trouble)
            });
            round.known.extend(&new_trouble);
            let list = round.list();
            let is_past_last = round.view.at >= list.len();
            if !new_trouble.is_empty() && round.stops_on_failure {
                // With nothing left to do, there is nothing to stop.
                if !is_past_last || !round.view.ready.is_empty() && !round.has_changed() {
                    round.halt(false);
                    return Ok(None);
                }
            }
            if round.view.is_stopping && !is_past_last {
                round.halt(true);
                return Ok(None);
            }
            if let Some(track) = list.get(round.view.at) {
                return Ok(Some((*track, round.view.state)));
            }
            round.view.is_stopping = false;
            round.view.state = if round.view.state == RoundState::Preparing {
                self.collect(round);
                if round.view.ready.is_empty() {
                    RoundState::Done
                } else {
                    RoundState::Asking
                }
            } else {
                RoundState::Done
            };
            if round.view.state == RoundState::Done {
                self.releases.close_round();
            }
            Ok(None)
        })
    }

    /// The user may have mended or released some of them by hand since.
    fn collect(&self, round: &mut Current) {
        let ready = round.view.tracks.iter().filter(|one| {
            one.has_started && self.releases.standing(one.track_id) == Some(Standing::NeedsYes)
        });
        round.view.ready = ready.map(|one| one.track_id).collect();
    }

    async fn begin(&self, id: RoundId, track: TrackId) -> AppResult<()> {
        let tag = self.with(id, |round| {
            let one = round
                .view
                .tracks
                .iter_mut()
                .find(|one| one.track_id == track);
            Ok(one.filter(|one| !one.has_started).map(|one| {
                one.has_started = true;
                one.error = None;
                one.tag.clone()
            }))
        })?;
        let Some(tag) = tag else { return Ok(()) };
        if let Err(error) = self.releases.start(track, tag).await {
            self.with(id, |round| {
                let one = round
                    .view
                    .tracks
                    .iter_mut()
                    .find(|one| one.track_id == track);
                if let Some(one) = one {
                    one.has_started = false;
                    one.error = Some(error);
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Passes the yes on. Without one, or once something has moved, the app asks by itself.
    fn change(&self, id: RoundId, track: TrackId) -> AppResult<()> {
        let seen = self.with(id, |round| {
            let is_new = round.told.insert(track);
            Ok(round.seen.remove(&track).filter(|_| is_new))
        })?;
        if let Some(seen) = seen
            && let Err(error) = self.releases.proceed(track, seen)
        {
            tracing::debug!(code = ?error.code, "an app of the round had moved on");
        }
        Ok(())
    }

    async fn settle(&self, id: RoundId, track: TrackId, state: RoundState) -> AppResult<Settled> {
        let mut turns = self.releases.turns();
        loop {
            turns.borrow_and_update();
            let is_stopping = {
                let current = lock(&self.current);
                let round = current.as_ref().filter(|one| one.view.id == id);
                let round = round.ok_or_else(no_round)?;
                let own = round.view.tracks.iter().find(|one| one.track_id == track);
                if own.is_some_and(|one| !one.has_started) {
                    return Ok(Settled::Trouble);
                }
                round.view.is_stopping
            };
            match self.releases.standing(track) {
                // Closed by the user.
                None | Some(Standing::Over | Standing::Up) => return Ok(Settled::Over),
                Some(Standing::Trouble) => return Ok(Settled::Trouble),
                Some(Standing::NeedsYes) if state == RoundState::Preparing => {
                    return Ok(Settled::Ready);
                }
                Some(Standing::NeedsYes | Standing::NeedsUser) if is_stopping => {
                    return Ok(Settled::Paused);
                }
                Some(_) => {}
            }
            if turns.changed().await.is_err() {
                return Err(no_round());
            }
        }
    }

    /* Going back */

    /// Every app that this round changed, the last one first.
    pub async fn plan_back(&self, id: RoundId) -> AppResult<Vec<RoundBack>> {
        let tracks = {
            let current = lock(&self.current);
            let round = current.as_ref().filter(|one| one.view.id == id);
            round.ok_or_else(no_round)?.view.tracks.clone()
        };
        let mut plans = Vec::new();
        for track in tracks.iter().rev().filter(|one| one.has_started) {
            let track_id = track.track_id;
            if self.releases.has_changed(track_id) {
                let plan = self.releases.plan_back(track_id, BackTo::BeforeRun).await;
                let (plan, error) = match plan {
                    Ok(plan) if plan.changes.is_empty() => continue,
                    Ok(plan) => (Some(plan), None),
                    Err(error) => (None, Some(error)),
                };
                plans.push(RoundBack {
                    track_id,
                    plan,
                    error,
                });
            }
        }
        Ok(plans)
    }

    /// The user has said yes to the plans. One that can't go back doesn't keep the others.
    pub async fn go_back(&self, id: RoundId, seen: Vec<RoundSeen>) -> AppResult<()> {
        self.with(id, |round| match round.view.state {
            RoundState::Halted | RoundState::Done => Ok(()),
            _ => Err(AppError::new(ErrorCode::Conflict, "Stop the round first.")),
        })?;
        let mut first_error = None;
        let mut has_begun = false;
        for RoundSeen { track_id, seen } in seen {
            let start = self.releases.go_back(track_id, BackTo::BeforeRun, seen);
            match start.await {
                Ok(()) => has_begun = true,
                Err(error) => first_error = first_error.or(Some(error)),
            }
        }
        if has_begun {
            self.with(id, |round| {
                round.view.state = RoundState::Done;
                round.view.can_carry_on = false;
                round.view.went_back = true;
                Ok(())
            })?;
        }
        first_error.map_or(Ok(()), Err)
    }
}

impl Current {
    /// The yes was given, so every change it covered has had its turn once the list ends.
    fn has_changed(&self) -> bool {
        self.view.state == RoundState::Changing
    }
}
