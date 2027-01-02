//! Establishes, shares and closes SSH transports.

use super::{
    credentials::CredentialService,
    vpns::{Asking, VpnService},
};
use crate::{
    application::{config::CoreConfig, lifecycle::Lifecycle, ports::*},
    domain::{
        connection::{ConnectionKey, ConnectionState},
        history::{HistoryEntry, HistoryStatus},
        host_trust::{HostTrustRecord, PresentedKey, TrustDecision, TrustStatus, evaluate},
        ids::*,
        now_ms,
        secret::Secret,
        server::{AuthMethod, MAX_JUMPS, ServerProfile},
    },
    error::{AppError, AppResult, CredentialKind, ErrorCode, ErrorDetails},
    events::{AuthPromptEvent, ConnectionStateChanged, EventBody, EventBus, PromptField},
};
use async_trait::async_trait;
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore, oneshot};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

const MAX_PENDING_KEYS: usize = 32;

/// Locks a mutex that only guards short, panic-free sections.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OpenRequest {
    pub server_id: ServerId,
    pub attempt_id: AttemptId,
    /// Typed just now by the user; otherwise the vault is used.
    pub secret: Option<Secret>,
    /// The jump server the secret is for. Missing when it is for the server itself.
    pub secret_for: Option<ServerId>,
    pub remember: bool,
}

struct PendingKey {
    server_id: ServerId,
    hostname: String,
    port: u16,
    vpn_id: Option<VpnId>,
    key: PresentedKey,
}

/// Reports an attempt's progress and rejects transitions the state model doesn't allow.
struct StateReporter {
    attempt_id: AttemptId,
    server_id: ServerId,
    current: Mutex<ConnectionState>,
    events: Arc<dyn EventBus>,
}

impl StateReporter {
    fn advance(&self, next: ConnectionState) -> AppResult<()> {
        let mut current = lock(&self.current);
        if !current.can_become(next) {
            tracing::error!(from = ?*current, to = ?next, "invalid connection state change");
            return Err(AppError::internal());
        }
        *current = next;
        drop(current);
        self.events
            .publish(EventBody::ConnectionStateChanged(ConnectionStateChanged {
                attempt_id: self.attempt_id,
                server_id: self.server_id,
                state: next,
            }));
        Ok(())
    }
}

/// An authenticated transport. Sessions and transfers share it through `Arc`; dropping the
/// last one closes it.
pub struct ManagedConnection {
    pub id: ConnectionId,
    pub server: ServerProfile,
    pub transport: Arc<dyn SshTransport>,
    /// The VPN that the way here starts with.
    pub vpn_id: Option<VpnId>,
    host_key: PresentedKey,
    /// Kept open for as long as this connection, which runs inside it.
    via: Option<Arc<ManagedConnection>>,
    history_id: HistoryId,
    history: Arc<dyn HistoryRepository>,
    reporter: Arc<StateReporter>,
    lifecycle: Lifecycle,
}

impl Drop for ManagedConnection {
    fn drop(&mut self) {
        let (transport, history) = (self.transport.clone(), self.history.clone());
        let (reporter, history_id) = (self.reporter.clone(), self.history_id);
        let via = self.via.take();
        self.lifecycle.spawn(async move {
            let _ = reporter.advance(ConnectionState::Closing);
            transport.close().await;
            drop(via);
            let _ = reporter.advance(ConnectionState::Closed);
            if let Err(error) = history
                .finish(history_id, HistoryStatus::Disconnected, now_ms())
                .await
            {
                tracing::warn!(code = ?error.code, "connection history could not be updated");
            }
        });
    }
}

type Slot = Arc<AsyncMutex<Weak<ManagedConnection>>>;

pub struct ConnectionService {
    connector: Arc<dyn SshConnector>,
    servers: Arc<dyn ServerRepository>,
    trust: Arc<dyn HostTrustRepository>,
    history: Arc<dyn HistoryRepository>,
    credentials: Arc<CredentialService>,
    vpns: Arc<VpnService>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    prompt_timeout: Duration,
    handshakes: Semaphore,
    slots: Mutex<HashMap<ConnectionKey, Slot>>,
    attempts: Mutex<HashMap<AttemptId, CancellationToken>>,
    pending_keys: Mutex<Vec<(PendingKeyId, PendingKey)>>,
    prompts: Mutex<HashMap<PromptId, oneshot::Sender<Vec<Secret>>>>,
}

