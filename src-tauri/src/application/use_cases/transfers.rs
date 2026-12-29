//! Uploads and downloads. Each job is one tracked task that owns its files until it ends.

use super::{connections::lock, sessions::FileAccess};
use crate::{
    application::{config::CoreConfig, lifecycle::Lifecycle, ports::*},
    domain::{
        ids::TransferId,
        now_ms,
        path::{join_remote, local_name, numbered_name, remote_path, split_remote},
        transfer::*,
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{Semaphore, SemaphorePermit, oneshot, watch},
};
use tokio_util::sync::CancellationToken;

pub(super) const BUFFER_BYTES: usize = 256 * 1024;
pub(super) const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const MAX_NUMBERED_NAMES: u32 = 1000;

struct Active {
    job: TransferJob,
    cancel: CancellationToken,
    decision: Option<oneshot::Sender<ConflictChoice>>,
    paused: watch::Sender<bool>,
}

pub struct TransferService {
    repository: Arc<dyn TransferRepository>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    slots: Semaphore,
    max_queued: usize,
    active: Mutex<HashMap<TransferId, Active>>,
}

/// Why a job stopped early.
enum Stop {
    Cancelled,
    Skipped,
    Failed(AppError),
}

impl From<AppError> for Stop {
    fn from(error: AppError) -> Self {
        Self::Failed(error)
    }
}

/// Where a job writes once any conflict is settled.
enum Target<P> {
    /// Written beside the target under a temporary name, then renamed.
    New(P),
    Overwrite(P),
}

impl TransferService {
    pub fn new(
        repository: Arc<dyn TransferRepository>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
        config: &CoreConfig,
    ) -> Arc<Self> {
        Arc::new(Self {
            repository,
            events,
            lifecycle,
            slots: Semaphore::new(config.max_transfers),
            max_queued: config.max_queued_transfers,
            active: Mutex::default(),
        })
    }

    /// Queues local files, chosen by the user in a native dialog, for upload into `remote_dir`.
    pub async fn upload(
        self: &Arc<Self>,
        access: FileAccess,
        remote_dir: &str,
        files: Vec<PathBuf>,
    ) -> AppResult<()> {
        let dir = remote_path(remote_dir)?;
        let mut jobs = Vec::with_capacity(files.len());
        for file in files {
            let name = file.file_name().and_then(|name| name.to_str());
            let name = name
                .ok_or_else(|| AppError::validation("A file name can't be used on the server."))?;
            jobs.push((
                TransferDirection::Upload,
                file.clone(),
                join_remote(&dir, name)?,
            ));
        }
        self.enqueue(access, jobs).await
    }

    pub async fn download(
        self: &Arc<Self>,
        access: FileAccess,
        paths: Vec<String>,
        folder: &Path,
    ) -> AppResult<()> {
        let mut jobs = Vec::with_capacity(paths.len());
        for path in paths {
            let path = remote_path(&path)?;
            let name = split_remote(&path).1;
            if name.is_empty() {
                return Err(AppError::validation("Choose files to download."));
            }
            jobs.push((
                TransferDirection::Download,
                folder.join(local_name(name)),
                path,
            ));
        }
        self.enqueue(access, jobs).await
    }

    async fn enqueue(
        self: &Arc<Self>,
        access: FileAccess,
        jobs: Vec<(TransferDirection, PathBuf, String)>,
    ) -> AppResult<()> {
        self.lifecycle.ensure_running()?;
        if lock(&self.active).len() + jobs.len() > self.max_queued {
            return Err(AppError::new(
                ErrorCode::LimitReached,
                format!("Up to {} files can be queued at once.", self.max_queued),
            ));
        }
        for (direction, local, remote_path) in jobs {
            let job = TransferJob {
                id: TransferId::new(),
                server_id: Some(access.connection.server.id),
                direction,
                status: TransferStatus::Queued,
                local_path: local.to_string_lossy().into_owned(),
                remote_path,
                file_size: None,
                transferred_bytes: 0,
                error_code: None,
                error_message: None,
                needs_decision: false,
                created_at: now_ms(),
                started_at: None,
                completed_at: None,
            };
            self.repository.save(&job).await?;
            let cancel = self.lifecycle.child_token();
            let active = Active {
                job: job.clone(),
                cancel: cancel.clone(),
                decision: None,
                paused: watch::Sender::new(false),
            };
            lock(&self.active).insert(job.id, active);
            self.events.publish(EventBody::TransferUpdated(job.clone()));
            let (service, access) = (self.clone(), access.clone());
            self.lifecycle
                .spawn(async move { service.run(job, local, access, cancel).await });
        }
        Ok(())
    }

    /// Live jobs first, then finished ones from storage.
    pub async fn list(&self) -> AppResult<Vec<TransferJob>> {
        let mut jobs: Vec<TransferJob> = lock(&self.active)
            .values()
            .map(|active| active.job.clone())
            .collect();
        for stored in self.repository.list(200).await? {
            if jobs.iter().all(|job| job.id != stored.id) {
                jobs.push(stored);
            }
        }
        jobs.sort_by_key(|job| std::cmp::Reverse(job.created_at));
        Ok(jobs)
    }

    pub fn active_count(&self) -> usize {
        lock(&self.active).len()
    }

    /// Safe to repeat, and for jobs that have already ended.
    pub fn cancel(&self, id: TransferId) {
        if let Some(active) = lock(&self.active).get(&id) {
            active.cancel.cancel();
        }
    }

    /// Holds a running job where it is, and frees its slot for another. Does nothing to a job
    /// that is queued, waiting for an answer or finished.
    pub fn set_paused(&self, id: TransferId, paused: bool) {
        if let Some(active) = lock(&self.active).get(&id)
            && active.job.started_at.is_some()
        {
            active.paused.send_replace(paused);
        }
    }

    pub fn resolve(&self, id: TransferId, choice: ConflictChoice) -> AppResult<()> {
        let sender = lock(&self.active)
            .get_mut(&id)
            .and_then(|active| active.decision.take());
        sender
            .and_then(|sender| sender.send(choice).ok())
            .ok_or_else(|| {
                AppError::new(
                    ErrorCode::NotFound,
                    "This transfer isn't waiting for an answer.",
                )
            })
    }

    pub async fn clear_finished(&self) -> AppResult<()> {
        self.repository.clear_finished().await
    }

    async fn run(
        self: Arc<Self>,
        mut job: TransferJob,
        local: PathBuf,
        access: FileAccess,
        cancel: CancellationToken,
    ) {
        let result = match job.direction {
            TransferDirection::Upload => self.run_upload(&mut job, &local, &access, &cancel).await,
            TransferDirection::Download => {
                self.run_download(&mut job, local, &access, &cancel).await
            }
        };
        job.needs_decision = false;
        job.completed_at = Some(now_ms().max(job.created_at));
        job.status = match result {
            Ok(()) => TransferStatus::Completed,
            Err(Stop::Cancelled | Stop::Skipped) => TransferStatus::Cancelled,
            Err(Stop::Failed(error)) => {
                job.error_code = Some(error.code.as_string());
                job.error_message = Some(error.message);
                TransferStatus::Failed
            }
        };
        self.store(&job).await;
        lock(&self.active).remove(&job.id);
        self.events.publish(EventBody::TransferUpdated(job));
    }

    async fn store(&self, job: &TransferJob) {
        if let Err(error) = self.repository.save(job).await {
            tracing::warn!(code = ?error.code, "transfer state could not be saved");
        }
    }

    /// Publishes a job's new state and keeps the queryable copy in step.
    fn announce(&self, job: &TransferJob) {
        if let Some(active) = lock(&self.active).get_mut(&job.id) {
            active.job = job.clone();
        }
        self.events.publish(EventBody::TransferUpdated(job.clone()));
    }

    async fn start(&self, job: &mut TransferJob, size: Option<u64>) {
        job.status = TransferStatus::Running;
        job.needs_decision = false;
        job.started_at = Some(now_ms());
        job.file_size = size.map(|size| size as i64);
        self.store(job).await;
        self.announce(job);
    }

    async fn ask(
        &self,
        job: &mut TransferJob,
        cancel: &CancellationToken,
    ) -> Result<ConflictChoice, Stop> {
        let (sender, answer) = oneshot::channel();
        if let Some(active) = lock(&self.active).get_mut(&job.id) {
            active.decision = Some(sender);
        }
        job.status = TransferStatus::Paused;
        job.needs_decision = true;
        self.store(job).await;
        self.announce(job);
        match until_cancelled(cancel, answer).await? {
            Ok(ConflictChoice::Skip) | Err(_) => Err(Stop::Skipped),
            Ok(choice) => Ok(choice),
        }
    }

    async fn run_upload(
        &self,
        job: &mut TransferJob,
        local: &Path,
        access: &FileAccess,
        cancel: &CancellationToken,
    ) -> Result<(), Stop> {
        let files = access.files.as_ref();
        let target = until_cancelled(cancel, files.stat(&job.remote_path)).await??;
        let target = match target {
            None => Target::New(job.remote_path.clone()),
            Some(existing) => match self.ask(job, cancel).await? {
                ConflictChoice::Overwrite if existing.is_directory => {
                    return Err(directory_in_the_way().into());
                }
                ConflictChoice::Overwrite => Target::Overwrite(job.remote_path.clone()),
                _ => Target::New(
                    until_cancelled(cancel, free_remote_name(files, &job.remote_path)).await??,
                ),
            },
        };
        let mut slot = self.slot(cancel).await?;
        let mut source = fs::File::open(local).await.map_err(local_error)?;
        let metadata = source.metadata().await.map_err(local_error)?;
        if !metadata.is_file() {
            return Err(
                AppError::new(ErrorCode::LocalFileFailed, "Only files can be uploaded.").into(),
            );
        }
        self.start(job, Some(metadata.len())).await;

        let (path, mode) = match &target {
            Target::New(path) => (temporary_remote(path, job.id)?, WriteMode::CreateNew),
            Target::Overwrite(path) => (path.clone(), WriteMode::Overwrite),
        };
        let mut sink = until_cancelled(cancel, files.open_write(&path, mode)).await??;
        let copied = self
            .copy(
                job,
                &mut source,
                &mut sink,
                &mut slot,
                cancel,
                sftp_io_error,
                local_error,
            )
            .await;
        let finished = match copied {
            Ok(()) => self.finish_upload(job, files, &target, &path, cancel).await,
            Err(stop) => {
                // Close before cleaning up, so the server has let go of the file.
                let _ = tokio::time::timeout(Duration::from_secs(5), sink.shutdown()).await;
                Err(stop)
            }
        };
        match (finished, &target) {
            (Ok(()), _) => Ok(()),
            (Err(stop), Target::New(_)) => {
                let _ = tokio::time::timeout(Duration::from_secs(5), files.remove_file(&path)).await;
                Err(stop)
            }
            (Err(_), Target::Overwrite(_)) => Err(AppError::new(
                ErrorCode::TransferIncomplete,
                "The upload stopped part-way, so the file on the server is incomplete. Upload it again.",
            )
            .into()),
        }
    }

    async fn finish_upload(
        &self,
        job: &mut TransferJob,
        files: &dyn RemoteFiles,
        target: &Target<String>,
        written: &str,
        cancel: &CancellationToken,
    ) -> Result<(), Stop> {
        let stat = until_cancelled(cancel, files.stat(written)).await??;
        check_size(stat.and_then(|stat| stat.size), job.transferred_bytes)?;
        if let Target::New(path) = target {
            until_cancelled(cancel, files.rename(written, path)).await??;
            job.remote_path.clone_from(path);
        }
        Ok(())
    }

    async fn run_download(
        &self,
        job: &mut TransferJob,
        local: PathBuf,
        access: &FileAccess,
        cancel: &CancellationToken,
    ) -> Result<(), Stop> {
        let files = access.files.as_ref();
        let stat = until_cancelled(cancel, files.stat(&job.remote_path)).await??;
        let stat = stat.ok_or_else(|| {
            AppError::new(
                ErrorCode::SftpNotFound,
                "The file is no longer on the server.",
            )
        })?;
        if stat.is_directory {
            return Err(
                AppError::new(ErrorCode::SftpFailed, "Only files can be downloaded.").into(),
            );
        }
        let target = match fs::symlink_metadata(&local).await {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Target::New(local),
            Err(error) => return Err(local_error(error).into()),
            Ok(existing) => match self.ask(job, cancel).await? {
                ConflictChoice::Overwrite if existing.is_dir() => {
                    return Err(directory_in_the_way().into());
                }
                ConflictChoice::Overwrite => Target::Overwrite(local),
                _ => Target::New(free_local_name(&local).await?),
            },
        };
        let mut slot = self.slot(cancel).await?;
        let mut source = until_cancelled(cancel, files.open_read(&job.remote_path)).await??;
        self.start(job, stat.size).await;

        // Both cases go through a temporary file: a local rename replaces the target in one step.
        let (Target::New(path) | Target::Overwrite(path)) = &target;
        let temporary = path.with_file_name(format!(".{}.nexpart", job.id));
        let mut sink = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .await
            .map_err(local_error)?;
        let result = async {
            self.copy(
                job,
                &mut source,
                &mut sink,
                &mut slot,
                cancel,
                local_error,
                sftp_io_error,
            )
            .await?;
            sink.sync_all().await.map_err(local_error)?;
            check_size(stat.size, job.transferred_bytes)?;
            if matches!(target, Target::New(_)) && fs::symlink_metadata(path).await.is_ok() {
                return Err(AppError::new(
                    ErrorCode::Conflict,
                    "Another file took this name during the download.",
                )
                .into());
            }
            Ok(())
        }
        .await;
        drop(sink);
        let result = match result {
            Ok(()) => fs::rename(&temporary, path)
                .await
                .map_err(|error| local_error(error).into()),
            Err(stop) => Err(stop),
        };
        match result {
            Ok(()) => job.local_path = path.to_string_lossy().into_owned(),
            Err(_) => drop(fs::remove_file(&temporary).await),
        }
        result
    }

    async fn slot(&self, cancel: &CancellationToken) -> Result<SemaphorePermit<'_>, Stop> {
        let permit = until_cancelled(cancel, self.slots.acquire()).await?;
        Ok(permit.map_err(|_| AppError::internal())?)
    }

    /// Returns at once unless the user paused this job.
    async fn hold_while_paused<'a>(
        &'a self,
        job: &mut TransferJob,
        paused: &mut watch::Receiver<bool>,
        slot: &mut SemaphorePermit<'a>,
        cancel: &CancellationToken,
    ) -> Result<(), Stop> {
        if !*paused.borrow_and_update() {
            return Ok(());
        }
        drop(slot.split(1));
        job.status = TransferStatus::Paused;
        self.store(job).await;
        self.announce(job);
        // An error means the job was removed, which only its own task does.
        let _ = until_cancelled(cancel, paused.wait_for(|paused| !paused)).await?;
        *slot = self.slot(cancel).await?;
        job.status = TransferStatus::Running;
        self.store(job).await;
        self.announce(job);
        Ok(())
    }

    /// Streams with a fixed buffer, and confirms every write before returning.
    #[allow(clippy::too_many_arguments)]
    async fn copy<'a>(
        &'a self,
        job: &mut TransferJob,
        source: &mut (dyn AsyncRead + Send + Unpin),
        sink: &mut (dyn AsyncWrite + Send + Unpin),
        slot: &mut SemaphorePermit<'a>,
        cancel: &CancellationToken,
        write_error: fn(std::io::Error) -> AppError,
        read_error: fn(std::io::Error) -> AppError,
    ) -> Result<(), Stop> {
        let mut buffer = vec![0; BUFFER_BYTES];
        let mut reported = Instant::now();
        let paused = lock(&self.active)
            .get(&job.id)
            .map(|active| active.paused.subscribe());
        let mut paused = paused.ok_or_else(AppError::internal)?;
        loop {
            self.hold_while_paused(job, &mut paused, slot, cancel)
                .await?;
            let count = until_cancelled(cancel, source.read(&mut buffer))
                .await?
                .map_err(read_error)?;
            if count == 0 {
                break;
            }
            until_cancelled(cancel, sink.write_all(&buffer[..count]))
                .await?
                .map_err(write_error)?;
            job.transferred_bytes += count as i64;
            // The source may grow while it is read. Storage requires progress <= size.
            job.file_size = job.file_size.map(|size| size.max(job.transferred_bytes));
            if reported.elapsed() >= PROGRESS_INTERVAL {
                self.announce(job);
                reported = Instant::now();
            }
        }
        until_cancelled(cancel, sink.shutdown())
            .await?
            .map_err(write_error)?;
        Ok(())
    }
}

