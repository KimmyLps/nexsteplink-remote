//! VPNs inside the app: turning them on and off, asking the user what a gateway wants to know, and
//! making them again when they drop.

use super::{connections::lock, credentials::CredentialService};
use crate::{
    application::{lifecycle::Lifecycle, ports::*},
    domain::{
        ids::VpnId, now_ms, rancher::CertificateTrust, required_text, secret::Secret, vpn::*,
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use async_trait::async_trait;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    sync::{oneshot, watch},
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;
use zeroize::Zeroizing;

/// Lines kept about one attempt.
const MAX_NOTES: usize = 200;
const RETRY_SECONDS: [u64; 5] = [1, 2, 5, 10, 30];
/// How long new work waits for a VPN that has dropped.
const RETURN_TIME: Duration = Duration::from_secs(30);
/// Signing in on a web page takes longer than typing a code.
const BROWSER_TIME: Duration = Duration::from_secs(300);
/// How long programs have to leave alone a VPN that the user doesn't want. Database programs try
/// again by themselves, and every try starts this time anew.
const QUIET_TIME: Duration = Duration::from_secs(60);

/// Who needs the VPN, which decides what it may do to get it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    /// The user is waiting for it now.
    User,
    /// Something the user looks at. It may ask, but leaves alone what the user turned off.
    Page,
    /// Nobody is watching, so nothing can be asked.
    Nobody,
    /// A program outside the app, which can't be kept waiting for an answer. The user is asked,
    /// and the VPN stays on for when the program tries again.
    Program,
}

/// A file the user chose, and what it says. Its text stays here.
#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnFile {
    pub name: String,
    pub reading: VpnReading,
}

#[derive(Clone)]
struct View {
    state: VpnState,
    link: Option<Arc<dyn VpnLink>>,
}

/// What the user typed, kept in memory so that a drop doesn't need it again.
#[derive(Clone)]
struct Typed {
    sign_in: SignIn,
    /// To be kept in the vault once it has worked. Missing when it came from there.
    keep: Option<bool>,
}

/// One time that a VPN is on, from being asked for until it ends.
struct Active {
    id: VpnId,
    cancel: CancellationToken,
    may_ask: AtomicBool,
    /// Stays on without anyone waiting for it.
    is_wanted: AtomicBool,
    waiting: AtomicUsize,
    view: watch::Sender<View>,
    answer: Mutex<Option<oneshot::Sender<VpnAnswer>>>,
    typed: Mutex<Option<Typed>>,
    /// The user wants to sign in with something else than what is remembered.
    starts_over: AtomicBool,
    wants_other: AtomicBool,
    page: Mutex<Option<String>>,
    /// What happened and after how many milliseconds, for when it goes wrong.
    notes: Mutex<VecDeque<(u128, String)>>,
    began: Instant,
}

impl Active {
    fn note(&self, line: String) {
        let mut notes = lock(&self.notes);
        if notes.len() == MAX_NOTES {
            notes.pop_front();
        }
        notes.push_back((self.began.elapsed().as_millis(), line));
    }
}

pub struct VpnService {
    repository: Arc<dyn VpnRepository>,
    credentials: Arc<CredentialService>,
    connector: Arc<dyn VpnConnector>,
    browser: Arc<dyn WebBrowser>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    prompt_timeout: Duration,
    /// Those that are on, and those that ended by themselves.
    active: Mutex<HashMap<VpnId, Arc<Active>>>,
    /// Turned off by the user, so nothing but the user turns them on again.
    stopped: Mutex<HashSet<VpnId>>,
    /// When the user last turned one off or didn't sign in, or a program asked for it after that.
    quiet: Mutex<HashMap<VpnId, Instant>>,
    picked: Mutex<Option<Secret>>,
    /// Can be brought back until the next one, or until the app closes.
    deleted: Mutex<Option<Vpn>>,
}

/// The settings that decide how it connects, and nothing that says where or as whom.
fn describe(vpn: &VpnInput) -> String {
    let mut line = format!(
        "Nex Remote {}: {:?}, port {}, sign-in {:?}, joined {}",
        env!("CARGO_PKG_VERSION"),
        vpn.kind,
        vpn.port,
        vpn.auth,
        vpn.joins_code
    );
    if let Some(ike) = &vpn.ike {
        let has_id = ike.peer_id.is_some();
        line += &format!(
            ", IKE {:?}, {:?}, {:?}, DH {:?}, local ID {has_id}",
            ike.version, ike.mode, ike.proof, ike.group
        );
    }
    line
}