impl ConnectionService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        connector: Arc<dyn SshConnector>,
        servers: Arc<dyn ServerRepository>,
        trust: Arc<dyn HostTrustRepository>,
        history: Arc<dyn HistoryRepository>,
        credentials: Arc<CredentialService>,
        vpns: Arc<VpnService>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
        config: &CoreConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            connector,
            servers,
            trust,
            history,
            credentials,
            vpns,
            events,
            lifecycle,
            prompt_timeout: config.prompt_timeout,
            handshakes: Semaphore::new(config.max_handshakes),
            slots: Mutex::default(),
            attempts: Mutex::default(),
            pending_keys: Mutex::default(),
            prompts: Mutex::default(),
        })
    }

    /// Returns a live transport for the server, connecting if none can be shared.
    pub async fn acquire(
        self: &Arc<Self>,
        request: OpenRequest,
    ) -> AppResult<Arc<ManagedConnection>> {
        self.acquire_as(request, false).await
    }

    /// The same for work nobody is watching: it asks nothing, and leaves failures out of the
    /// history because it tries again and again.
    pub async fn acquire_quietly(
        self: &Arc<Self>,
        server_id: ServerId,
    ) -> AppResult<Arc<ManagedConnection>> {
        let request = OpenRequest {
            server_id,
            attempt_id: AttemptId::new(),
            secret: None,
            secret_for: None,
            remember: false,
        };
        self.acquire_as(request, true).await
    }

    /// For a server the user is already on: it asks nothing, and can still be cancelled.
    pub async fn acquire_again(
        self: &Arc<Self>,
        request: OpenRequest,
    ) -> AppResult<Arc<ManagedConnection>> {
        self.acquire_as(request, true).await
    }

    async fn acquire_as(
        self: &Arc<Self>,
        request: OpenRequest,
        quiet: bool,
    ) -> AppResult<Arc<ManagedConnection>> {
        self.lifecycle.ensure_running()?;
        let cancel = self.lifecycle.child_token();
        lock(&self.attempts).insert(request.attempt_id, cancel.clone());
        let attempt_id = request.attempt_id;
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(AppError::cancelled()),
            result = self.acquire_shared(request, quiet, 0) => result,
        };
        lock(&self.attempts).remove(&attempt_id);
        result
    }

    /// Safe to call at any time, including after the attempt has ended.
    pub fn cancel(&self, attempt_id: AttemptId) {
        if let Some(token) = lock(&self.attempts).get(&attempt_id) {
            token.cancel();
        }
    }

    async fn acquire_shared(
        self: &Arc<Self>,
        request: OpenRequest,
        quiet: bool,
        jumps: usize,
    ) -> AppResult<Arc<ManagedConnection>> {
        let server = self.servers.get(request.server_id).await?;
        let slot = {
            let mut slots = lock(&self.slots);
            // Forget idle keys so edited or deleted profiles don't accumulate.
            slots.retain(|_, slot| {
                Arc::strong_count(slot) > 1
                    || slot.try_lock().is_ok_and(|held| held.strong_count() > 0)
            });
            slots
                .entry(ConnectionKey::from(&server))
                .or_default()
                .clone()
        };
        // Held while connecting, so tabs opened together share one login.
        let mut held = slot.lock().await;
        if let Some(existing) = held.upgrade()
            && !existing.transport.is_closed()
            && self.still_trusted(&existing).await?
        {
            return Ok(existing);
        }
        let via = self.jump(&server, &request, quiet, jumps).await?;
        let connection = self.connect(server, request, quiet, via.clone()).await;
        if let (Err(error), Some(via)) = (&connection, via)
            && (asks(error) || error.code == ErrorCode::SshAuthFailed)
        {
            self.keep_for_answer(via);
        }
        let connection = connection?;
        *held = Arc::downgrade(&connection);
        Ok(connection)
    }

    /// Connects to the server that this one is reached through, if there is one.
    async fn jump(
        self: &Arc<Self>,
        server: &ServerProfile,
        request: &OpenRequest,
        quiet: bool,
        jumps: usize,
    ) -> AppResult<Option<Arc<ManagedConnection>>> {
        let Some(jump) = server.jump_server_id else {
            return Ok(None);
        };
        if jumps == MAX_JUMPS {
            return Err(AppError::validation(format!(
                "A server can be reached through up to {MAX_JUMPS} others."
            )));
        }
        let request = OpenRequest {
            server_id: jump,
            attempt_id: request.attempt_id,
            secret: request.secret.clone(),
            secret_for: request.secret_for.or(Some(request.server_id)),
            remember: request.remember,
        };
        let opening = Box::pin(self.acquire_shared(request, quiet, jumps + 1));
        let connection = opening.await.map_err(|mut error| {
            error.jump_server_id.get_or_insert(jump);
            error
        })?;
        Ok(Some(connection))
    }

    /// The user is about to be asked something about the server behind this one. Without this,
    /// the way there would close, and a password typed for it would have to be typed again.
    fn keep_for_answer(&self, via: Arc<ManagedConnection>) {
        let (stop, wait) = (self.lifecycle.child_token(), self.prompt_timeout);
        self.lifecycle.spawn(async move {
            let _ = tokio::time::timeout(wait, stop.cancelled()).await;
            drop(via);
        });
    }

    async fn still_trusted(&self, connection: &ManagedConnection) -> AppResult<bool> {
        let mut next = Some(connection);
        while let Some(connection) = next {
            let server = &connection.server;
            let records = self.trust.find(&server.hostname, server.port).await?;
            let decision = evaluate(&records, connection.vpn_id, &connection.host_key);
            if !matches!(decision, TrustDecision::Trusted { .. }) {
                return Ok(false);
            }
            next = connection.via.as_deref();
        }
        Ok(true)
    }

    async fn connect(
        self: &Arc<Self>,
        server: ServerProfile,
        request: OpenRequest,
        quiet: bool,
        via: Option<Arc<ManagedConnection>>,
    ) -> AppResult<Arc<ManagedConnection>> {
        let is_for_this = request.secret_for.is_none_or(|id| id == server.id);
        let typed = request.secret.filter(|_| is_for_this);
        let auth = self.auth_material(&server, typed.clone()).await?;
        let known = self.trust.find(&server.hostname, server.port).await?;
        let vpn_id = match &via {
            Some(via) => via.vpn_id,
            None => server.vpn_id,
        };
        // May ask the user, so it comes before anything that has to be done in time.
        let vpn = match (&via, server.vpn_id) {
            (None, Some(vpn)) => {
                let asking = if quiet { Asking::Nobody } else { Asking::User };
                Some(self.vpns.ensure(vpn, asking).await?)
            }
            _ => None,
        };
        let _permit = self
            .handshakes
            .acquire()
            .await
            .map_err(|_| AppError::internal())?;

        let reporter = Arc::new(StateReporter {
            attempt_id: request.attempt_id,
            server_id: server.id,
            current: Mutex::new(ConnectionState::Disconnected),
            events: self.events.clone(),
        });
        let observer = Arc::new(AttemptObserver {
            service: self.clone(),
            reporter: reporter.clone(),
            server: server.clone(),
            vpn_id,
            verified: Mutex::default(),
            quiet,
        });
        let mut record = HistoryGuard {
            service: self.clone(),
            reporter: reporter.clone(),
            started_at: now_ms(),
            outcome: (!quiet).then_some(HistoryStatus::Cancelled),
        };
        let started = Instant::now();
        let connected = self
            .connector
            .connect(
                ConnectRequest {
                    hostname: server.hostname.clone(),
                    port: server.port,
                    username: server.username.clone(),
                    auth,
                    timeout: Duration::from_secs(server.connect_timeout.into()),
                    keepalive: Duration::from_secs(server.keepalive_interval.into()),
                    known_algorithms: known
                        .into_iter()
                        .filter(|record| {
                            record.status == TrustStatus::Trusted && record.vpn_id == vpn_id
                        })
                        .map(|record| record.key.algorithm)
                        .collect(),
                    via: via.as_ref().map(|via| via.transport.clone()),
                    vpn,
                },
                observer.clone(),
            )
            .await;
        // From here on the outcome is known, so the guard must not record a cancellation.
        record.outcome = None;
        let transport = match connected {
            Ok(transport) => transport,
            Err(error) => {
                let _ = reporter.advance(ConnectionState::Failed { code: error.code });
                // Asking the user something isn't a failed connection.
                if !asks(&error) && !quiet {
                    self.record(HistoryEntry {
                        ended_at: Some(now_ms().max(record.started_at)),
                        error_code: Some(error.code.as_string()),
                        ..entry(server.id, HistoryStatus::Failed, record.started_at)
                    })
                    .await;
                }
                return Err(error);
            }
        };
        let Some(host_key) = lock(&observer.verified).take() else {
            transport.close().await;
            tracing::error!("transport became ready without a verified host key");
            return Err(AppError::internal());
        };
        reporter.advance(ConnectionState::Ready)?;

        let history = HistoryEntry {
            latency_ms: Some(started.elapsed().as_millis() as i64),
            ..entry(server.id, HistoryStatus::Connected, record.started_at)
        };
        let connection = Arc::new(ManagedConnection {
            id: ConnectionId::new(),
            transport,
            vpn_id,
            host_key,
            via,
            history_id: history.id,
            history: self.history.clone(),
            reporter,
            lifecycle: self.lifecycle.clone(),
            server,
        });
        self.record(history).await;
        if let (Some(secret), true) = (&typed, request.remember) {
            self.remember(&connection.server, secret).await;
        }
        Ok(connection)
    }

    /// The login already worked, so a vault problem must not end the connection.
    async fn remember(&self, server: &ServerProfile, secret: &Secret) {
        if let Err(error) = self
            .credentials
            .replace(server.id, server.credential_ref.as_deref(), secret)
            .await
        {
            tracing::warn!(code = ?error.code, "credential could not be saved");
        }
    }

    async fn record(&self, entry: HistoryEntry) {
        if let Err(error) = self.history.insert(&entry).await {
            tracing::warn!(code = ?error.code, "connection history could not be saved");
        }
    }

    async fn auth_material(
        &self,
        server: &ServerProfile,
        typed: Option<Secret>,
    ) -> AppResult<AuthMaterial> {
        let secret = match (typed, server.auth_method) {
            (Some(secret), _) => Some(secret),
            (None, AuthMethod::Password | AuthMethod::PrivateKey) => {
                let saved = self.credentials.read(server.credential_ref.as_deref());
                saved.await.unwrap_or_else(|error| {
                    // The user can still type it, so a locked vault doesn't block the server.
                    tracing::warn!(code = ?error.code, "saved credential could not be read");
                    None
                })
            }
            (None, _) => None,
        };
        Ok(match server.auth_method {
            AuthMethod::Password => AuthMaterial::Password(secret),
            AuthMethod::PrivateKey => AuthMaterial::PrivateKey {
                path: server
                    .identity_path
                    .clone()
                    .ok_or_else(|| {
                        AppError::validation("Choose a private key file for this server.")
                    })?
                    .into(),
                passphrase: secret,
            },
            AuthMethod::Agent => AuthMaterial::Agent,
            AuthMethod::KeyboardInteractive => AuthMaterial::KeyboardInteractive,
        })
    }

    /// Trusts a key the server presented earlier. The key itself never passes through the UI.
    pub async fn trust_host_key(&self, id: PendingKeyId) -> AppResult<()> {
        let pending = {
            let mut keys = lock(&self.pending_keys);
            let index = keys
                .iter()
                .position(|(pending, _)| *pending == id)
                .ok_or_else(|| {
                    AppError::new(
                        ErrorCode::NotFound,
                        "Connect again to check this server's key.",
                    )
                })?;
            keys.remove(index).1
        };
        let now = now_ms();
        let record = HostTrustRecord {
            id: TrustRecordId::new(),
            server_id: Some(pending.server_id),
            hostname: pending.hostname,
            port: pending.port,
            vpn_id: pending.vpn_id,
            key: pending.key,
            status: TrustStatus::Trusted,
            first_seen_at: now,
            last_verified_at: Some(now),
        };
        self.trust.trust(&record).await
    }

    pub fn answer_prompt(&self, id: PromptId, answers: Vec<Secret>) -> AppResult<()> {
        let waiting = lock(&self.prompts).remove(&id);
        waiting
            .and_then(|sender| sender.send(answers).ok())
            .ok_or_else(|| {
                AppError::new(
                    ErrorCode::NotFound,
                    "The server stopped waiting for this answer.",
                )
            })
    }
}

