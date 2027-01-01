//! Terminals that go on at the server when the connection drops or the app closes, through a
//! tmux of the app's own. Its control mode hands on exactly what the programs print.

use super::connections::{ConnectionService, lock};
use crate::{
    application::ports::{
        LeftWorkRepository, Shell, ShellEvent, ShellReader, ShellWriter, SshTransport, TerminalSize,
    },
    domain::{
        ids::{KeptId, ServerId},
        kept::{
            self, ControlEvent, ControlReader, Ending, KeepCheck, Keeping, LeftWork, label_of,
            session_name,
        },
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use serde::Deserialize;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use ts_rs::TS;

const KEPT: &str = include_str!("scripts/kept.sh");
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_HISTORY: u32 = 50_000;
/// How many seconds tmux may be behind before it skips to the newest output.
const BEHIND: u32 = 3;

#[derive(Debug, Clone, Copy, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeepRequest {
    /// The one to go back to, or to begin under this name.
    pub id: KeptId,
    /// Lines to keep that scrolled off the screen.
    pub history: u32,
}

pub struct KeptService {
    pub connections: Arc<ConnectionService>,
    pub left: Arc<dyn LeftWorkRepository>,
}

impl KeptService {
    async fn run(&self, server_id: ServerId, script: &str) -> AppResult<String> {
        let connection = self.connections.acquire_quietly(server_id).await?;
        connection.transport.run_script(script, TIMEOUT).await
    }

    /// Whether a server can keep work. Signs in with what is saved, and asks nothing.
    pub async fn check(&self, server_id: ServerId) -> AppResult<KeepCheck> {
        let script = format!("{KEPT}check\n");
        Ok(kept::read_check(&self.run(server_id, &script).await?))
    }

    pub async fn list(&self, server_id: ServerId) -> AppResult<Vec<LeftWork>> {
        let script = format!("{KEPT}list\n");
        let all = kept::read_list(&self.run(server_id, &script).await?);
        let is_left = all.iter().any(|one| !one.is_attached);
        self.left.mark(server_id, is_left).await?;
        Ok(all)
    }

    /// Servers that had such work when the app last looked.
    pub async fn servers(&self) -> AppResult<Vec<ServerId>> {
        self.left.list().await
    }

    pub async fn mark(&self, server_id: ServerId) -> AppResult<()> {
        self.left.mark(server_id, true).await
    }

    pub async fn stop(&self, server_id: ServerId, id: KeptId) -> AppResult<()> {
        self.run(server_id, &ending_script(id, &Ending::Stop))
            .await?;
        Ok(())
    }
}

fn named(id: KeptId) -> String {
    format!("name={}\n", session_name(id))
}

fn ending_script(id: KeptId, ending: &Ending) -> String {
    let call = match ending {
        Ending::Idle => "stop_idle".into(),
        Ending::Stop => "stop".into(),
        Ending::Leave(command) => format!("text={}\nlabel", label_of(command)),
    };
    format!("{}{KEPT}{call}\n", named(id))
}

/// Does to a terminal what closing it should. A server that is gone keeps it as it is.
pub(super) async fn end(transport: &dyn SshTransport, id: KeptId, ending: &Ending) {
    let _ = transport
        .run_script(&ending_script(id, ending), TIMEOUT)
        .await;
}

/// Opens a terminal that is kept, or says why this server can't.
pub(super) async fn open(
    transport: &dyn SshTransport,
    request: KeepRequest,
    terminal_type: &str,
    size: TerminalSize,
) -> AppResult<(Keeping, Option<Shell>)> {
    let history = request.history.min(MAX_HISTORY);
    let terminal: String = terminal_type
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "-+._".contains(*c))
        .collect();
    let script = format!(
        "{}terminal={terminal}\ncolumns={}\nrows={}\nhistory={history}\n{KEPT}open\n",
        named(request.id),
        size.columns.max(1),
        size.rows.max(1),
    );
    let Shell { mut reader, writer } = transport.open_pipe(&script).await?;
    let first = tokio::time::timeout(TIMEOUT, first_line(reader.as_mut()))
        .await
        .map_err(|_| AppError::new(ErrorCode::SshTimeout, "The server took too long to answer."))?;
    let Some((answer, rest)) = first else {
        writer.close().await;
        return Ok((Keeping::Failed, None));
    };
    let (word, version) = answer.split_once(' ').unwrap_or((&answer, ""));
    let keeping = match word {
        "new" => Keeping::New,
        "brief" => Keeping::Brief,
        "back" => Keeping::Back,
        "none" => Keeping::NoTmux,
        "old" => Keeping::OldTmux,
        _ => Keeping::Failed,
    };
    if !matches!(keeping, Keeping::New | Keeping::Brief | Keeping::Back) {
        writer.close().await;
        return Ok((keeping, None));
    }
    let writer = Arc::new(Writer {
        channel: writer,
        sends_bytes: kept::sends_bytes(version),
        size: Mutex::new(size),
    });
    let mut begin = resizing(size);
    if kept::can_pause(version) {
        begin += &format!("refresh-client -f pause-after={BEHIND}\n");
    }
    begin += &kept::ask_for_snapshot(history);
    writer.channel.write(begin.into_bytes()).await?;
    let mut control = ControlReader::new(keeping == Keeping::Back);
    let waiting = control.read(&rest).into();
    let reader = Reader {
        channel: reader,
        writer: writer.clone(),
        control,
        waiting,
        to_send: None,
        history,
        exit: None,
        has_ended: false,
    };
    let shell = Shell {
        reader: Box::new(reader),
        writer,
    };
    Ok((keeping, Some(shell)))
}

