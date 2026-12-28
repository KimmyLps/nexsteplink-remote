use super::{connector::Handler, sftp::SftpFiles, ssh_error, timed_out};
use crate::{
    application::ports::{
        RemoteFiles, Shell, ShellEvent, ShellReader, ShellWriter, SshTransport, TerminalSize,
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use russh::{
    Channel, ChannelMsg, ChannelReadHalf, ChannelWriteHalf, Disconnect,
    client::{Handle, Msg},
};
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SCRIPT_OUTPUT_BYTES: usize = 8 * 1024 * 1024;

pub(super) struct RusshTransport {
    handle: Handle<Handler>,
    closed: CancellationToken,
    timeout: Duration,
}

impl RusshTransport {
    pub(super) fn new(
        handle: Handle<Handler>,
        closed: CancellationToken,
        timeout: Duration,
    ) -> Self {
        Self {
            handle,
            closed,
            timeout,
        }
    }

    async fn within<T>(&self, call: impl Future<Output = Result<T, russh::Error>>) -> AppResult<T> {
        tokio::time::timeout(self.timeout, call)
            .await
            .map_err(|_| timed_out())?
            .map_err(ssh_error)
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
        Ok(Shell {
            reader: Box::new(Reader {
                channel: reader,
                received: Vec::new(),
                taken: 0,
            }),
            writer: Arc::new(Writer(writer)),
        })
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
        let mut channel = self.within(self.handle.channel_open_session()).await?;
        self.within(channel.exec(true, "/bin/sh")).await?;
        let refused = || {
            AppError::new(
                ErrorCode::SshProtocol,
                "This account isn't allowed to run commands.",
            )
        };
        self.accepted(&mut channel, refused).await?;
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
