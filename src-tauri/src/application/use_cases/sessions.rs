//! Terminal, local terminal and file sessions.

use super::{
    connections::{ConnectionService, ManagedConnection, OpenRequest, lock},
    folders,
    kept::{self, KeepRequest},
    monitoring::MonitorAccess,
    rancher::{PodTarget, RancherService},
};
use crate::{
    application::{config::CoreConfig, lifecycle::Lifecycle, ports::*},
    domain::{
        folder::FolderInfo,
        ids::{KeptId, ServerId, SessionId},
        kept::{Ending, Keeping},
        path::{join_remote, remote_path, split_remote},
        session::{SessionKind, SessionView},
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus, SessionCloseReason, SessionClosed},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

const MAX_INPUT_BYTES: usize = 64 * 1024;
const MAX_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TerminalOpened {
    pub session_id: SessionId,
    pub keeping: Keeping,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FilesOpened {
    pub session_id: SessionId,
    pub home: String,
}

/// Counts output the terminal hasn't drawn yet, so a flood can't pile up in the webview.
struct Flow {
    unacknowledged: AtomicUsize,
    resumed: Notify,
    pause_at: usize,
    resume_at: usize,
}

impl Flow {
    fn acknowledge(&self, bytes: usize) {
        let update = |count: usize| Some(count.saturating_sub(bytes));
        let before = self
            .unacknowledged
            .try_update(Ordering::AcqRel, Ordering::Acquire, update)
            .unwrap_or_default();
        if before.saturating_sub(bytes) <= self.resume_at {
            self.resumed.notify_one();
        }
    }

    async fn ready(&self) {
        if self.unacknowledged.load(Ordering::Acquire) < self.pause_at {
            return;
        }
        while self.unacknowledged.load(Ordering::Acquire) > self.resume_at {
            self.resumed.notified().await;
        }
    }
}

enum Body {
    Shell {
        writer: Arc<dyn ShellWriter>,
        flow: Arc<Flow>,
        /// Missing for this computer's own shell and for one in a pod.
        transport: Option<Arc<dyn SshTransport>>,
    },
    Files(FileAccess),
    Monitor(Arc<MonitorAccess>),
}

#[derive(Clone)]
pub struct FileAccess {
    pub files: Arc<dyn RemoteFiles>,
    pub connection: Arc<ManagedConnection>,
}

struct Session {
    view: SessionView,
    cancel: CancellationToken,
    body: Body,
    /// What becomes of a kept terminal. It goes on when the app itself ends.
    ending: Mutex<Option<Ending>>,
}

pub struct SessionService {
    connections: Arc<ConnectionService>,
    local_shell: Arc<dyn LocalShell>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    config: CoreConfig,
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
}

impl SessionService {
    pub fn new(
        connections: Arc<ConnectionService>,
        local_shell: Arc<dyn LocalShell>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
        config: CoreConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            connections,
            local_shell,
            events,
            lifecycle,
            config,
            sessions: Mutex::default(),
        })
    }

    pub fn list(&self) -> Vec<SessionView> {
        lock(&self.sessions)
            .values()
            .map(|session| session.view.clone())
            .collect()
    }

    pub async fn open_terminal(
        self: &Arc<Self>,
        request: OpenRequest,
        keep: Option<KeepRequest>,
        size: TerminalSize,
        sink: Arc<dyn TerminalSink>,
    ) -> AppResult<TerminalOpened> {
        self.check_capacity()?;
        let connection = self.connections.acquire(request).await?;
        self.open_on(connection, keep, size, sink).await
    }

    /// Goes back to a terminal after its connection dropped, without asking anything.
    pub async fn open_terminal_again(
        self: &Arc<Self>,
        request: OpenRequest,
        keep: KeepRequest,
        size: TerminalSize,
        sink: Arc<dyn TerminalSink>,
    ) -> AppResult<TerminalOpened> {
        self.check_capacity()?;
        let connection = self.connections.acquire_again(request).await?;
        self.open_on(connection, Some(keep), size, sink).await
    }

    async fn open_on(
        self: &Arc<Self>,
        connection: Arc<ManagedConnection>,
        keep: Option<KeepRequest>,
        size: TerminalSize,
        sink: Arc<dyn TerminalSink>,
    ) -> AppResult<TerminalOpened> {
        let transport = connection.transport.as_ref();
        let terminal_type = &connection.server.terminal_type;
        let (keeping, kept) = match keep {
            Some(request) => kept::open(transport, request, terminal_type, size).await?,
            None => (Keeping::Off, None),
        };
        let kept_id = kept.as_ref().and(keep).map(|request| request.id);
        let shell = match kept {
            Some(shell) => shell,
            None => transport.open_shell(terminal_type, size).await?,
        };
        let server_id = Some(connection.server.id);
        let place = Some((connection, kept_id));
        let session_id = self.start_shell(SessionKind::Terminal, server_id, shell, sink, place)?;
        Ok(TerminalOpened {
            session_id,
            keeping,
        })
    }

    pub async fn open_local_terminal(
        self: &Arc<Self>,
        size: TerminalSize,
        reports: bool,
        sink: Arc<dyn TerminalSink>,
    ) -> AppResult<SessionId> {
        self.lifecycle.ensure_running()?;
        self.check_capacity()?;
        let shell = self.local_shell.open(size, reports).await?;
        self.start_shell(SessionKind::LocalTerminal, None, shell, sink, None)
    }

    /// A terminal in a container, which goes through Rancher instead of SSH.
    pub async fn open_pod_terminal(
        self: &Arc<Self>,
        rancher: &RancherService,
        target: PodTarget,
        size: TerminalSize,
        sink: Arc<dyn TerminalSink>,
    ) -> AppResult<SessionId> {
        self.lifecycle.ensure_running()?;
        self.check_capacity()?;
        let shell = rancher.open_shell(target, size).await?;
        self.start_shell(SessionKind::Pod, None, shell, sink, None)
    }

    fn start_shell(
        self: &Arc<Self>,
        kind: SessionKind,
        server_id: Option<ServerId>,
        shell: Shell,
        sink: Arc<dyn TerminalSink>,
        place: Option<(Arc<ManagedConnection>, Option<KeptId>)>,
    ) -> AppResult<SessionId> {
        let flow = Arc::new(Flow {
            unacknowledged: AtomicUsize::new(0),
            resumed: Notify::new(),
            pause_at: self.config.terminal_pause_bytes,
            resume_at: self.config.terminal_resume_bytes,
        });
        let writer = shell.writer.clone();
        let body = Body::Shell {
            writer: writer.clone(),
            flow: flow.clone(),
            transport: place.as_ref().map(|(open, _)| open.transport.clone()),
        };
        let session = self.register(kind, server_id, body)?;
        let (service, cancel, id) = (self.clone(), session.cancel.clone(), session.view.id);
        let mut reader = shell.reader;
        self.lifecycle.spawn(async move {
            let (reason, exit_code) = pump(reader.as_mut(), sink.as_ref(), &flow, &cancel).await;
            let ending = lock(&session.ending).take();
            if let (Some((connection, Some(kept_id))), Some(ending)) = (&place, &ending) {
                kept::end(connection.transport.as_ref(), *kept_id, ending).await;
            }
            writer.close().await;
            service.finish(id, reason, exit_code);
            // Released last, so the transport outlives its channel.
            drop(place);
        });
        Ok(id)
    }

    pub async fn open_files(self: &Arc<Self>, request: OpenRequest) -> AppResult<FilesOpened> {
        self.check_capacity()?;
        let connection = self.connections.acquire(request).await?;
        let files = connection.transport.open_files().await?;
        let home = remote_path(&files.home().await?).unwrap_or_else(|_| "/".to_owned());
        let access = FileAccess {
            files: files.clone(),
            connection: connection.clone(),
        };
        let session = self.register(
            SessionKind::Sftp,
            Some(connection.server.id),
            Body::Files(access),
        )?;
        self.watch(&session, connection.transport.clone());
        Ok(FilesOpened {
            session_id: session.view.id,
            home,
        })
    }

    /// Opens a session that reads the server's state and its containers.
    pub async fn open_monitor(self: &Arc<Self>, request: OpenRequest) -> AppResult<SessionId> {
        self.check_capacity()?;
        let connection = self.connections.acquire(request).await?;
        let (server_id, transport) = (connection.server.id, connection.transport.clone());
        let access = Arc::new(MonitorAccess::new(connection));
        let session =
            self.register(SessionKind::Monitor, Some(server_id), Body::Monitor(access))?;
        self.watch(&session, transport);
        Ok(session.view.id)
    }

    /// Ends a session without a shell when the user closes it or its connection drops.
    fn watch(self: &Arc<Self>, session: &Session, transport: Arc<dyn SshTransport>) {
        let (service, cancel, id) = (self.clone(), session.cancel.clone(), session.view.id);
        self.lifecycle.spawn(async move {
            let reason = tokio::select! {
                () = cancel.cancelled() => SessionCloseReason::Closed,
                () = transport.closed() => SessionCloseReason::ConnectionLost,
            };
            service.finish(id, reason, None);
        });
    }

    fn check_capacity(&self) -> AppResult<()> {
        if lock(&self.sessions).len() >= self.config.max_sessions {
            return Err(AppError::new(
                ErrorCode::LimitReached,
                format!(
                    "{} sessions are open. Close one to open another.",
                    self.config.max_sessions
                ),
            ));
        }
        Ok(())
    }

    fn register(
        &self,
        kind: SessionKind,
        server_id: Option<ServerId>,
        body: Body,
    ) -> AppResult<Arc<Session>> {
        self.lifecycle.ensure_running()?;
        let view = SessionView {
            id: SessionId::new(),
            kind,
            server_id,
        };
        let session = Arc::new(Session {
            view: view.clone(),
            cancel: self.lifecycle.child_token(),
            body,
            ending: Mutex::default(),
        });
        lock(&self.sessions).insert(view.id, session.clone());
        self.events.publish(EventBody::SessionCreated(view));
        Ok(session)
    }

    fn finish(&self, id: SessionId, reason: SessionCloseReason, exit_code: Option<u32>) {
        lock(&self.sessions).remove(&id);
        self.events.publish(EventBody::SessionClosed(SessionClosed {
            session_id: id,
            reason,
            exit_code,
        }));
    }

    /// Safe to call for a session that has already ended.
    pub fn close(&self, id: SessionId) {
        self.close_as(id, Ending::Idle);
    }

    /// `ending` only matters to a kept terminal.
    pub fn close_as(&self, id: SessionId, ending: Ending) {
        if let Some(session) = lock(&self.sessions).get(&id) {
            *lock(&session.ending) = Some(ending);
            session.cancel.cancel();
        }
    }

    fn session(&self, id: SessionId) -> AppResult<Arc<Session>> {
        lock(&self.sessions)
            .get(&id)
            .cloned()
            .ok_or_else(|| AppError::not_found("session"))
    }

    pub async fn write(&self, id: SessionId, data: Vec<u8>) -> AppResult<()> {
        if data.len() > MAX_INPUT_BYTES {
            return Err(AppError::validation("Too much input at once."));
        }
        let session = self.session(id)?;
        let Body::Shell { writer, .. } = &session.body else {
            return Err(AppError::not_found("terminal"));
        };
        tokio::select! {
            () = session.cancel.cancelled() => Err(AppError::cancelled()),
            result = writer.write(data) => result,
        }
    }

    pub async fn resize(&self, id: SessionId, size: TerminalSize) -> AppResult<()> {
        match &self.session(id)?.body {
            Body::Shell { writer, .. } => writer.resize(size).await,
            _ => Err(AppError::not_found("terminal")),
        }
    }

    pub fn acknowledge(&self, id: SessionId, bytes: usize) {
        if let Ok(session) = self.session(id)
            && let Body::Shell { flow, .. } = &session.body
        {
            flow.acknowledge(bytes);
        }
    }

    /// Describes the folder shown in a terminal's prompt, or reported by its shell.
    pub async fn folder_info(&self, id: SessionId, folder: String) -> AppResult<FolderInfo> {
        let session = self.session(id)?;
        match &session.body {
            Body::Shell {
                transport: Some(transport),
                ..
            } => folders::remote(transport.as_ref(), &folder).await,
            // A folder in a pod has nothing to do with one of the same name on this computer.
            Body::Shell { .. } if session.view.kind == SessionKind::LocalTerminal => {
                folders::local(folder).await
            }
            _ => Err(AppError::not_found("terminal")),
        }
    }

    pub fn file_access(&self, id: SessionId) -> AppResult<FileAccess> {
        match &self.session(id)?.body {
            Body::Files(access) => Ok(access.clone()),
            _ => Err(AppError::not_found("file session")),
        }
    }

    pub fn monitor_access(&self, id: SessionId) -> AppResult<Arc<MonitorAccess>> {
        match &self.session(id)?.body {
            Body::Monitor(access) => Ok(access.clone()),
            _ => Err(AppError::not_found("monitoring session")),
        }
    }

    pub async fn list_files(&self, id: SessionId, path: &str) -> AppResult<Vec<RemoteEntry>> {
        self.file_access(id)?.files.list(&remote_path(path)?).await
    }

    pub async fn create_dir(&self, id: SessionId, parent: &str, name: &str) -> AppResult<()> {
        let path = join_remote(&remote_path(parent)?, name)?;
        self.file_access(id)?.files.create_dir(&path).await
    }

    pub async fn rename(&self, id: SessionId, path: &str, name: &str) -> AppResult<()> {
        let from = remote_path(path)?;
        let to = join_remote(split_remote(&from).0, name)?;
        if from == to {
            return Ok(());
        }
        self.file_access(id)?.files.rename(&from, &to).await
    }

    pub async fn delete(&self, id: SessionId, path: &str, is_directory: bool) -> AppResult<()> {
        let path = remote_path(path)?;
        if path == "/" {
            return Err(AppError::validation("The root folder can't be deleted."));
        }
        let files = self.file_access(id)?.files;
        if is_directory {
            files.remove_dir(&path).await
        } else {
            files.remove_file(&path).await
        }
    }
}