fn asks(error: &AppError) -> bool {
    matches!(
        error.code,
        ErrorCode::SshCredentialRequired | ErrorCode::SshHostKeyUnknown
    )
}

fn entry(server_id: ServerId, status: HistoryStatus, started_at: i64) -> HistoryEntry {
    HistoryEntry {
        id: HistoryId::new(),
        server_id: Some(server_id),
        status,
        started_at,
        ended_at: None,
        latency_ms: None,
        error_code: None,
    }
}

/// Records a cancelled attempt when the connecting future is dropped part-way.
struct HistoryGuard {
    service: Arc<ConnectionService>,
    reporter: Arc<StateReporter>,
    started_at: i64,
    outcome: Option<HistoryStatus>,
}

impl Drop for HistoryGuard {
    fn drop(&mut self) {
        if let Some(status) = self.outcome.take() {
            let _ = self.reporter.advance(ConnectionState::Closed);
            let service = self.service.clone();
            let entry = HistoryEntry {
                ended_at: Some(now_ms().max(self.started_at)),
                ..entry(self.reporter.server_id, status, self.started_at)
            };
            self.service
                .lifecycle
                .spawn(async move { service.record(entry).await });
        }
    }
}

struct AttemptObserver {
    service: Arc<ConnectionService>,
    reporter: Arc<StateReporter>,
    server: ServerProfile,
    vpn_id: Option<VpnId>,
    verified: Mutex<Option<PresentedKey>>,
    quiet: bool,
}

