use super::{
    connector::{Forwards, Handler},
    sftp::SftpFiles,
    ssh_error, timed_out,
};
use crate::{
    application::ports::{
        RemoteFiles, Shell, ShellEvent, ShellReader, ShellWriter, SshTransport, TerminalSize,
        TunnelStream,
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use russh::{
    Channel, ChannelMsg, ChannelOpenFailure, ChannelReadHalf, ChannelWriteHalf, Disconnect,
    client::{Handle, Msg},
};
use std::{
    collections::HashMap,
    sync::{Arc, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SCRIPT_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

/// Connections that may wait for the tunnel to pick them up.
const FORWARD_BACKLOG: usize = 32;
/// Servers listen on their loopback addresses for this name.
const FORWARD_ADDRESS: &str = "localhost";

fn remote_port_refused() -> AppError {
    AppError::new(
        ErrorCode::TunnelPortInUse,
        "The server refused to listen on this port. It may be in use, or not allowed for this account.",
    )
}

pub(super) struct RusshTransport {
    handle: Handle<Handler>,
    closed: CancellationToken,
    forwards: Forwards,
    timeout: Duration,
}

impl RusshTransport {
    pub(super) fn new(
        handle: Handle<Handler>,
        closed: CancellationToken,
        forwards: Forwards,
        timeout: Duration,
    ) -> Self {
        Self {
            handle,
            closed,
            forwards,
            timeout,
        }
    }

    async fn within<T>(&self, call: impl Future<Output = Result<T, russh::Error>>) -> AppResult<T> {
        tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| timed_out())?
            .map_err(ssh_error)
    }

    fn forwards(&self) -> MutexGuard<'_, HashMap<u32, mpsc::Sender<TunnelStream>>> {
        self.forwards.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A channel whose input is read by the server's `sh`.
    async fn open_script(&self) -> AppResult<Channel<Msg>> {
        let mut channel = self.within(self.handle.channel_open_session()).await?;
        self.within(channel.exec(true, "/bin/sh")).await?;
        self.accepted(&mut channel, commands_refused).await?;
        Ok(channel)
    }

    /// Waits for the server to accept or refuse the last channel request.
    async fn accepted(
        &self,
        channel: &mut Channel<Msg>,
        refused: impl Fn() -> AppError,
    ) -> AppResult<()> {
        let answer = async {
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Success) => return Ok(()),
                    Some(ChannelMsg::Failure | ChannelMsg::Close) => return Err(refused()),
                    None => return Err(ssh_error(russh::Error::Disconnect)),
                    Some(_) => {}
                }
            }
        };
        tokio::time::timeout(self.timeout, answer)
            .await
            .map_err(|_| timed_out())?
    }
}

/// A command that leaves the channel's input to the script. Whatever the account's shell is, it
/// finds nothing in here that it would change.
fn as_command(script: &str) -> String {
    let script = BASE64.encode(script);
    format!("/bin/sh -c 'eval \"$(printf %s {script} | base64 -d)\"'")
}

fn commands_refused() -> AppError {
    AppError::new(
        ErrorCode::SshProtocol,
        "This account isn't allowed to run commands.",
    )
}

fn shell(reader: ChannelReadHalf, writer: ChannelWriteHalf<Msg>) -> Shell {
    Shell {
        reader: Box::new(Reader {
            channel: reader,
            received: Vec::new(),
            taken: 0,
        }),
        writer: Arc::new(Writer(writer)),
    }
}

#[async_trait]
impl SshTransport for RusshTransport {
    async fn open_shell(&self, terminal_type: &str, size: TerminalSize) -> AppResult<Shell> {
        let mut channel = self.within(self.handle.channel_open_session()).await?;
        let refused = || {
            AppError::new(
                ErrorCode::SshProtocol,
                "This account isn't allowed to open a terminal.",
            )
        };
        let (columns, rows) = (size.columns.into(), size.rows.into());
        self.within(channel.request_pty(true, terminal_type, columns, rows, 0, 0, &[]))
            .await?;
        self.accepted(&mut channel, refused).await?;
        self.within(channel.request_shell(true)).await?;
        self.accepted(&mut channel, refused).await?;
        let (reader, writer) = channel.split();
        Ok(shell(reader, writer))
    }

    async fn open_files(&self) -> AppResult<Arc<dyn RemoteFiles>> {
        let mut channel = self.within(self.handle.channel_open_session()).await?;
        self.within(channel.request_subsystem(true, "sftp")).await?;
        let refused = || {
            AppError::new(
                ErrorCode::SftpUnavailable,
                "This server doesn't offer file access over SFTP.",
            )
        };
        self.accepted(&mut channel, refused).await?;
        Ok(Arc::new(
            SftpFiles::start(channel.into_stream(), self.timeout).await?,
        ))
    }