async fn until_cancelled<T>(
    cancel: &CancellationToken,
    work: impl Future<Output = T>,
) -> Result<T, Stop> {
    tokio::select! {
        biased;
        () = cancel.cancelled() => Err(Stop::Cancelled),
        result = work => Ok(result),
    }
}

/// Files whose size the server doesn't report, such as those in /proc, can't be compared.
pub(super) fn check_size(expected: Option<u64>, transferred: i64) -> AppResult<()> {
    match expected {
        Some(size) if size > transferred as u64 => Err(AppError::new(
            ErrorCode::TransferIncomplete,
            "The copy is a different size from the original. Try the transfer again.",
        )),
        _ => Ok(()),
    }
}

fn directory_in_the_way() -> AppError {
    AppError::new(ErrorCode::Conflict, "A folder already has this name.")
}

pub(super) fn local_error(error: std::io::Error) -> AppError {
    use std::io::ErrorKind::*;
    let message = match error.kind() {
        NotFound => "The file or folder on this computer no longer exists.",
        PermissionDenied => "You don't have permission to use this location on this computer.",
        StorageFull | QuotaExceeded => "There isn't enough free space on this computer.",
        _ => "A file on this computer couldn't be read or written.",
    };
    AppError::new(ErrorCode::LocalFileFailed, message)
}

