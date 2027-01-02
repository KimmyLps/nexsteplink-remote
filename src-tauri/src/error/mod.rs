//! Stable, library-independent errors shared by every layer.

use crate::domain::ids::{PendingKeyId, ServerId, VpnId};
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[ts(export)]
pub enum ErrorCode {
    ValidationFailed,
    NotFound,
    Conflict,
    LimitReached,
    Cancelled,
    ShuttingDown,
    Internal,
    SshDnsFailed,
    SshTimeout,
    SshUnreachable,
    SshHostKeyUnknown,
    SshHostKeyChanged,
    SshHostKeyRevoked,
    SshCredentialRequired,
    SshAuthFailed,
    SshKeyUnreadable,
    SshAgentUnavailable,
    SshProtocol,
    SshConnectionLost,
    /// The jump server doesn't allow connections through it.
    SshJumpRefused,
    SftpPermissionDenied,
    SftpNotFound,
    SftpUnavailable,
    SftpFailed,
    EditTooBig,
    /// Not UTF-8, or lines that end in more than one way.
    EditNotText,
    /// The account that is signed in may not read the file.
    EditNeedsRoot,
    EditFailed,
    SudoPasswordNeeded,
    SudoPasswordWrong,
    /// `sudo` isn't there, or the account may not use it.
    SudoRefused,
    NginxFailed,
    TransferInterrupted,
    TransferIncomplete,
    LocalFileFailed,
    MonitoringUnsupported,
    DockerFailed,
    TunnelPortInUse,
    TunnelRefused,
    /// The server's settings don't allow connections through it.
    TunnelForbidden,
    SyncChanged,
    RancherUnreachable,
    /// The certificate isn't one this computer or the user has accepted.
    RancherCertificate,
    /// Expired, deleted or mistyped.
    RancherTokenRejected,
    /// There is no token to use.
    RancherTokenRequired,
    RancherForbidden,
    /// The workload runs something else than the user was shown.
    RancherChanged,
    RancherFailed,
    /// The image holds no shell.
    PodShellMissing,
    PodNotRunning,
    /// The pod was deleted or replaced.
    PodGone,
    /// Files in the code folder have changes nobody committed.
    ReleaseDirty,
    ReleaseCommandFailed,
    ReleaseTagExists,
    /// This environment has had a release with this tag.
    ReleaseTagUsed,
    ReleaseImageMissing,
    /// The registry couldn't be asked whether a tag is taken.
    ReleaseUnchecked,
    /// Pods of the new version don't start.
    ReleaseRolloutFailed,
    /// Changing to the account that does the work didn't succeed.
    ReleaseSwitchFailed,
    /// Something has to be typed first, and no run is there to ask for it.
    ReleaseLoginNeeded,
    /// The setup came from a backup file, and nobody has read its commands here.
    ReleaseReviewNeeded,
    /// Another run works in the same folder.
    ReleaseFolderBusy,
    ImportUnreadable,
    /// The token or link of a team chat no longer works.
    ChatRefused,
    ChatPlaceMissing,
    ChatLimit,
    ChatUnreachable,
    /// Another program already receives what is sent to the Telegram bot.
    ChatBotBusy,
    /// An Office 365 connector link, which Microsoft has turned off.
    ChatLinkRetired,
    ChatFailed,
    /// The VPN that this goes through was deleted. Nothing goes around it.
    VpnGone,
    /// The VPN is off and only the user can sign in to it.
    VpnSignInNeeded,
    /// The user has just turned it off, so programs don't turn it on again at once.
    VpnOff,
    VpnUnreachable,
    /// The certificate isn't one this computer or the user has accepted, or isn't the gateway's.
    VpnCertificate,
    /// Nobody that the file names has signed the certificate.
    VpnCertificateIssuer,
    /// It belongs to another gateway than the one in the file.
    VpnCertificateName,
    /// It has run out, or isn't valid yet.
    VpnCertificateDate,
    /// It isn't meant for a gateway.
    VpnCertificatePurpose,
    /// It is signed in a way that is no longer safe.
    VpnCertificateWeak,
    /// The gateway turned the account away after it signed in.
    VpnRefused,
    VpnNoSsl,
    /// The gateway wants a new sign-in.
    VpnExpired,
    /// The file or the pre-shared key isn't on this computer.
    VpnKeyMissing,
    VpnSharedKey,
    /// The gateway and the app have no way to protect the data in common.
    VpnProposal,
    /// Only a FortiClient that the organisation manages is let in.
    VpnClientRequired,
    /// The address isn't one that this VPN leads to.
    VpnNoRoute,
    VpnFailed,
    /// Neither Edge nor Chrome is on this computer.
    BrowserMissing,
    DbBusy,
    DbFailed,
    BackupInvalid,
    /// The passphrase is wrong, or the file was changed.
    BackupPassphrase,
    VaultAccessDenied,
    VaultUnavailable,
}

impl ErrorCode {
    fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::SshDnsFailed
                | Self::SshTimeout
                | Self::SshUnreachable
                | Self::SshConnectionLost
                | Self::DbBusy
                | Self::RancherUnreachable
                | Self::ChatUnreachable
                | Self::VpnUnreachable
        )
    }

    /// The same identifier the frontend receives, for storage in history rows.
    pub fn as_string(self) -> String {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::String(code)) => code,
            _ => "INTERNAL".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CredentialKind {
    Password,
    Passphrase,
}

/// Data the UI needs to help the user recover. Never contains secrets.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ErrorDetails {
    HostKey {
        /// Present only for an unknown key. A changed one can't be accepted from the prompt:
        /// the user has to revoke the old key first.
        pending_id: Option<PendingKeyId>,
        hostname: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        trusted_fingerprints: Vec<String>,
    },
    Credential {
        credential: CredentialKind,
    },
    /// A port on this computer that is free right now, to use instead of the one asked for.
    FreePort {
        port: u16,
    },
    /// What Rancher presented, for the user to compare.
    Certificate {
        host: String,
        fingerprint: String,
        issuer: String,
        valid_until: Option<String>,
        /// Another certificate was accepted here before.
        changed: bool,
    },
    ExitCode {
        code: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, TS)]
#[error("{message}")]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    /// Trying the same thing again may work without changing anything.
    pub retryable: bool,
    pub details: Option<Box<ErrorDetails>>,
    /// The jump server this is about. Missing when it is about the server that was asked for.
    pub jump_server_id: Option<ServerId>,
    /// The VPN this is about, when it is one.
    pub vpn_id: Option<VpnId>,
}

pub type AppResult<T> = Result<T, AppError>;

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retryable: code.is_retryable(),
            details: None,
            jump_server_id: None,
            vpn_id: None,
        }
    }

    pub fn with_details(mut self, details: ErrorDetails) -> Self {
        self.details = Some(Box::new(details));
        self
    }

    pub fn validation(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ValidationFailed, message)
    }

    pub fn not_found(what: &str) -> Self {
        Self::new(
            ErrorCode::NotFound,
            format!("This {what} no longer exists."),
        )
    }

    pub fn cancelled() -> Self {
        Self::new(ErrorCode::Cancelled, "Cancelled.")
    }

    pub fn internal() -> Self {
        Self::new(
            ErrorCode::Internal,
            "Something went wrong inside Nex Remote.",
        )
    }

    pub fn credential_required(credential: CredentialKind) -> Self {
        let message = match credential {
            CredentialKind::Password => "Enter the password for this server.",
            CredentialKind::Passphrase => "Enter the passphrase for this private key.",
        };
        Self::new(ErrorCode::SshCredentialRequired, message)
            .with_details(ErrorDetails::Credential { credential })
    }
}