fn gone(id: VpnId) -> AppError {
    about(
        id,
        AppError::new(
            ErrorCode::VpnGone,
            "The VPN that this goes through was deleted. Choose another one, or none.",
        ),
    )
}

fn about(id: VpnId, mut error: AppError) -> AppError {
    error.vpn_id.get_or_insert(id);
    error
}

fn expired() -> AppError {
    AppError::new(ErrorCode::VpnExpired, "The VPN needs you to sign in again.")
}

fn sign_in_needed() -> AppError {
    AppError::new(ErrorCode::VpnSignInNeeded, "The VPN needs you to sign in.")
}

/// Ends the wait when the one who waited has gone.
struct Waiting<'a>(&'a VpnService, Arc<Active>);

impl<'a> Waiting<'a> {
    fn new(service: &'a VpnService, active: Arc<Active>) -> Self {
        active.waiting.fetch_add(1, Relaxed);
        Self(service, active)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let Self(service, active) = self;
        if active.waiting.fetch_sub(1, Relaxed) == 1
            && !active.is_wanted.load(Relaxed)
            && active.view.borrow().state.is_running()
        {
            service.end(active);
        }
    }
}

impl VpnService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repository: Arc<dyn VpnRepository>,
        credentials: Arc<CredentialService>,
        connector: Arc<dyn VpnConnector>,
        browser: Arc<dyn WebBrowser>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
        prompt_timeout: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            repository,
            credentials,
            connector,
            browser,
            events,
            lifecycle,
            prompt_timeout,
            active: Mutex::default(),
            stopped: Mutex::default(),
            quiet: Mutex::default(),
            picked: Mutex::default(),
            deleted: Mutex::default(),
        })
    }

    /* The list */

    pub async fn list(&self) -> AppResult<Vec<VpnView>> {
        Ok(self
            .repository
            .list()
            .await?
            .iter()
            .map(Into::into)
            .collect())
    }

    /// What a pasted text says, or the chosen file when there is none.
    pub fn read(&self, kind: VpnKind, text: Option<Secret>) -> VpnReading {
        let text = text.or_else(|| lock(&self.picked).clone());
        let text = text.as_ref().map_or("", Secret::expose);
        match read_profile(kind, text) {
            Ok(profile) => VpnReading::Usable(profile),
            Err(problem) => VpnReading::Problem(problem),
        }
    }

    /// Reads a file that the user chose, and those it names if they are in the same folder.
    pub async fn read_file(&self, kind: VpnKind, path: &Path) -> AppResult<VpnFile> {
        let path = path.to_owned();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.into_owned();
        let text = tokio::task::spawn_blocking(move || {
            let mut text = Zeroizing::new(short_file(&path)?);
            if kind == VpnKind::Openvpn {
                let folder = path.parent()?;
                let mut files = HashMap::new();
                for (_, file) in openvpn::outside_files(&text) {
                    // Whatever folder it names is one on the admin's computer.
                    let own = file.rsplit(['/', '\\']).next().unwrap_or_default();
                    if let Some(content) = short_file(&folder.join(own)) {
                        files.insert(file, content);
                    }
                }
                text = openvpn::with_files(&text, &files);
            }
            Some(Secret::new(text.to_string()))
        });
        let text = text.await.map_err(|_| AppError::internal())?;
        let is_readable = text.is_some();
        *lock(&self.picked) = text;
        let reading = if is_readable {
            self.read(kind, None)
        } else {
            VpnReading::Problem(ProfileProblemKind::Unreadable.into())
        };
        Ok(VpnFile { name, reading })
    }

    pub async fn save(&self, input: VpnSave) -> AppResult<VpnView> {
        let key = match (input.key, input.has_file) {
            (None, true) => Some(
                lock(&self.picked)
                    .clone()
                    .ok_or_else(|| AppError::validation("Choose the file again."))?,
            ),
            (key, _) => key,
        };
        let old = match input.id {
            Some(id) => Some(self.repository.find(id).await?.ok_or_else(|| gone(id))?),
            None => None,
        };
        // The file that is kept still decides how to sign in.
        let kept = match &old {
            Some(old) if key.is_none() && old.content.kind == input.content.kind => {
                let kept = self.credentials.read(old.key_ref.as_deref()).await;
                kept.unwrap_or_default()
            }
            _ => None,
        };
        let (content, summary) = input.content.validated(key.as_ref().or(kept.as_ref()))?;
        // What the gateway has told since then is better than the file.
        let summary = summary.filter(|_| key.is_some());
        let others = self.repository.list().await?;
        let name = content.name.to_lowercase();
        let is_taken =
            |other: &Vpn| Some(other.id) != input.id && other.content.name.to_lowercase() == name;
        if others.iter().any(is_taken) {
            return Err(AppError::new(
                ErrorCode::Conflict,
                "There is already a VPN with this name.",
            ));
        }
        let kept_kind = old.as_ref().filter(|old| old.content.kind == content.kind);
        let old_key = kept_kind.and_then(|old| old.key_ref.clone());
        if key.is_none() && old_key.is_none() && content.needs_key() {
            return Err(AppError::validation(if content.kind.has_profile() {
                "Choose the file from your VPN admin."
            } else {
                "Enter the pre-shared key from your VPN admin."
            }));
        }
        let id = input.id.unwrap_or_else(VpnId::new);
        let key_ref = match &key {
            Some(key) => Some(self.credentials.keep(&format!("vpn/{id}"), key).await?),
            None => old_key.filter(|_| content.needs_key()),
        };
        // What was accepted or typed for one gateway isn't for another.
        let same_place = kept_kind
            .filter(|old| old.content.host() == content.host() && old.content.port == content.port);
        let same_user = same_place.filter(|old| old.content.username == content.username);
        let vpn = Vpn {
            id,
            summary: match (&summary, kept_kind) {
                (Some(summary), _) => summary.clone(),
                (None, Some(old)) => old.summary.clone(),
                (None, None) => VpnSummary::default(),
            },
            key_ref: key_ref.clone(),
            password_ref: same_user.and_then(|old| old.password_ref.clone()),
            trust: same_place.and_then(|old| old.trust.clone()),
            content,
        };
        if let Err(error) = self.repository.save(&vpn, Some(&input.servers)).await {
            if let (Some(reference), true) = (&key_ref, key.is_some()) {
                self.credentials.discard(reference).await;
            }
            return Err(error);
        }
        *lock(&self.picked) = None;
        if let Some(old) = old {
            for reference in [old.key_ref, old.password_ref].into_iter().flatten() {
                if ![&vpn.key_ref, &vpn.password_ref].contains(&&Some(reference.clone())) {
                    self.credentials.discard(&reference).await;
                }
            }
            if key.is_some() || !old.content.connects_like(&vpn.content) {
                self.cut(id);
            }
        }
        Ok((&vpn).into())
    }

    /// Nothing that went through it goes another way from now on.
    pub async fn delete(&self, id: VpnId) -> AppResult<()> {
        let vpn = self.repository.find(id).await?.ok_or_else(|| gone(id))?;
        self.repository.delete(id).await?;
        self.cut(id);
        let earlier = lock(&self.deleted).replace(vpn);
        self.forget(earlier).await;
        Ok(())
    }

    /// Brings the last one back that was deleted.
    pub async fn restore(&self) -> AppResult<()> {
        let vpn = lock(&self.deleted).clone();
        let vpn = vpn.ok_or_else(|| AppError::not_found("VPN"))?;
        self.repository.save(&vpn, None).await?;
        *lock(&self.deleted) = None;
        Ok(())
    }

    async fn forget(&self, vpn: Option<Vpn>) {
        let references = vpn.map(|vpn| [vpn.key_ref, vpn.password_ref]);
        for reference in references.into_iter().flatten().flatten() {
            self.credentials.discard(&reference).await;
        }
    }

    /// Lets go of the secrets of one that was deleted.
    pub async fn finish(&self) {
        let vpn = lock(&self.deleted).take();
        self.forget(vpn).await;
    }

    pub async fn forget_password(&self, id: VpnId) -> AppResult<()> {
        let mut vpn = self.repository.find(id).await?.ok_or_else(|| gone(id))?;
        if let Some(reference) = vpn.password_ref.take() {
            self.repository.save(&vpn, None).await?;
            self.credentials.discard(&reference).await;
        }
        Ok(())
    }

    /* On and off */

    /// VPNs that aren't here are off.
    pub fn statuses(&self) -> Vec<VpnStatus> {
        lock(&self.active)
            .values()
            .map(|active| active.status())
            .collect()
    }

    /// Starts it and returns at once. Its status says what happens next.
    pub async fn start(self: &Arc<Self>, id: VpnId) -> AppResult<()> {
        let active = self.join(id, Asking::User).await?;
        active.is_wanted.store(true, Relaxed);
        Ok(())
    }

    /// Starts those meant to be on whenever the app is, as far as nobody has to be asked.
    pub async fn start_with_app(self: &Arc<Self>) {
        let vpns = match self.repository.list().await {
            Ok(vpns) => vpns,
            Err(error) => {
                tracing::warn!(code = ?error.code, "saved VPNs could not be read");
                return;
            }
        };
        for vpn in vpns.iter().filter(|vpn| vpn.content.starts_with_app) {
            if let Ok(active) = self.join(vpn.id, Asking::Nobody).await {
                active.is_wanted.store(true, Relaxed);
            }
        }
    }

    /// Turns it off because the user wants that, so programs don't turn it on again at once.
    pub fn stop(&self, id: VpnId) {
        self.hush(id);
        self.cut(id);
    }

    fn hush(&self, id: VpnId) {
        lock(&self.quiet).insert(id, Instant::now());
    }

    /// Turns it off, and everything open through it with it.
    pub fn cut(&self, id: VpnId) {
        lock(&self.stopped).insert(id);
        let active = lock(&self.active).get(&id).cloned();
        if let Some(active) = active {
            self.end(&active);
        }
    }

    fn end(&self, active: &Arc<Active>) {
        {
            let mut all = lock(&self.active);
            if !all
                .get(&active.id)
                .is_some_and(|other| Arc::ptr_eq(other, active))
            {
                return;
            }
            all.remove(&active.id);
        }
        active.cancel.cancel();
        active.view.send_replace(View {
            state: VpnState::Off,
            link: None,
        });
        self.events
            .publish(EventBody::VpnUpdated(VpnStatus::off(active.id)));
    }

    /// The VPN with this id, turned on first when it is off.
    pub async fn ensure(
        self: &Arc<Self>,
        id: VpnId,
        asking: Asking,
    ) -> AppResult<Arc<dyn VpnLink>> {
        loop {
            let active = self.join(id, asking).await?;
            if asking == Asking::Program {
                active.is_wanted.store(true, Relaxed);
            }
            let waiting = Waiting::new(self, active.clone());
            let result = self.wait(&active, asking).await;
            drop(waiting);
            match result {
                // It was started by something that couldn't ask, and now someone can.
                Err(error)
                    if error.code == ErrorCode::VpnExpired
                        && asking == Asking::User
                        && !active.may_ask.load(Relaxed) => {}
                result => return result.map_err(|error| about(id, error)),
            }
        }
    }

    /// The link of one that is on.
    pub fn current(&self, id: VpnId) -> Option<Arc<dyn VpnLink>> {
        let active = lock(&self.active).get(&id).cloned()?;
        let View { state, link } = active.view.borrow().clone();
        link.filter(|_| matches!(state, VpnState::On { .. }))
    }

    /// What it leads to, as far as that is known.
    pub async fn networks(&self, id: VpnId) -> AppResult<Vec<String>> {
        let now = self.current(id).map(|link| link.summary().networks);
        if let Some(networks) = now.filter(|networks| !networks.is_empty()) {
            return Ok(networks);
        }
        let saved = self.repository.find(id).await?.ok_or_else(|| gone(id))?;
        Ok(saved.summary.networks)
    }

    async fn wait(&self, active: &Active, asking: Asking) -> AppResult<Arc<dyn VpnLink>> {
        let mut view = active.view.subscribe();
        let mut patience = None;
        loop {
            let View { state, link } = view.borrow_and_update().clone();
            match (state, link) {
                (VpnState::On { .. }, Some(link)) => return Ok(link),
                (VpnState::Failed { error, .. }, _) => return Err(error),
                (VpnState::Expired, _) => return Err(expired()),
                (VpnState::Off, _) => return Err(AppError::cancelled()),
                (VpnState::Asking { .. }, _) if asking == Asking::Program => {
                    return Err(sign_in_needed());
                }
                (VpnState::Retrying { .. }, _) => {
                    patience.get_or_insert_with(|| tokio::time::Instant::now() + RETURN_TIME);
                }
                _ => patience = None,
            }
            let changed = async {
                match patience {
                    Some(until) => tokio::time::timeout_at(until, view.changed()).await,
                    None => Ok(view.changed().await),
                }
            };
            match changed.await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => return Err(AppError::cancelled()),
                Err(_) => {
                    return Err(AppError::new(
                        ErrorCode::VpnUnreachable,
                        "The VPN dropped and hasn't come back yet.",
                    ));
                }
            }
        }
    }

    /// The run that is there, or a new one.
    async fn join(self: &Arc<Self>, id: VpnId, asking: Asking) -> AppResult<Arc<Active>> {
        self.lifecycle.ensure_running()?;
        if self.repository.find(id).await?.is_none() {
            return Err(gone(id));
        }
        if asking == Asking::User {
            lock(&self.stopped).remove(&id);
            lock(&self.quiet).remove(&id);
        }
        let active = {
            let mut all = lock(&self.active);
            let state = all.get(&id).map(|active| {
                let state = active.view.borrow().state.clone();
                (active.clone(), state)
            });
            match state {
                Some((active, state)) if state.is_running() => {
                    if asking != Asking::Nobody {
                        active.may_ask.store(true, Relaxed);
                    }
                    return Ok(active);
                }
                Some(_) | None if asking == Asking::Program && self.is_quiet(id) => {
                    let message = "You turned this VPN off. Turn it on in the app.";
                    return Err(about(id, AppError::new(ErrorCode::VpnOff, message)));
                }
                Some((_, VpnState::Expired)) if matches!(asking, Asking::Page | Asking::Nobody) => {
                    return Err(about(id, expired()));
                }
                Some((_, VpnState::Failed { error, .. }))
                    if asking == Asking::Page || (asking != Asking::User && !error.retryable) =>
                {
                    return Err(about(id, error));
                }
                None if asking != Asking::Program && lock(&self.stopped).contains(&id) => {
                    let error = AppError::new(ErrorCode::VpnSignInNeeded, "The VPN is off.");
                    return Err(about(id, error));
                }
                _ => {}
            }
            let active = Arc::new(Active {
                id,
                cancel: self.lifecycle.child_token(),
                may_ask: AtomicBool::new(asking != Asking::Nobody),
                is_wanted: AtomicBool::new(false),
                waiting: AtomicUsize::new(0),
                view: watch::Sender::new(View {
                    state: VpnState::Starting {
                        step: VpnStep::FindGateway,
                    },
                    link: None,
                }),
                answer: Mutex::default(),
                typed: Mutex::default(),
                starts_over: AtomicBool::new(false),
                wants_other: AtomicBool::new(false),
                page: Mutex::default(),
                notes: Mutex::default(),
                began: Instant::now(),
            });
            all.insert(id, active.clone());
            lock(&self.stopped).remove(&id);
            active
        };
        self.events.publish(EventBody::VpnUpdated(active.status()));
        let (service, run) = (self.clone(), active.clone());
        self.lifecycle.spawn(async move { service.run(run).await });
        Ok(active)
    }

    fn is_quiet(&self, id: VpnId) -> bool {
        let mut quiet = lock(&self.quiet);
        let Some(since) = quiet.get_mut(&id) else {
            return false;
        };
        if since.elapsed() >= QUIET_TIME {
            quiet.remove(&id);
            return false;
        }
        *since = Instant::now();
        true
    }

    /// Changes the state of a run that hasn't been stopped.
    fn change(&self, active: &Arc<Active>, state: VpnState, link: Option<Arc<dyn VpnLink>>) {
        {
            // `end` removes it under the same lock before it cancels.
            let all = lock(&self.active);
            if !all
                .get(&active.id)
                .is_some_and(|other| Arc::ptr_eq(other, active))
            {
                return;
            }
            active.view.send_replace(View { state, link });
        }
        self.events.publish(EventBody::VpnUpdated(active.status()));
    }

    async fn run(self: Arc<Self>, active: Arc<Active>) {
        let cancel = active.cancel.clone();
        let (link, since) = loop {
            let observer = Arc::new(Observer::new(&self, &active, false));
            let connected = tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                connected = self.connect(&active, observer.clone()) => connected,
            };
            if active.starts_over.swap(false, Relaxed) {
                continue;
            }
            match connected {
                Ok(link) => break (link, now_ms()),
                Err(error) => {
                    let step = *lock(&observer.step);
                    return match error.code {
                        ErrorCode::Cancelled => {
                            self.hush(active.id);
                            self.end(&active);
                        }
                        ErrorCode::VpnSignInNeeded => {
                            self.change(&active, VpnState::Expired, None);
                        }
                        _ => self.change(&active, VpnState::Failed { step, error }, None),
                    };
                }
            }
        };
        active.is_wanted.store(true, Relaxed);
        loop {
            self.change(&active, VpnState::On { since }, Some(link.clone()));
            tokio::select! {
                biased;
                () = cancel.cancelled() => return link.close().await,
                () = link.lost() => {}
            }
            tracing::info!("a VPN dropped");
            let is_back = tokio::select! {
                biased;
                () = cancel.cancelled() => false,
                is_back = self.resume(&active, &link) => is_back,
            };
            if !is_back {
                self.change(&active, VpnState::Expired, None);
                return link.close().await;
            }
        }
    }

    async fn connect(
        self: &Arc<Self>,
        active: &Arc<Active>,
        observer: Arc<Observer>,
    ) -> AppResult<Arc<dyn VpnLink>> {
        let vpn = self.repository.find(active.id).await?;
        let vpn = vpn.ok_or_else(|| gone(active.id))?;
        let key = self.credentials.read(vpn.key_ref.as_deref()).await?;
        active.note(describe(&vpn.content));
        let request = VpnRequest { vpn, key };
        let connected = self.connector.connect(request, observer).await;
        if let Err(error) = &connected {
            // Other messages can hold what the gateway says about the user.
            let why = (error.code == ErrorCode::VpnFailed).then_some(error.message.as_str());
            active.note(format!(
                "ended: {:?} {}",
                error.code,
                why.unwrap_or_default()
            ));
        }
        let link = connected?;
        // It works already, so a problem with keeping things must not end it.
        if let Err(error) = self.remember(active, &link.summary()).await {
            tracing::warn!(code = ?error.code, "what a VPN needs next time was not saved");
        }
        Ok(link)
    }

    /// Keeps what has just been found to be right.
    async fn remember(&self, active: &Active, found: &VpnSummary) -> AppResult<()> {
        let Some(mut vpn) = self.repository.find(active.id).await? else {
            return Ok(());
        };
        let (before, old_password) = (vpn.clone(), vpn.password_ref.clone());
        // What the gateway says now is better than the file or the last time.
        if !found.networks.is_empty() || !vpn.content.kind.has_profile() {
            vpn.summary.networks.clone_from(&found.networks);
            vpn.summary.dns.clone_from(&found.dns);
        }
        let typed = lock(&active.typed).clone();
        if let Some(Typed {
            sign_in,
            keep: Some(keep),
        }) = typed
        {
            vpn.content.username = Some(sign_in.username);
            vpn.password_ref = if keep {
                let owner = format!("vpn/{}", vpn.id);
                match self.credentials.keep(&owner, &sign_in.password).await {
                    Ok(reference) => Some(reference),
                    Err(error) => {
                        tracing::warn!(code = ?error.code, "a VPN password could not be saved");
                        None
                    }
                }
            } else {
                None
            };
        }
        if vpn != before {
            self.repository.save(&vpn, None).await?;
        }
        if old_password != vpn.password_ref
            && let Some(reference) = old_password
        {
            self.credentials.discard(&reference).await;
        }
        Ok(())
    }

    /// Makes it again for as long as that takes. `false` once the gateway wants the user.
    async fn resume(self: &Arc<Self>, active: &Arc<Active>, link: &Arc<dyn VpnLink>) -> bool {
        let mut tries = 0;
        loop {
            self.change(
                active,
                VpnState::Retrying { tries: tries + 1 },
                Some(link.clone()),
            );
            let wait = RETRY_SECONDS[(tries as usize).min(RETRY_SECONDS.len() - 1)];
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let observer = Arc::new(Observer::new(self, active, true));
            match link.resume(observer).await {
                Ok(()) => return true,
                Err(error) if error.retryable || error.code == ErrorCode::VpnFailed => {
                    tries += 1;
                }
                Err(error) => {
                    tracing::info!(code = ?error.code, "a VPN needs a new sign-in");
                    return false;
                }
            }
        }
    }

    /* Questions */

    /// How the last attempt went, to copy for someone who can help. It holds no secrets, names or
    /// addresses.
    pub fn notes(&self, id: VpnId) -> Vec<String> {
        let Some(active) = lock(&self.active).get(&id).cloned() else {
            return Vec::new();
        };
        let notes = lock(&active.notes);
        let line = |(at, line): &(u128, String)| format!("{:>7.1}s {line}", *at as f64 / 1000.0);
        notes.iter().map(line).collect()
    }

    pub fn answer(&self, id: VpnId, answer: VpnAnswer) -> AppResult<()> {
        let late = || {
            AppError::new(
                ErrorCode::NotFound,
                "The VPN stopped waiting for this answer.",
            )
        };
        let active = lock(&self.active).get(&id).cloned().ok_or_else(late)?;
        let VpnState::Asking { question, .. } = active.view.borrow().state.clone() else {
            return Err(late());
        };
        let answer = match (answer, question) {
            (VpnAnswer::OpenBrowser, VpnQuestion::Browser) => {
                let page = lock(&active.page).clone().ok_or_else(late)?;
                return self.browser.open(&page);
            }
            (
                VpnAnswer::Trust { fingerprint },
                VpnQuestion::Certificate {
                    fingerprint: shown, ..
                },
            ) if fingerprint == shown => VpnAnswer::Trust { fingerprint },
            (
                VpnAnswer::Password {
                    username,
                    password,
                    keep,
                },
                VpnQuestion::Password { .. },
            ) => {
                if password.expose().is_empty() {
                    return Err(AppError::validation("Enter your password."));
                }
                VpnAnswer::Password {
                    username: required_text("User name", &username, 256)?,
                    password,
                    keep,
                }
            }
            (VpnAnswer::Code { code }, VpnQuestion::Code { .. }) => {
                let code = Secret::new(code.expose().trim().to_owned());
                if code.expose().is_empty() {
                    return Err(AppError::validation("Enter the code."));
                }
                VpnAnswer::Code { code }
            }
            (VpnAnswer::OtherPassword, VpnQuestion::Code { .. }) => VpnAnswer::OtherPassword,
            _ => return Err(late()),
        };
        let waiting = lock(&active.answer).take();
        waiting
            .and_then(|sender| sender.send(answer).ok())
            .ok_or_else(late)
    }
}