pub(super) fn sftp_io_error(error: std::io::Error) -> AppError {
    tracing::debug!(kind = ?error.kind(), "sftp stream failed");
    AppError::new(
        ErrorCode::SftpFailed,
        "The server stopped the transfer. It may be full or disconnected.",
    )
}

fn temporary_remote(path: &str, id: TransferId) -> AppResult<String> {
    join_remote(split_remote(path).0, &format!(".{id}.nexpart"))
}

async fn free_remote_name(files: &dyn RemoteFiles, path: &str) -> AppResult<String> {
    let (dir, name) = split_remote(path);
    for n in 2..MAX_NUMBERED_NAMES {
        let candidate = join_remote(dir, &numbered_name(name, n))?;
        if files.stat(&candidate).await?.is_none() {
            return Ok(candidate);
        }
    }
    Err(AppError::new(
        ErrorCode::Conflict,
        "Too many files share this name.",
    ))
}

async fn free_local_name(path: &Path) -> AppResult<PathBuf> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    for n in 2..MAX_NUMBERED_NAMES {
        let candidate = path.with_file_name(numbered_name(&name, n));
        match fs::symlink_metadata(&candidate).await {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(candidate),
            Err(error) => return Err(local_error(error)),
            Ok(_) => {}
        }
    }
    Err(AppError::new(
        ErrorCode::Conflict,
        "Too many files share this name.",
    ))
}
