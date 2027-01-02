//! A shell in a container, over the WebSocket that Kubernetes offers for `exec`.

use super::{Line, MAX_ANSWER_BYTES, TIMEOUT, bearer, failed, inside::lost};
use crate::{
    application::ports::{
        ApiAnswer, PodShellAnswer, RancherAccess, Shell, ShellEvent, ShellReader, ShellWriter,
        TerminalSize, TunnelStream, VpnLink,
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use reqwest::{StatusCode, header};
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::Mutex,
    time::{Instant, Interval, MissedTickBehavior, interval_at, timeout},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::{client::generate_key, derive_accept_key},
        protocol::{Role, WebSocketConfig},
    },
};

const PROTOCOL: &str = "v4.channel.k8s.io";
const INPUT: u8 = 0;
const OUTPUT: u8 = 1;
const ERRORS: u8 = 2;
/// How the command ended.
const STATUS: u8 = 3;
const SIZE: u8 = 4;
/// A prompt comes at once. A shell that stays silent this long is there as well.
const FIRST_OUTPUT: Duration = Duration::from_secs(4);
/// Proxies drop connections that stay quiet, and a broken one must be noticed.
const PING: Duration = Duration::from_secs(25);
const MAX_UNANSWERED: u8 = 3;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

type Sink = Arc<Mutex<SplitSink<WebSocketStream<TunnelStream>, Message>>>;

/// Kubernetes' `Status`, as far as it says how a command ended.
#[derive(Deserialize)]
struct Status {
    #[serde(default)]
    status: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    details: Option<StatusDetails>,
}

#[derive(Deserialize)]
struct StatusDetails {
    #[serde(default)]
    causes: Vec<StatusCause>,
}

#[derive(Deserialize)]
struct StatusCause {
    #[serde(default)]
    reason: String,
    #[serde(default)]
    message: String,
}

/// The exit code, or `None` when the command never ran or nobody knows.
fn exit_code(status: &[u8]) -> Option<u32> {
    let status: Status = serde_json::from_slice(status).ok()?;
    if status.status == "Success" {
        return Some(0);
    }
    let causes = status.details.map(|details| details.causes);
    let code = causes
        .iter()
        .flatten()
        .find(|cause| cause.reason == "ExitCode")
        .and_then(|cause| cause.message.parse().ok());
    // Some runtimes say it in words only.
    code.or_else(|| status.message.rsplit("exit code ").next()?.parse().ok())
}

pub(super) async fn open(
    line: &Line,
    access: &RancherAccess,
    path: &str,
    size: TerminalSize,
) -> AppResult<PodShellAnswer> {
    let key = generate_key();
    *line.refused() = None;
    let stream = match &access.vpn {
        Some((_, vpn)) => inside(line, access, vpn.as_ref(), path, &key).await?,
        None => outside(line, access, path, &key).await?,
    };
    match stream {
        Ok(stream) => start(stream, size).await,
        Err(refused) => Ok(PodShellAnswer::Refused(refused)),
    }
}

/// A connection that carries a WebSocket, or why there is none.
type Upgrade = Result<TunnelStream, ApiAnswer>;

fn check_upgrade(key: &str, accepted: Option<&[u8]>, protocol: Option<&[u8]>) -> AppResult<()> {
    if accepted == Some(derive_accept_key(key.as_bytes()).as_bytes())
        && protocol == Some(PROTOCOL.as_bytes())
    {
        return Ok(());
    }
    Err(AppError::new(
        ErrorCode::RancherFailed,
        "Something between this computer and Rancher doesn't let terminals through.",
    ))
}

async fn inside(
    line: &Line,
    access: &RancherAccess,
    vpn: &dyn VpnLink,
    path: &str,
    key: &str,
) -> AppResult<Upgrade> {
    let token = bearer(access)?;
    let headers = [
        ("Authorization", token.to_str().map_err(|_| failed())?),
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", key),
        ("Sec-WebSocket-Protocol", PROTOCOL),
    ];
    let mut connection = line.connect(access, vpn).await?;
    let asking = async {
        connection.send("GET", path, &headers, None).await?;
        let mut answer = connection.head().await?;
        if answer.status != 101 {
            connection.body(&mut answer, MAX_ANSWER_BYTES).await?;
        }
        Ok(answer)
    };
    let answer = timeout(TIMEOUT, asking)
        .await
        .unwrap_or_else(|_| Err(std::io::ErrorKind::TimedOut.into()))
        .map_err(|error| lost(&error))?;
    if answer.status != 101 {
        return Ok(Err(ApiAnswer {
            status: answer.status,
            body: answer.body,
        }));
    }
    let says = |name| answer.header(name).map(str::as_bytes);
    check_upgrade(
        key,
        says("sec-websocket-accept"),
        says("sec-websocket-protocol"),
    )?;
    Ok(Ok(Box::new(connection.into_stream())))
}

async fn outside(line: &Line, access: &RancherAccess, path: &str, key: &str) -> AppResult<Upgrade> {
    let answer = line
        .client
        .get(format!("https://{}{path}", access.address.as_str()))
        .header(header::AUTHORIZATION, bearer(access)?)
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_VERSION, "13")
        .header(header::SEC_WEBSOCKET_KEY, key)
        .header(header::SEC_WEBSOCKET_PROTOCOL, PROTOCOL)
        .send()
        .await
        .map_err(|error| line.error(&access.address, &error))?;
    if answer.status() != StatusCode::SWITCHING_PROTOCOLS {
        return line.whole(&access.address, answer).await.map(Err);
    }
    let says = |name| {
        answer
            .headers()
            .get(name)
            .map(header::HeaderValue::as_bytes)
    };
    check_upgrade(
        key,
        says(header::SEC_WEBSOCKET_ACCEPT),
        says(header::SEC_WEBSOCKET_PROTOCOL),
    )?;
    let stream = answer
        .upgrade()
        .await
        .map_err(|error| line.error(&access.address, &error))?;
    Ok(Ok(Box::new(stream)))
}