/// Moves shell output to the UI until either side ends.
async fn pump(
    reader: &mut dyn ShellReader,
    sink: &dyn TerminalSink,
    flow: &Flow,
    cancel: &CancellationToken,
) -> (SessionCloseReason, Option<u32>) {
    let mut exit: Option<Option<u32>> = None;
    let mut carried = None;
    loop {
        let event = match carried.take() {
            Some(event) => Some(event),
            None => tokio::select! {
                biased;
                () = cancel.cancelled() => return (SessionCloseReason::Closed, None),
                event = async {
                    flow.ready().await;
                    reader.next().await
                } => event,
            },
        };
        match event {
            None => {
                return match exit {
                    Some(code) => (SessionCloseReason::Exited, code),
                    None => (SessionCloseReason::ConnectionLost, None),
                };
            }
            Some(ShellEvent::Snapshot(snapshot)) => {
                if !sink.show(snapshot) {
                    return (SessionCloseReason::Closed, None);
                }
            }
            Some(ShellEvent::Exit(code)) => exit = Some(exit.flatten().or(code)),
            Some(ShellEvent::Output(mut data)) => {
                // Take whatever else has already arrived, without waiting for more.
                while data.len() < MAX_CHUNK_BYTES && carried.is_none() {
                    match tokio::time::timeout(Duration::ZERO, reader.next()).await {
                        Ok(Some(ShellEvent::Output(more))) => data.extend(more),
                        Ok(Some(event)) => carried = Some(event),
                        Ok(None) | Err(_) => break,
                    }
                }
                flow.unacknowledged.fetch_add(data.len(), Ordering::AcqRel);
                if !sink.send(data) {
                    return (SessionCloseReason::Closed, None);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::collections::VecDeque;

    struct Script(VecDeque<ShellEvent>);

    #[async_trait]
    impl ShellReader for Script {
        async fn next(&mut self) -> Option<ShellEvent> {
            self.0.pop_front()
        }
    }

    #[derive(Default)]
    struct Collect(Mutex<Vec<u8>>);

    impl TerminalSink for Collect {
        fn send(&self, data: Vec<u8>) -> bool {
            lock(&self.0).extend(data);
            true
        }
    }

    fn flow(pause_at: usize, resume_at: usize) -> Flow {
        Flow {
            unacknowledged: AtomicUsize::new(0),
            resumed: Notify::new(),
            pause_at,
            resume_at,
        }
    }

    fn output(bytes: usize) -> ShellEvent {
        ShellEvent::Output(vec![b'x'; bytes])
    }

    #[tokio::test]
    async fn reports_the_exit_code_after_all_output() {
        let mut reader = Script(
            [
                output(3),
                output(4),
                ShellEvent::Exit(Some(7)),
                ShellEvent::Exit(None),
            ]
            .into(),
        );
        let sink = Collect::default();
        let result = pump(
            &mut reader,
            &sink,
            &flow(100, 50),
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(result, (SessionCloseReason::Exited, Some(7)));
        assert_eq!(lock(&sink.0).len(), 7);
    }

    #[tokio::test]
    async fn an_end_without_exit_is_a_lost_connection() {
        let mut reader = Script([output(1)].into());
        let result = pump(
            &mut reader,
            &Collect::default(),
            &flow(100, 50),
            &CancellationToken::new(),
        )
        .await;
        assert_eq!(result.0, SessionCloseReason::ConnectionLost);
    }

    #[tokio::test]
    async fn pauses_until_output_is_acknowledged() {
        let chunks: VecDeque<_> = (0..10).map(|_| output(MAX_CHUNK_BYTES)).collect();
        let (sink, flow) = (
            Arc::new(Collect::default()),
            Arc::new(flow(2 * MAX_CHUNK_BYTES, MAX_CHUNK_BYTES)),
        );
        let task = tokio::spawn({
            let (sink, flow) = (sink.clone(), flow.clone());
            async move {
                pump(
                    &mut Script(chunks),
                    sink.as_ref(),
                    &flow,
                    &CancellationToken::new(),
                )
                .await
            }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(lock(&sink.0).len(), 2 * MAX_CHUNK_BYTES);
        for _ in 0..10 {
            flow.acknowledge(MAX_CHUNK_BYTES);
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        task.await.unwrap();
        assert_eq!(lock(&sink.0).len(), 10 * MAX_CHUNK_BYTES);
    }

    #[tokio::test]
    async fn cancelling_ends_a_paused_session() {
        let (flow, cancel) = (flow(1, 0), CancellationToken::new());
        flow.unacknowledged.store(5, Ordering::Release);
        cancel.cancel();
        let result = pump(
            &mut Script([output(1)].into()),
            &Collect::default(),
            &flow,
            &cancel,
        )
        .await;
        assert_eq!(result.0, SessionCloseReason::Closed);
    }
}
