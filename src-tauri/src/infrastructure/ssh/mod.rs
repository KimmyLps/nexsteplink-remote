//! `russh` adapter. No type from the library leaves this module.

mod auth;
mod connector;
mod sftp;
mod transport;

pub use connector::RusshConnector;

use crate::error::{AppError, ErrorCode};

pub(crate) fn ssh_error(error: russh::Error) -> AppError {
    use russh::Error::*;
    tracing::debug!(%error, "ssh operation failed");
    let (code, message) = match error {
        ConnectionTimeout | KeepaliveTimeout | InactivityTimeout | Elapsed(_) => {
            (ErrorCode::SshTimeout, "The server stopped responding.")
        }
        Disconnect | HUP | SendError | RecvError | IO(_) | Join(_) => (
            ErrorCode::SshConnectionLost,
            "The connection to the server was lost.",
        ),
        NoCommonAlgo { .. } => (
            ErrorCode::SshProtocol,
            "This server only supports encryption methods that are no longer safe to use.",
        ),
        ChannelOpenFailure(_) => (
            ErrorCode::LimitReached,
            "The server refused another session. Close one and try again.",
        ),
        _ => (
            ErrorCode::SshProtocol,
            "The server's SSH service answered in an unexpected way.",
        ),
    };
    AppError::new(code, message)
}

pub(crate) fn timed_out() -> AppError {
    AppError::new(
        ErrorCode::SshTimeout,
        "The server took too long to respond.",
    )
}
