use crate::{
    application::ports::{
        RemoteEntry, RemoteFiles, RemoteKind, RemoteReader, RemoteStat, RemoteWriter, WriteMode,
    },
    domain::path::join_remote,
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use russh_sftp::{
    client::{Config, SftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, SftpString, StatusCode},
};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

const MAX_ENTRIES: usize = 50_000;

pub(super) struct SftpFiles(SftpSession);

impl SftpFiles {
    pub(super) async fn start<S>(stream: S, timeout: Duration) -> AppResult<Self>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let config = Config {
            request_timeout_secs: timeout.as_secs().max(10),
            ..Config::default()
        };
        SftpSession::new_with_config(stream, config)
            .await
            .map(Self)
            .map_err(sftp_error)
    }

    /// Follows a link to learn whether it leads to a folder. A broken link leads nowhere.
    async fn leads_to_directory(&self, path: &str) -> bool {
        self.0
            .metadata(path)
            .await
            .is_ok_and(|target| target.file_type().is_dir())
    }
}

fn sftp_error(error: Error) -> AppError {
    tracing::debug!(%error, "sftp operation failed");
    let (code, message) = match error {
        Error::Status(status) => match status.status_code {
            StatusCode::PermissionDenied => (
                ErrorCode::SftpPermissionDenied,
                "This account doesn't have permission to do that.",
            ),
            StatusCode::NoSuchFile => (
                ErrorCode::SftpNotFound,
                "This file or folder is no longer on the server.",
            ),
            StatusCode::NoConnection | StatusCode::ConnectionLost => (
                ErrorCode::SshConnectionLost,
                "The connection to the server was lost.",
            ),
            _ => (ErrorCode::SftpFailed, "The server couldn't do that."),
        },
        Error::Timeout => (
            ErrorCode::SshTimeout,
            "The server took too long to respond.",
        ),
        Error::IO(_) | Error::UnexpectedBehavior(_) => (
            ErrorCode::SshConnectionLost,
            "The connection to the server was lost.",
        ),
        _ => (
            ErrorCode::SftpFailed,
            "The server answered in an unexpected way.",
        ),
    };
    AppError::new(code, message)
}

fn modified_at(attributes: &FileAttributes) -> Option<i64> {
    attributes.mtime.map(|seconds| i64::from(seconds) * 1000)
}

fn entry(name: &SftpString, attributes: &FileAttributes) -> RemoteEntry {
    let file_type = attributes.file_type();
    let kind = if file_type.is_dir() {
        RemoteKind::Directory
    } else if file_type.is_symlink() {
        RemoteKind::Symlink
    } else if file_type.is_file() {
        RemoteKind::File
    } else {
        RemoteKind::Other
    };
    RemoteEntry {
        name: name.to_string_lossy().into_owned(),
        kind,
        opens_as_directory: kind == RemoteKind::Directory,
        size: attributes.size,
        modified_at: modified_at(attributes),
        permissions: attributes.permissions.map(|mode| mode & 0o7777),
        owner: attributes
            .user
            .clone()
            .or_else(|| attributes.uid.map(|uid| uid.to_string())),
        unsupported_name: name.to_str().is_err(),
    }
}

#[async_trait]
impl RemoteFiles for SftpFiles {
    async fn home(&self) -> AppResult<String> {
        let path = self.0.canonicalize(".").await.map_err(sftp_error)?;
        Ok(path.to_string_lossy().into_owned())
    }

    async fn list(&self, path: &str) -> AppResult<Vec<RemoteEntry>> {
        let listing = self.0.read_dir(path).await.map_err(sftp_error)?;
        let mut entries: Vec<_> = listing
            .take(MAX_ENTRIES)
            .map(|item| entry(&item.file_name(), &item.metadata()))
            .collect();
        for item in entries
            .iter_mut()
            .filter(|item| item.kind == RemoteKind::Symlink && !item.unsupported_name)
        {
            item.opens_as_directory = self
                .leads_to_directory(&join_remote(path, &item.name)?)
                .await;
        }
        Ok(entries)
    }

    async fn stat(&self, path: &str) -> AppResult<Option<RemoteStat>> {
        let found = match self.0.metadata(path).await {
            // A broken link still occupies the name.
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => {
                self.0.symlink_metadata(path).await
            }
            result => result,
        };
        match found {
            Ok(attributes) => Ok(Some(RemoteStat {
                is_directory: attributes.file_type().is_dir(),
                size: attributes.size,
                modified_at: modified_at(&attributes),
                permissions: attributes.permissions.map(|mode| mode & 0o7777),
            })),
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(error) => Err(sftp_error(error)),
        }
    }

    async fn create_dir(&self, path: &str) -> AppResult<()> {
        if self.stat(path).await?.is_some() {
            return Err(name_taken());
        }
        self.0.create_dir(path).await.map_err(sftp_error)
    }

    async fn rename(&self, from: &str, to: &str) -> AppResult<()> {
        // SFTP v3 leaves it to the server whether a rename may replace a file.
        if self.stat(to).await?.is_some() {
            return Err(name_taken());
        }
        self.0.rename(from, to).await.map_err(sftp_error)
    }

    async fn replace(&self, from: &str, to: &str) -> AppResult<()> {
        if self.0.posix_rename(from, to).await.map_err(sftp_error)? {
            return Ok(());
        }
        // Without the extension there is a moment when neither name exists.
        match self.0.remove_file(to).await {
            Err(Error::Status(status)) if status.status_code == StatusCode::NoSuchFile => {}
            result => result.map_err(sftp_error)?,
        }
        self.0.rename(from, to).await.map_err(sftp_error)
    }

    async fn set_attributes(
        &self,
        path: &str,
        modified_at: i64,
        permissions: Option<u32>,
    ) -> AppResult<()> {
        let mut attributes = FileAttributes::empty();
        let seconds = u32::try_from(modified_at.div_euclid(1000)).ok();
        attributes.mtime = seconds;
        attributes.atime = seconds;
        attributes.permissions = permissions;
        self.0
            .set_metadata(path, attributes)
            .await
            .map_err(sftp_error)
    }

    async fn remove_file(&self, path: &str) -> AppResult<()> {
        self.0.remove_file(path).await.map_err(sftp_error)
    }

    async fn remove_dir(&self, path: &str) -> AppResult<()> {
        match self.0.remove_dir(path).await {
            // Servers report a folder with contents as a plain failure.
            Err(Error::Status(status)) if status.status_code == StatusCode::Failure => {
                Err(AppError::new(
                    ErrorCode::SftpFailed,
                    "The folder couldn't be deleted. Only empty folders can be deleted.",
                ))
            }
            result => result.map_err(sftp_error),
        }
    }

    async fn open_read(&self, path: &str) -> AppResult<RemoteReader> {
        Ok(Box::new(self.0.open(path).await.map_err(sftp_error)?))
    }

    async fn open_write(&self, path: &str, mode: WriteMode) -> AppResult<RemoteWriter> {
        let flags = match mode {
            WriteMode::CreateNew => OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
            WriteMode::Overwrite => OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE,
        };
        Ok(Box::new(
            self.0
                .open_with_flags(path, flags)
                .await
                .map_err(sftp_error)?,
        ))
    }

    async fn close(&self) {
        let _ = self.0.close().await;
    }
}

fn name_taken() -> AppError {
    AppError::new(
        ErrorCode::Conflict,
        "Something with this name already exists here.",
    )
}