async fn start(stream: TunnelStream, size: TerminalSize) -> AppResult<PodShellAnswer> {
    let config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE_BYTES));
    let socket = WebSocketStream::from_raw_socket(stream, Role::Client, Some(config)).await;
    let (sink, stream) = socket.split();
    let sink = Arc::new(Mutex::new(sink));
    let writer = PodWriter(sink.clone());
    // A pod without a shell can close this first, and has then said why.
    let _ = writer.resize(size).await;
    let mut reader = PodReader {
        stream,
        sink,
        ping: pings(),
        unanswered: 0,
        first: None,
        ended: false,
    };
    match timeout(FIRST_OUTPUT, reader.receive()).await {
        Err(_) => {}
        Ok(Some(Received::Output(data))) => reader.first = Some(data),
        Ok(Some(Received::Status(status))) => {
            return Ok(PodShellAnswer::Refused(ApiAnswer {
                // It says why in words, and the code in them is the only other sign.
                status: 500,
                body: status,
            }));
        }
        Ok(None) => {
            return Err(AppError::new(
                ErrorCode::RancherUnreachable,
                "The connection to the pod ended before the shell opened.",
            ));
        }
    }
    Ok(PodShellAnswer::Open(Shell {
        reader: Box::new(reader),
        writer: Arc::new(writer),
    }))
}

fn pings() -> Interval {
    let mut ping = interval_at(Instant::now() + PING, PING);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ping
}

enum Received {
    Output(Vec<u8>),
    Status(Vec<u8>),
}

struct PodReader {
    stream: SplitStream<WebSocketStream<TunnelStream>>,
    sink: Sink,
    ping: Interval,
    unanswered: u8,
    first: Option<Vec<u8>>,
    ended: bool,
}

impl PodReader {
    /// `None` once the connection is over, or has gone silent.
    async fn receive(&mut self) -> Option<Received> {
        loop {
            let message = tokio::select! {
                biased;
                message = self.stream.next() => message?.ok()?,
                _ = self.ping.tick() => {
                    if self.unanswered == MAX_UNANSWERED {
                        return None;
                    }
                    self.unanswered += 1;
                    // A line that takes nothing any more must not keep this from being noticed.
                    let ping = async {
                        self.sink.lock().await.send(Message::Ping(Vec::new().into())).await
                    };
                    let _ = timeout(CLOSE_TIMEOUT, ping).await;
                    continue;
                }
            };
            self.unanswered = 0;
            let data = match message {
                Message::Binary(data) => data,
                Message::Close(_) => return None,
                _ => continue,
            };
            match data.split_first() {
                // Kubernetes opens every channel with an empty message.
                Some((_, [])) | None => {}
                Some((&(OUTPUT | ERRORS), data)) => return Some(Received::Output(data.to_vec())),
                Some((&STATUS, status)) => return Some(Received::Status(status.to_vec())),
                Some(_) => {}
            }
        }
    }
}

#[async_trait]
impl ShellReader for PodReader {
    async fn next(&mut self) -> Option<ShellEvent> {
        if let Some(data) = self.first.take() {
            return Some(ShellEvent::Output(data));
        }
        if self.ended {
            return None;
        }
        match self.receive().await? {
            Received::Output(data) => Some(ShellEvent::Output(data)),
            Received::Status(status) => {
                // Nothing comes after it, and not every server closes the connection.
                self.ended = true;
                Some(ShellEvent::Exit(exit_code(&status)))
            }
        }
    }
}

struct PodWriter(Sink);

impl PodWriter {
    async fn send(&self, channel: u8, data: &[u8]) -> AppResult<()> {
        let mut message = Vec::with_capacity(data.len() + 1);
        message.push(channel);
        message.extend_from_slice(data);
        let mut sink = self.0.lock().await;
        sink.send(Message::Binary(message.into()))
            .await
            .map_err(|_| {
                AppError::new(
                    ErrorCode::RancherUnreachable,
                    "The connection to the pod was lost.",
                )
            })
    }
}

#[async_trait]
impl ShellWriter for PodWriter {
    async fn write(&self, data: Vec<u8>) -> AppResult<()> {
        self.send(INPUT, &data).await
    }

    async fn resize(&self, size: TerminalSize) -> AppResult<()> {
        let size = serde_json::json!({ "Width": size.columns, "Height": size.rows });
        let size = serde_json::to_vec(&size).map_err(|_| failed())?;
        self.send(SIZE, &size).await
    }

    async fn close(&self) {
        let goodbye = async {
            let mut sink = self.0.lock().await;
            // Closing the connection alone leaves the shell running in the container.
            let _ = sink
                .send(Message::Binary(vec![INPUT, 0x03, 0x04].into()))
                .await;
            let _ = sink.close().await;
        };
        let _ = timeout(CLOSE_TIMEOUT, goodbye).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_how_a_shell_ended() {
        let code = |json: &str| exit_code(json.as_bytes());
        assert_eq!(code(r#"{"status":"Success"}"#), Some(0));
        let failed = r#"{"status":"Failure","reason":"NonZeroExitCode",
            "message":"command terminated with non-zero exit code: exit code 3",
            "details":{"causes":[{"reason":"ExitCode","message":"3"}]}}"#;
        assert_eq!(code(failed), Some(3));
        let in_words = r#"{"status":"Failure","message":"command terminated with exit code 137"}"#;
        assert_eq!(code(in_words), Some(137));
        assert_eq!(code(r#"{"status":"Failure","message":"gone"}"#), None);
        assert_eq!(code("not json"), None);
    }
}