/// The script's own answer and what came after it. The account's shell may print things before.
async fn first_line(reader: &mut dyn ShellReader) -> Option<(String, Vec<u8>)> {
    let mut received = Vec::new();
    while let Some(event) = reader.next().await {
        // A server may say how the script ended before it hands on what the script said.
        let ShellEvent::Output(data) = event else {
            continue;
        };
        received.extend(data);
        while let Some(end) = received.iter().position(|&byte| byte == b'\n') {
            let rest = received.split_off(end + 1);
            let line = String::from_utf8_lossy(&received).trim().to_owned();
            received = rest;
            if let Some(answer) = line.strip_prefix("NEX ") {
                return Some((answer.to_owned(), received));
            }
        }
    }
    None
}

fn resizing(size: TerminalSize) -> String {
    format!(
        "refresh-client -C {},{}\n",
        size.columns.max(1),
        size.rows.max(1)
    )
}

struct Writer {
    channel: Arc<dyn ShellWriter>,
    sends_bytes: bool,
    size: Mutex<TerminalSize>,
}

#[async_trait]
impl ShellWriter for Writer {
    async fn write(&self, data: Vec<u8>) -> AppResult<()> {
        let keys = kept::typing(&data, self.sends_bytes);
        self.channel.write(keys.into_bytes()).await
    }

    async fn resize(&self, size: TerminalSize) -> AppResult<()> {
        if std::mem::replace(&mut *lock(&self.size), size) == size {
            return Ok(());
        }
        self.channel.write(resizing(size).into_bytes()).await
    }

    async fn close(&self) {
        self.channel.close().await;
    }
}

struct Reader {
    channel: Box<dyn ShellReader>,
    writer: Arc<Writer>,
    control: ControlReader,
    waiting: std::collections::VecDeque<ControlEvent>,
    /// Kept until it is sent, because reading can be given up at any point.
    to_send: Option<String>,
    history: u32,
    /// How tmux ended. What it said last can still follow.
    exit: Option<u32>,
    has_ended: bool,
}

#[async_trait]
impl ShellReader for Reader {
    async fn next(&mut self) -> Option<ShellEvent> {
        loop {
            if let Some(command) = &self.to_send {
                let _ = self.writer.channel.write(command.clone().into()).await;
                self.to_send = None;
            }
            match self.waiting.pop_front() {
                Some(ControlEvent::Output(data)) => return Some(ShellEvent::Output(data)),
                Some(ControlEvent::Snapshot(snapshot)) => {
                    return Some(ShellEvent::Snapshot(snapshot));
                }
                Some(ControlEvent::Paused(pane)) => {
                    self.to_send = Some(format!(
                        "refresh-client -A '{pane}:continue'\n{}",
                        kept::ask_for_snapshot(self.history)
                    ));
                    continue;
                }
                // The work goes on, so this counts as a lost connection.
                Some(ControlEvent::Detached) => return None,
                Some(ControlEvent::Ended) => {
                    self.has_ended = true;
                    return Some(ShellEvent::Exit(None));
                }
                None => {}
            }
            if self.has_ended {
                return None;
            }
            match self.channel.next().await {
                Some(ShellEvent::Output(data)) => self.waiting.extend(self.control.read(&data)),
                Some(ShellEvent::Exit(Some(code))) => self.exit = Some(code),
                Some(ShellEvent::Snapshot(_)) => {}
                // Older versions leave without a word when the terminal ends.
                Some(ShellEvent::Exit(None)) | None if self.exit == Some(0) => {
                    self.waiting.push_back(ControlEvent::Ended);
                }
                Some(ShellEvent::Exit(None)) | None => return None,
            }
        }
    }
}