/// A text of a length that makes sense here.
fn short_file(path: &Path) -> Option<String> {
    let length = std::fs::metadata(path).ok()?.len();
    if length > MAX_PROFILE_BYTES as u64 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

impl Active {
    fn status(&self) -> VpnStatus {
        let View { state, link } = self.view.borrow().clone();
        let summary = link.as_ref().map(|link| link.summary());
        let summary = summary.unwrap_or_default();
        VpnStatus {
            vpn_id: self.id,
            state,
            address: summary.address,
            networks: summary.networks,
            last_reply: link
                .and_then(|link| link.last_reply())
                .map(|ago| ago.as_secs().try_into().unwrap_or(u32::MAX)),
        }
    }
}

struct Observer {
    service: Arc<VpnService>,
    active: Arc<Active>,
    step: Mutex<VpnStep>,
    /// It was on before, so what is remembered must do.
    is_again: bool,
}

impl Observer {
    fn new(service: &Arc<VpnService>, active: &Arc<Active>, is_again: bool) -> Self {
        Self {
            service: service.clone(),
            active: active.clone(),
            step: Mutex::new(VpnStep::FindGateway),
            is_again,
        }
    }

    fn check(&self) -> AppResult<()> {
        if self.is_again {
            return Err(expired());
        }
        if !self.active.may_ask.load(Relaxed) {
            return Err(sign_in_needed());
        }
        Ok(())
    }

    async fn ask(&self, question: VpnQuestion) -> AppResult<VpnAnswer> {
        self.check()?;
        let (sender, answer) = oneshot::channel();
        *lock(&self.active.answer) = Some(sender);
        let step = *lock(&self.step);
        self.service
            .change(&self.active, VpnState::Asking { step, question }, None);
        let answered = tokio::time::timeout(self.service.prompt_timeout, answer).await;
        *lock(&self.active.answer) = None;
        self.active.note(match &answered {
            Ok(Ok(_)) => "the user answered".into(),
            _ => "the user didn't answer".into(),
        });
        self.service
            .change(&self.active, VpnState::Starting { step }, None);
        match answered {
            Ok(Ok(answer)) => Ok(answer),
            _ => Err(AppError::cancelled()),
        }
    }
}

#[async_trait]
impl VpnObserver for Observer {
    fn step(&self, step: VpnStep) {
        *lock(&self.step) = step;
        self.active.note(format!("step: {step:?}"));
        if !self.is_again {
            self.service
                .change(&self.active, VpnState::Starting { step }, None);
        }
    }

    fn note(&self, line: String) {
        self.active.note(line);
    }

    async fn certificate(&self, certificate: UnknownCertificate) -> AppResult<CertificateTrust> {
        let question = VpnQuestion::Certificate {
            host: certificate.host,
            fingerprint: certificate.fingerprint,
            issuer: certificate.issuer,
            valid_until: certificate.valid_until,
            changed: certificate.changed,
        };
        self.ask(question).await?;
        let repository = &self.service.repository;
        if let Some(mut vpn) = repository.find(self.active.id).await? {
            vpn.trust = Some(certificate.trust.clone());
            repository.save(&vpn, None).await?;
        }
        Ok(certificate.trust)
    }

    async fn sign_in(&self, refused: bool) -> AppResult<SignIn> {
        let typed = lock(&self.active.typed).clone();
        let vpn = self.service.repository.find(self.active.id).await?;
        let vpn = vpn.ok_or_else(|| gone(self.active.id))?;
        if !refused && !self.active.wants_other.swap(false, Relaxed) {
            if let Some(typed) = typed {
                return Ok(typed.sign_in);
            }
            let saved = self.service.credentials.read(vpn.password_ref.as_deref());
            let saved = saved.await.unwrap_or_else(|error| {
                // The user can still type it.
                tracing::warn!(code = ?error.code, "a saved VPN password could not be read");
                None
            });
            if let (Some(username), Some(password)) = (vpn.content.username.clone(), saved) {
                let sign_in = SignIn { username, password };
                *lock(&self.active.typed) = Some(Typed {
                    sign_in: sign_in.clone(),
                    keep: None,
                });
                return Ok(sign_in);
            }
        }
        let username = typed.map(|typed| typed.sign_in.username);
        let question = VpnQuestion::Password {
            username: username.or(vpn.content.username),
            refused,
        };
        let VpnAnswer::Password {
            username,
            password,
            keep,
        } = self.ask(question).await?
        else {
            return Err(AppError::cancelled());
        };
        let sign_in = SignIn { username, password };
        *lock(&self.active.typed) = Some(Typed {
            sign_in: sign_in.clone(),
            keep: Some(keep),
        });
        Ok(sign_in)
    }

    async fn code(&self, refused: bool, prompt: Option<String>) -> AppResult<Secret> {
        let typed = lock(&self.active.typed).clone();
        let question = VpnQuestion::Code {
            refused,
            prompt,
            saved_password: typed.is_some_and(|typed| typed.keep.is_none()),
        };
        match self.ask(question).await? {
            VpnAnswer::Code { code } => Ok(code),
            _ => {
                // The next attempt asks for the password again, without trying the saved one.
                self.active.wants_other.store(true, Relaxed);
                self.active.starts_over.store(true, Relaxed);
                Err(AppError::cancelled())
            }
        }
    }

    fn browser(&self, url: &str) -> AppResult<()> {
        self.check()?;
        *lock(&self.active.page) = Some(url.to_owned());
        self.service.browser.open(url)?;
        let step = *lock(&self.step);
        self.service.change(
            &self.active,
            VpnState::Asking {
                step,
                question: VpnQuestion::Browser,
            },
            None,
        );
        let (service, active) = (self.service.clone(), self.active.clone());
        self.service.lifecycle.spawn(async move {
            let _ = tokio::time::timeout(BROWSER_TIME, active.cancel.cancelled()).await;
            let is_waiting = matches!(
                active.view.borrow().state,
                VpnState::Asking {
                    question: VpnQuestion::Browser,
                    ..
                }
            );
            if is_waiting {
                service.hush(active.id);
                service.end(&active);
            }
        });
        Ok(())
    }
}