/// Forgets an unanswered prompt, however the wait ends.
struct PromptGuard<'a>(&'a ConnectionService, PromptId);

impl Drop for PromptGuard<'_> {
    fn drop(&mut self) {
        lock(&self.0.prompts).remove(&self.1);
    }
}

#[async_trait]
impl ConnectObserver for AttemptObserver {
    fn state(&self, state: ConnectionState) -> AppResult<()> {
        self.reporter.advance(state)
    }

    async fn verify_host_key(&self, key: PresentedKey) -> AppResult<()> {
        let (hostname, port) = (&self.server.hostname, self.server.port);
        let records = self.service.trust.find(hostname, port).await?;
        let (code, message, trusted_fingerprints) = match evaluate(&records, self.vpn_id, &key) {
            TrustDecision::Trusted { record_id } => {
                self.service
                    .trust
                    .mark_verified(record_id, now_ms())
                    .await?;
                *lock(&self.verified) = Some(key);
                return Ok(());
            }
            TrustDecision::Revoked => {
                return Err(AppError::new(
                    ErrorCode::SshHostKeyRevoked,
                    "This server presented a key you no longer trust. To allow it again, delete it from the trusted servers list.",
                ));
            }
            TrustDecision::Unknown => (
                ErrorCode::SshHostKeyUnknown,
                "This is the first connection to this server.",
                vec![],
            ),
            TrustDecision::Changed {
                trusted_fingerprints,
            } => (
                ErrorCode::SshHostKeyChanged,
                "This server's identity has changed. Someone could be intercepting the connection.",
                trusted_fingerprints,
            ),
        };
        let unknown = code == ErrorCode::SshHostKeyUnknown;
        let pending_id = unknown.then(PendingKeyId::new);
        let details = ErrorDetails::HostKey {
            pending_id,
            hostname: hostname.clone(),
            port,
            algorithm: key.algorithm.clone(),
            fingerprint: key.fingerprint.clone(),
            trusted_fingerprints,
        };
        if let Some(id) = pending_id {
            let mut keys = lock(&self.service.pending_keys);
            if keys.len() >= MAX_PENDING_KEYS {
                keys.remove(0);
            }
            let pending = PendingKey {
                server_id: self.server.id,
                hostname: hostname.clone(),
                port,
                vpn_id: self.vpn_id,
                key,
            };
            keys.push((id, pending));
        }
        Err(AppError::new(code, message).with_details(details))
    }

    async fn prompt(
        &self,
        title: String,
        instructions: String,
        fields: Vec<PromptField>,
    ) -> AppResult<Vec<Secret>> {
        if self.quiet {
            return Err(AppError::credential_required(CredentialKind::Password));
        }
        let (prompt_id, expected) = (PromptId::new(), fields.len());
        let (sender, answer) = oneshot::channel();
        lock(&self.service.prompts).insert(prompt_id, sender);
        let _guard = PromptGuard(&self.service, prompt_id);
        self.service
            .events
            .publish(EventBody::AuthPrompt(AuthPromptEvent {
                prompt_id,
                attempt_id: self.reporter.attempt_id,
                title,
                instructions,
                fields,
            }));
        match tokio::time::timeout(self.service.prompt_timeout, answer).await {
            Ok(Ok(answers)) if answers.len() == expected => Ok(answers),
            Ok(Ok(_)) => Err(AppError::validation(
                "Answer every question from the server.",
            )),
            Ok(Err(_)) => Err(AppError::cancelled()),
            Err(_) => Err(AppError::new(
                ErrorCode::SshTimeout,
                "The login questions weren't answered in time.",
            )),
        }
    }
}