    async fn run_script(&self, script: &str, timeout: Duration) -> AppResult<String> {
        let mut channel = self.open_script().await?;
        let work = async {
            // A server without `sh` closes the channel before reading any of this.
            let _ = channel.data(script.as_bytes()).await;
            let _ = channel.eof().await;
            let mut output = Vec::new();
            loop {
                match channel.wait().await {
                    Some(ChannelMsg::Data { data }) => {
                        output.extend_from_slice(&data);
                        if output.len() > MAX_SCRIPT_OUTPUT_BYTES {
                            return Err(AppError::new(
                                ErrorCode::LimitReached,
                                "The server sent more than Nex Remote can show.",
                            ));
                        }
                    }
                    Some(ChannelMsg::Close) => break,
                    None if self.is_closed() => {
                        return Err(ssh_error(russh::Error::Disconnect));
                    }
                    None => break,
                    Some(_) => {}
                }
            }
            Ok(String::from_utf8_lossy(&output).into_owned())
        };
        let result = tokio::time::timeout(timeout, work)
            .await
            .unwrap_or_else(|_| Err(timed_out()));
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, channel.close()).await;
        result
    }

    async fn start_script(&self, script: &str) -> AppResult<Shell> {
        let mut channel = self.within(self.handle.channel_open_session()).await?;
        // "dumb" keeps colours and cursor movements out of the output.
        self.within(channel.request_pty(true, "dumb", 200, 50, 0, 0, &[]))
            .await?;
        let no_terminal = || AppError::new(ErrorCode::SshProtocol, "There is no terminal.");
        let has_terminal = match self.accepted(&mut channel, no_terminal).await {
            Ok(()) => true,
            Err(error) if error.code == ErrorCode::SshProtocol => false,
            Err(error) => return Err(error),
        };
        self.within(channel.exec(true, as_command(script))).await?;
        self.accepted(&mut channel, commands_refused).await?;
        let (reader, writer) = channel.split();
        if !has_terminal {
            let _ = self.within(writer.eof()).await;
        }
        Ok(shell(reader, writer))
    }

    async fn open_pipe(&self, script: &str) -> AppResult<Shell> {
        let mut channel = self.within(self.handle.channel_open_session()).await?;
        self.within(channel.exec(true, as_command(script))).await?;
        self.accepted(&mut channel, commands_refused).await?;
        let (reader, writer) = channel.split();
        Ok(shell(reader, writer))
    }

    async fn connect_to(&self, host: &str, port: u16) -> AppResult<TunnelStream> {
        use ChannelOpenFailure::*;
        let opening = self
            .handle
            .channel_open_direct_tcpip(host, port.into(), "127.0.0.1", 0);
        match tokio::time::timeout(self.timeout, opening).await {
            Ok(Ok(channel)) => Ok(Box::new(channel.into_stream())),
            Ok(Err(russh::Error::ChannelOpenFailure(AdministrativelyProhibited))) => {
                Err(AppError::new(
                    ErrorCode::TunnelForbidden,
                    "This server doesn't allow tunnels.",
                ))
            }
            Ok(Err(russh::Error::ChannelOpenFailure(ConnectFailed))) | Err(_) => {
                Err(AppError::new(
                    ErrorCode::TunnelRefused,
                    "The server can't reach the target. Check its host and port.",
                ))
            }
            Ok(Err(error)) => Err(ssh_error(error)),
        }
    }

    async fn listen(&self, port: u16) -> AppResult<mpsc::Receiver<TunnelStream>> {
        let abandoned = {
            let forwards = self.forwards();
            forwards.get(&port.into()).map(mpsc::Sender::is_closed)
        };
        match abandoned {
            Some(true) => self.stop_listening(port).await,
            Some(false) => return Err(remote_port_refused()),
            None => {}
        }
        let (sender, receiver) = mpsc::channel(FORWARD_BACKLOG);
        let port = u32::from(port);
        self.forwards().insert(port, sender);
        let listening = self.handle.tcpip_forward(FORWARD_ADDRESS, port);
        let result = match tokio::time::timeout(self.timeout, listening).await {
            Ok(Ok(_)) => return Ok(receiver),
            Ok(Err(russh::Error::RequestDenied)) => Err(remote_port_refused()),
            Ok(Err(error)) => Err(ssh_error(error)),
            Err(_) => Err(timed_out()),
        };
        self.forwards().remove(&port);
        result
    }

    async fn stop_listening(&self, port: u16) {
        let port = u32::from(port);
        if self.forwards().remove(&port).is_some() {
            let stopping = self.handle.cancel_tcpip_forward(FORWARD_ADDRESS, port);
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, stopping).await;
        }
    }

    fn is_closed(&self) -> bool {
        self.closed.is_cancelled() || self.handle.is_closed()
    }

    async fn closed(&self) {
        self.closed.cancelled().await;
    }

    async fn close(&self) {
        let goodbye = async {
            let _ = self
                .handle
                .disconnect(Disconnect::ByApplication, "", "")
                .await;
            self.closed.cancelled().await;
        };
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, goodbye).await;
    }
}

/// Largest piece of output handed on at once.
const MAX_PIECE_BYTES: usize = 32 * 1024;

struct Reader {
    channel: ChannelReadHalf,
    /// Output already received but not handed on. `russh` merges data that arrives while nobody
    /// is reading, so one message can be as large as the whole channel window.
    received: Vec<u8>,
    taken: usize,
}

#[async_trait]
impl ShellReader for Reader {
    async fn next(&mut self) -> Option<ShellEvent> {
        loop {
            if let Some(piece) = self.received[self.taken..].chunks(MAX_PIECE_BYTES).next() {
                self.taken += piece.len();
                return Some(ShellEvent::Output(piece.to_vec()));
            }
            match self.channel.wait().await? {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    (self.received, self.taken) = (data.to_vec(), 0);
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    return Some(ShellEvent::Exit(Some(exit_status)));
                }
                ChannelMsg::ExitSignal { .. } | ChannelMsg::Close => {
                    return Some(ShellEvent::Exit(None));
                }
                _ => {}
            }
        }
    }
}

struct Writer(ChannelWriteHalf<Msg>);

#[async_trait]
impl ShellWriter for Writer {
    async fn write(&self, data: Vec<u8>) -> AppResult<()> {
        self.0.data_bytes(data).await.map_err(ssh_error)
    }

    async fn resize(&self, size: TerminalSize) -> AppResult<()> {
        self.0
            .window_change(size.columns.into(), size.rows.into(), 0, 0)
            .await
            .map_err(ssh_error)
    }

    async fn close(&self) {
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, self.0.close()).await;
    }
}
