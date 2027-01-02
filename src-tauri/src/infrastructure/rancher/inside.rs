//! The same requests through a VPN that exists in the app only, where the usual client can't go.

use super::{CONNECT_TIMEOUT, Line, MAX_ANSWER_BYTES, TIMEOUT, failed};
use crate::{
    application::ports::{ApiAnswer, RancherAccess, TunnelStream, VpnLink},
    domain::rancher::RancherAddress,
    error::{AppError, AppResult, ErrorCode},
    infrastructure::http::{Answer, Http},
};
use rustls::pki_types::ServerName;
use std::{
    io,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio::time::timeout;
use tokio_rustls::{TlsConnector, client::TlsStream};

/// Servers close connections that stay quiet longer.
const IDLE: Duration = Duration::from_secs(50);
const MAX_IDLE: usize = 6;

pub(super) type Connection = Http<TlsStream<TunnelStream>>;

/// Connections that wait for the next request.
#[derive(Default)]
pub(super) struct Idle(Mutex<Vec<(Instant, Connection)>>);

impl Idle {
    fn take(&self) -> Option<Connection> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(since, _)| since.elapsed() < IDLE);
        all.pop().map(|(_, connection)| connection)
    }

    fn put(&self, connection: Connection) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if connection.is_reusable() && all.len() < MAX_IDLE {
            all.push((Instant::now(), connection));
        }
    }
}

fn place(address: &RancherAddress) -> (&str, u16) {
    let text = address.as_str();
    match text.rsplit_once(':') {
        Some((host, port)) if !port.ends_with(']') => match port.parse() {
            Ok(port) => (host, port),
            Err(_) => (text, 443),
        },
        _ => (text, 443),
    }
}

fn unreachable(text: &str) -> AppError {
    AppError::new(ErrorCode::RancherUnreachable, text)
}

pub(super) fn lost(error: &io::Error) -> AppError {
    tracing::debug!(kind = ?error.kind(), "a request through a VPN failed");
    match error.kind() {
        io::ErrorKind::FileTooLarge => AppError::new(
            ErrorCode::LimitReached,
            "Rancher sent more than Nex Remote can show.",
        ),
        _ => unreachable("The connection to Rancher broke off."),
    }
}

impl Line {
    /// A new connection with the certificate checked.
    pub(super) async fn connect(
        &self,
        access: &RancherAccess,
        vpn: &dyn VpnLink,
    ) -> AppResult<Connection> {
        let (host, port) = place(&access.address);
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let opening = async {
            let stream = vpn
                .open(host, port)
                .await
                .map_err(|error| match error.code {
                    ErrorCode::SshDnsFailed | ErrorCode::SshTimeout | ErrorCode::SshUnreachable => {
                        unreachable("Rancher can't be reached through this VPN.")
                    }
                    _ => error,
                })?;
            let name = ServerName::try_from(host.to_owned()).map_err(|_| failed())?;
            TlsConnector::from(self.tls.clone())
                .connect(name, stream)
                .await
                .map_err(|_| match self.refused().clone() {
                    Some(presented) => self.unknown(&access.address, presented),
                    None => unreachable("Rancher can't be reached through this VPN."),
                })
        };
        let stream = timeout(CONNECT_TIMEOUT, opening)
            .await
            .map_err(|_| unreachable("Rancher took too long to answer."))??;
        let host = access.address.as_str().to_owned();
        Ok(Http::new(stream, host, "Nex-Remote"))
    }

    pub(super) async fn call_inside(
        &self,
        access: &RancherAccess,
        vpn: &dyn VpnLink,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> AppResult<ApiAnswer> {
        let ask = async |connection: &mut Connection| -> io::Result<Answer> {
            connection.send(method, path, headers, body).await?;
            connection.answer(MAX_ANSWER_BYTES).await
        };
        let work = async {
            // One that waited may have been closed meanwhile. Only asking again is harmless then.
            if method == "GET"
                && let Some(mut connection) = self.idle.take()
                && let Ok(answer) = ask(&mut connection).await
            {
                return Ok((answer, connection));
            }
            let mut connection = self.connect(access, vpn).await?;
            let answer = ask(&mut connection).await.map_err(|error| lost(&error))?;
            Ok((answer, connection))
        };
        let (answer, connection) = timeout(TIMEOUT, work)
            .await
            .map_err(|_| unreachable("Rancher took too long to answer."))??;
        self.idle.put(connection);
        Ok(ApiAnswer {
            status: answer.status,
            body: answer.body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_taken_apart() {
        for (text, host, port) in [
            ("rancher.example.com", "rancher.example.com", 443),
            ("rancher.example.com:8443", "rancher.example.com", 8443),
            ("10.20.0.5:444", "10.20.0.5", 444),
        ] {
            let address = RancherAddress::parse(text).unwrap();
            assert_eq!(place(&address), (host, port), "{text}");
        }
    }
}
