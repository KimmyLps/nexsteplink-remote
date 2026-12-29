//! One-way folder sync. Compares first, then copies and deletes only what the user ticked.

use super::{
    connections::{ConnectionService, ManagedConnection, OpenRequest, lock},
    local_files::display,
    transfers::{BUFFER_BYTES, PROGRESS_INTERVAL, check_size, local_error, sftp_io_error},
};
use crate::{
    application::{lifecycle::Lifecycle, ports::*},
    domain::{
        ids::{AttemptId, ServerId, SyncPairId},
        now_ms,
        path::{join_remote, local_name, remote_name, shell_quote, split_remote},
        secret::Secret,
        sync::*,
        transfer::TransferDirection,
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Write as _,
    fs::Metadata,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    fs,
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;
use uuid::Uuid;

const MAX_ENTRIES: usize = 100_000;
/// Folders read, or files copied, at the same time on one connection.
const PARALLEL_LISTS: usize = 8;
const PARALLEL_COPIES: usize = 4;
const MAX_REPORTED: usize = 500;
/// Content is compared in pieces the server finishes well within the timeout.
const HASH_FILES: usize = 200;
const HASH_BYTES: u64 = 512 * 1024 * 1024;
const MAX_HASHED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const HASH_TIMEOUT: Duration = Duration::from_secs(120);
const CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);
const TEMPORARY: &str = ".nexpart";

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncStart {
    pub pair_id: SyncPairId,
    pub attempt_id: AttemptId,
    /// Typed just now by the user; otherwise the vault is used.
    pub secret: Option<Secret>,
    pub remember: bool,
}

/// Paths from the last comparison that the user ticked.
#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncChoice {
    pub copy: Vec<String>,
    /// Files that are only on the receiving side.
    pub delete: Vec<String>,
}

struct Access {
    files: Arc<dyn RemoteFiles>,
    connection: Arc<ManagedConnection>,
}

/// What a comparison learned, kept until it is acted on.
struct Compared {
    /// Where the pair's remote folder is, without `~`.
    remote_root: String,
    rows: HashMap<String, SyncRow>,
    source_dirs: HashSet<String>,
    target_dirs: HashSet<String>,
    access: Arc<Access>,
}

struct Active {
    server_id: ServerId,
    cancel: CancellationToken,
    compared: Option<Compared>,
    run: Option<SyncRun>,
}

pub struct SyncService {
    repository: Arc<dyn SyncPairRepository>,
    connections: Arc<ConnectionService>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    active: Mutex<HashMap<SyncPairId, Active>>,
}

impl SyncService {
    pub fn new(
        repository: Arc<dyn SyncPairRepository>,
        connections: Arc<ConnectionService>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
    ) -> Arc<Self> {
        Arc::new(Self {
            repository,
            connections,
            events,
            lifecycle,
            active: Mutex::default(),
        })
    }

    pub async fn list(&self) -> AppResult<Vec<SyncPair>> {
        self.repository.list().await
    }

    /// `folder` is one the user just chose in a dialog. Without it the pair keeps its own.
    pub async fn save(
        &self,
        id: Option<SyncPairId>,
        input: SyncPairInput,
        folder: Option<PathBuf>,
    ) -> AppResult<SyncPair> {
        let content = input.validated()?;
        let old = match id {
            Some(id) => Some(self.repository.get(id).await?),
            None => None,
        };
        let local_path = match (folder, &old) {
            (Some(folder), _) if folder.parent().is_none() => {
                return Err(AppError::validation(
                    "Choose a folder on this computer, not a whole drive.",
                ));
            }
            (Some(folder), _) if folder.to_str().is_none() => {
                return Err(AppError::validation("This folder's name can't be used."));
            }
            (Some(folder), _) => display(&folder),
            (None, Some(old)) => old.local_path.clone(),
            (None, None) => {
                return Err(AppError::validation("Choose a folder on this computer."));
            }
        };
        let pair = SyncPair {
            id: id.unwrap_or_else(SyncPairId::new),
            content,
            local_path,
            last_synced_at: old.and_then(|old| old.last_synced_at),
        };
        self.repository.save(&pair).await?;
        // What was compared may no longer be what the pair means.
        self.close(pair.id);
        Ok(pair)
    }

    pub async fn delete(&self, id: SyncPairId) -> AppResult<()> {
        self.repository.delete(id).await?;
        self.close(id);
        Ok(())
    }

    /// Runs in progress, and the last one of every pair that is still open.
    pub fn runs(&self) -> Vec<SyncRun> {
        lock(&self.active)
            .values()
            .filter_map(|active| active.run.clone())
            .collect()
    }

    pub fn is_running(&self) -> bool {
        self.runs()
            .iter()
            .any(|run| run.state == SyncRunState::Running)
    }

    /// Stops a comparison or a run. A file being copied keeps its old content.
    pub fn cancel(&self, id: SyncPairId) {
        if let Some(active) = lock(&self.active).get(&id) {
            active.cancel.cancel();
        }
    }

    /// Stops whatever the pair is doing and lets go of its connection.
    pub fn close(&self, id: SyncPairId) {
        if let Some(active) = lock(&self.active).remove(&id) {
            active.cancel.cancel();
        }
    }

    pub fn close_server(&self, server_id: ServerId) {
        lock(&self.active).retain(|_, active| {
            let keep = active.server_id != server_id;
            if !keep {
                active.cancel.cancel();
            }
            keep
        });
    }

    pub async fn compare(self: &Arc<Self>, request: SyncStart) -> AppResult<SyncComparison> {
        let mut pair = self.repository.get(request.pair_id).await?;
        let cancel = self.begin(&pair)?;
        let open = OpenRequest {
            server_id: pair.content.server_id,
            attempt_id: request.attempt_id,
            secret: request.secret,
            secret_for: None,
            remember: request.remember,
        };
        let work = async {
            let connection = self.connections.acquire(open).await?;
            let files = connection.transport.open_files().await?;
            if pair.content.remote_path.starts_with('~') {
                pair.content.remote_path = pair.content.remote_root(&files.home().await?);
            }
            let access = Arc::new(Access { files, connection });
            look_for_differences(&pair, access).await
        };
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(AppError::cancelled()),
            result = work => result,
        };
        let mut active = lock(&self.active);
        // Closed or started again in the meantime.
        if cancel.is_cancelled() {
            return Err(AppError::cancelled());
        }
        match result {
            Ok((comparison, compared)) => {
                if let Some(active) = active.get_mut(&pair.id) {
                    active.compared = Some(compared);
                }
                Ok(comparison)
            }
            Err(error) => {
                active.remove(&pair.id);
                Err(error)
            }
        }
    }

    fn begin(&self, pair: &SyncPair) -> AppResult<CancellationToken> {
        self.lifecycle.ensure_running()?;
        let cancel = self.lifecycle.child_token();
        let mut active = lock(&self.active);
        if let Some(old) = active.get(&pair.id) {
            if old
                .run
                .as_ref()
                .is_some_and(|run| run.state == SyncRunState::Running)
            {
                return Err(AppError::new(
                    ErrorCode::Conflict,
                    "These folders are being synced right now.",
                ));
            }
            old.cancel.cancel();
        }
        active.insert(
            pair.id,
            Active {
                server_id: pair.content.server_id,
                cancel: cancel.clone(),
                compared: None,
                run: None,
            },
        );
        Ok(cancel)
    }

    /// Starts copying. Progress arrives as events. A comparison can be used once, because the
    /// folders are different afterwards.
    pub async fn run(self: &Arc<Self>, id: SyncPairId, choice: SyncChoice) -> AppResult<()> {
        let mut pair = self.repository.get(id).await?;
        self.lifecycle.ensure_running()?;
        let upload = pair.content.direction == TransferDirection::Upload;
        let (job, run) = {
            let mut active = lock(&self.active);
            let compare_again = || AppError::validation("Compare the folders again first.");
            let active = active.get_mut(&id).ok_or_else(compare_again)?;
            let compared = active.compared.as_ref().ok_or_else(compare_again)?;
            let pick = |paths: Vec<String>, wanted: fn(bool, bool) -> bool| {
                let paths: BTreeSet<String> = paths.into_iter().collect();
                paths
                    .iter()
                    .map(|path| {
                        let row = compared.rows.get(path).ok_or_else(compare_again)?;
                        let (source, target) = sides(row, upload);
                        if wanted(source.is_some(), target.is_some()) {
                            Ok(row.clone())
                        } else {
                            Err(compare_again())
                        }
                    })
                    .collect::<AppResult<Vec<_>>>()
            };
            let copy = pick(choice.copy, |source, _| source)?;
            let delete = pick(choice.delete, |source, target| !source && target)?;
            if copy.is_empty() && delete.is_empty() {
                return Err(AppError::validation("Choose files to sync."));
            }
            let run = SyncRun {
                pair_id: id,
                state: SyncRunState::Running,
                total_files: copy.len() + delete.len(),
                done_files: 0,
                total_bytes: copy
                    .iter()
                    .filter_map(|row| sides(row, upload).0)
                    .map(|file| file.size)
                    .sum(),
                done_bytes: 0,
                current: None,
                failures: vec![],
                error: None,
            };
            let Some(compared) = active.compared.take() else {
                return Err(compare_again());
            };
            pair.content.remote_path = compared.remote_root;
            active.run = Some(run.clone());
            let job = Job {
                service: self.clone(),
                pair,
                upload,
                copy,
                delete,
                source_dirs: compared.source_dirs,
                target_dirs: compared.target_dirs,
                access: compared.access,
                cancel: active.cancel.clone(),
                reported: Mutex::new(Instant::now()),
            };
            (job, run)
        };
        self.events.publish(EventBody::SyncUpdated(run));
        self.lifecycle.spawn(Arc::new(job).work());
        Ok(())
    }
}

/// The copy that is the original, and the one that is brought in line with it.
fn sides(row: &SyncRow, upload: bool) -> (Option<FileState>, Option<FileState>) {
    if upload {
        (row.local, row.remote)
    } else {
        (row.remote, row.local)
    }
}

// Comparing.

async fn look_for_differences(
    pair: &SyncPair,
    access: Arc<Access>,
) -> AppResult<(SyncComparison, Compared)> {
    let upload = pair.content.direction == TransferDirection::Upload;
    let (local, remote) = tokio::try_join!(
        walk_local(pair, !upload),
        walk_remote(pair, access.files.clone(), upload)
    )?;
    let mut differences = compare(&local, &remote);
    let unsure = std::mem::take(&mut differences.unsure);
    let same = same_content(pair, &unsure, access.connection.transport.as_ref()).await;
    for row in unsure {
        if same.contains(&row.path) {
            differences.identical += 1;
        } else {
            differences.rows.push(row);
        }
    }
    differences.rows.sort_by(|a, b| a.path.cmp(&b.path));
    let dirs = |tree: Tree| {
        tree.into_iter()
            .filter(|(_, node)| *node == Node::Directory)
            .map(|(path, _)| path)
            .collect()
    };
    let (source, target) = if upload {
        (local, remote)
    } else {
        (remote, local)
    };
    let compared = Compared {
        rows: differences
            .rows
            .iter()
            .map(|row| (row.path.clone(), row.clone()))
            .collect(),
        source_dirs: dirs(source),
        target_dirs: dirs(target),
        remote_root: pair.content.remote_path.clone(),
        access,
    };
    let comparison = SyncComparison {
        pair_id: pair.id,
        rows: differences.rows,
        identical: differences.identical,
        skipped: differences.skipped,
    };
    Ok((comparison, compared))
}

fn too_many() -> AppError {
    AppError::new(
        ErrorCode::LimitReached,
        "These folders have too many files to compare. Leave some out by name, such as node_modules.",
    )
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

fn left_out(pair: &SyncPairInput, name: &str) -> bool {
    pair.leaves_out(name) || (name.starts_with('.') && name.ends_with(TEMPORARY))
}

fn modified_ms(metadata: &Metadata) -> Option<i64> {
    let since = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

async fn walk_local(pair: &SyncPair, may_be_missing: bool) -> AppResult<Tree> {
    let (root, content) = (PathBuf::from(&pair.local_path), pair.content.clone());
    let work = move || {
        let mut tree = Tree::new();
        let mut pending = vec![String::new()];
        while let Some(dir) = pending.pop() {
            let entries = match std::fs::read_dir(root.join(&dir)) {
                Ok(entries) => entries,
                Err(error) if dir.is_empty() => {
                    let missing = error.kind() == std::io::ErrorKind::NotFound;
                    return if missing && may_be_missing {
                        Ok(tree)
                    } else {
                        Err(local_error(error))
                    };
                }
                Err(_) => {
                    tree.insert(dir, Node::Unusable);
                    continue;
                }
            };
            for entry in entries {
                let entry = entry.map_err(local_error)?;
                let name = entry.file_name();
                let usable = name.to_str().is_some();
                let name = name.to_string_lossy();
                if left_out(&content, &name) {
                    continue;
                }
                if tree.len() >= MAX_ENTRIES {
                    return Err(too_many());
                }
                let path = join(&dir, &name);
                // Doesn't follow links.
                let node = match entry.metadata() {
                    Ok(metadata) if usable && metadata.is_dir() => {
                        pending.push(path.clone());
                        Node::Directory
                    }
                    Ok(metadata) if usable && metadata.is_file() => Node::File(FileState {
                        size: metadata.len(),
                        modified_at: modified_ms(&metadata),
                    }),
                    _ => Node::Unusable,
                };
                tree.insert(path, node);
            }
        }
        Ok(tree)
    };
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AppError::internal())?
}

async fn walk_remote(
    pair: &SyncPair,
    files: Arc<dyn RemoteFiles>,
    may_be_missing: bool,
) -> AppResult<Tree> {
    let root = &pair.content.remote_path;
    match files.stat(root).await? {
        Some(found) if found.is_directory => {}
        None if may_be_missing => return Ok(Tree::new()),
        None => {
            return Err(AppError::new(
                ErrorCode::SftpNotFound,
                "The folder on the server no longer exists.",
            ));
        }
        Some(_) => {
            return Err(AppError::new(
                ErrorCode::SftpFailed,
                "The path on the server isn't a folder.",
            ));
        }
    }
    let mut tree = Tree::new();
    let mut spellings = HashSet::new();
    let mut pending = vec![String::new()];
    let mut lists = JoinSet::new();
    loop {
        while lists.len() < PARALLEL_LISTS
            && let Some(dir) = pending.pop()
        {
            let (files, path) = (files.clone(), join(root, &dir));
            let path = path.trim_end_matches('/').to_owned();
            lists.spawn(async move { (dir, files.list(&path).await) });
        }
        let Some(listed) = lists.join_next().await else {
            return Ok(tree);
        };
        let (dir, entries) = listed.map_err(|_| AppError::internal())?;
        let entries = match entries {
            Ok(entries) => entries,
            Err(error) if !dir.is_empty() && error.code == ErrorCode::SftpPermissionDenied => {
                tree.insert(dir, Node::Unusable);
                continue;
            }
            Err(error) => return Err(error),
        };
        for entry in entries {
            let name = &entry.name;
            // Servers list the folder itself and its parent, and a hostile one anything at all.
            if remote_name(name).is_err() || left_out(&pair.content, name) {
                continue;
            }
            if tree.len() >= MAX_ENTRIES {
                return Err(too_many());
            }
            let path = join(&dir, name);
            let node = match entry.kind {
                _ if entry.unsupported_name || !fits_here(&path, name, &mut spellings) => {
                    Node::Unusable
                }
                RemoteKind::Directory => {
                    pending.push(path.clone());
                    Node::Directory
                }
                RemoteKind::File => Node::File(FileState {
                    size: entry.size.unwrap_or_default(),
                    modified_at: entry.modified_at,
                }),
                RemoteKind::Symlink | RemoteKind::Other => Node::Unusable,
            };
            tree.insert(path, node);
        }
    }
}

/// Whether this computer can hold a file of this name beside the others. Windows refuses some
/// names, and Windows and macOS treat `Readme` and `README` as one file.
fn fits_here(path: &str, name: &str, spellings: &mut HashSet<String>) -> bool {
    let name_allowed = !cfg!(windows) || local_name(name) == name;
    let distinct =
        !cfg!(any(windows, target_os = "macos")) || spellings.insert(path.to_lowercase());
    name_allowed && distinct
}

/// Paths whose content is the same on both sides, although their times differ. Anything that
/// can't be checked is left out, so it shows as changed.
async fn same_content(
    pair: &SyncPair,
    rows: &[SyncRow],
    transport: &dyn SshTransport,
) -> HashSet<String> {
    let mut same = HashSet::new();
    let mut checked = 0;
    let mut start = 0;
    while start < rows.len() {
        let (mut end, mut bytes) = (start, 0);
        while end < rows.len() && end - start < HASH_FILES {
            let size = rows[end].local.map_or(0, |file| file.size);
            if end > start && bytes + size > HASH_BYTES {
                break;
            }
            bytes += size;
            end += 1;
        }
        checked += bytes;
        if checked > MAX_HASHED_BYTES {
            break;
        }
        let batch: Vec<String> = rows[start..end]
            .iter()
            .map(|row| row.path.clone())
            .collect();
        start = end;
        let Ok(there) = remote_hashes(&pair.content.remote_path, &batch, transport).await else {
            break;
        };
        let root = PathBuf::from(&pair.local_path);
        let work = move || {
            let matches = |(path, there): (String, Option<String>)| {
                let here = local_hash(&root.join(&path)).ok()?;
                (Some(here) == there).then_some(path)
            };
            batch
                .into_iter()
                .zip(there)
                .filter_map(matches)
                .collect::<Vec<_>>()
        };
        same.extend(tokio::task::spawn_blocking(work).await.unwrap_or_default());
    }
    same
}

/// One line for each path, in order. A file that can't be read gives `-`.
const HASH_SCRIPT: &str = "h() {\n\
    sum=$( (sha256sum || shasum -a 256) <\"$1\" 2>/dev/null) || sum=-\n\
    printf '%s\\n' \"${sum:--}\"\n\
    }\n";

async fn remote_hashes(
    root: &str,
    paths: &[String],
    transport: &dyn SshTransport,
) -> AppResult<Vec<Option<String>>> {
    let mut script = HASH_SCRIPT.to_owned();
    for path in paths {
        // A name with control characters can't be passed on, so it stays unchecked.
        match shell_quote(&join(root, path)) {
            Ok(quoted) => {
                let _ = writeln!(script, "h {quoted}");
            }
            Err(_) => script.push_str("echo -\n"),
        }
    }
    let output = transport.run_script(&script, HASH_TIMEOUT).await?;
    let hash = |line: &str| {
        let hash = line.split_whitespace().next()?;
        (hash.len() == 64).then(|| hash.to_lowercase())
    };
    let hashes: Vec<_> = output.lines().map(hash).collect();
    if hashes.len() == paths.len() {
        Ok(hashes)
    } else {
        Err(AppError::internal())
    }
}

fn local_hash(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; BUFFER_BYTES];
    loop {
        let count = std::io::Read::read(&mut file, &mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    let mut text = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

// Copying and deleting.

struct Job {
    service: Arc<SyncService>,
    pair: SyncPair,
    upload: bool,
    copy: Vec<SyncRow>,
    delete: Vec<SyncRow>,
    source_dirs: HashSet<String>,
    target_dirs: HashSet<String>,
    access: Arc<Access>,
    cancel: CancellationToken,
    reported: Mutex<Instant>,
}

impl Job {
    async fn work(self: Arc<Self>) {
        let result = tokio::select! {
            biased;
            () = self.cancel.cancelled() => Ok(()),
            result = self.prepare_dirs() => result,
        };
        let result = match result {
            Ok(()) => self.clone().copy_all().await,
            Err(error) => Err(error),
        };
        let result = match result {
            Ok(()) => self.delete_all().await,
            Err(error) => Err(error),
        };
        let clean = self.finish(result);
        if clean
            && let Err(error) = self
                .service
                .repository
                .mark_synced(self.pair.id, now_ms())
                .await
        {
            tracing::warn!(code = ?error.code, "the time of the sync could not be saved");
        }
    }

    /// Returns whether everything chosen was done.
    fn finish(&self, result: AppResult<()>) -> bool {
        let mut clean = false;
        self.update(true, |run| {
            run.current = None;
            run.state = match result {
                Err(error) => {
                    run.error = Some(error);
                    SyncRunState::Failed
                }
                Ok(()) if self.cancel.is_cancelled() => SyncRunState::Cancelled,
                Ok(()) => {
                    clean = run.failures.is_empty();
                    SyncRunState::Finished
                }
            };
        });
        clean
    }

    fn update(&self, now: bool, change: impl FnOnce(&mut SyncRun)) {
        let run = {
            let mut active = lock(&self.service.active);
            // A closed pair has no run to report on.
            let Some(run) = active
                .get_mut(&self.pair.id)
                .and_then(|active| active.run.as_mut())
            else {
                return;
            };
            change(run);
            run.clone()
        };
        let mut reported = lock(&self.reported);
        if now || reported.elapsed() >= PROGRESS_INTERVAL {
            *reported = Instant::now();
            drop(reported);
            self.service.events.publish(EventBody::SyncUpdated(run));
        }
    }

    /// Records how one file went. Only a lost connection stops the others.
    fn settle(&self, path: &str, result: AppResult<()>) -> AppResult<()> {
        if self.cancel.is_cancelled() {
            return Ok(());
        }
        match result {
            Err(error) if self.access.connection.transport.is_closed() => return Err(error),
            Err(error) => self.update(false, |run| {
                run.done_files += 1;
                if run.failures.len() < MAX_REPORTED {
                    run.failures.push(SyncFailure {
                        path: path.to_owned(),
                        code: error.code,
                        message: error.message,
                    });
                }
            }),
            Ok(()) => self.update(false, |run| run.done_files += 1),
        }
        Ok(())
    }

    fn local(&self, path: &str) -> PathBuf {
        let mut full = PathBuf::from(&self.pair.local_path);
        full.extend(path.split('/').filter(|part| !part.is_empty()));
        full
    }

    fn remote(&self, path: &str) -> String {
        join(&self.pair.content.remote_path, path)
            .trim_end_matches('/')
            .to_owned()
    }

    /// Makes the folders that copied files need, outermost first.
    async fn prepare_dirs(&self) -> AppResult<()> {
        if self.copy.is_empty() {
            return Ok(());
        }
        if !self.upload {
            for row in &self.copy {
                let target = self.local(&row.path);
                let dir = target.parent().unwrap_or(&target);
                fs::create_dir_all(dir).await.map_err(local_error)?;
            }
            return Ok(());
        }
        let root = &self.pair.content.remote_path;
        if self.target_dirs.is_empty() {
            for (end, _) in root.match_indices('/').skip(1) {
                self.make_remote_dir(&root[..end]).await?;
            }
            self.make_remote_dir(root).await?;
        }
        let needed: BTreeSet<&str> = self
            .copy
            .iter()
            .flat_map(|row| row.path.match_indices('/').map(|(end, _)| &row.path[..end]))
            .filter(|dir| !self.target_dirs.contains(*dir))
            .collect();
        for dir in needed {
            self.make_remote_dir(&self.remote(dir)).await?;
        }
        Ok(())
    }

    async fn make_remote_dir(&self, path: &str) -> AppResult<()> {
        let files = &self.access.files;
        match files.stat(path).await? {
            Some(found) if found.is_directory => Ok(()),
            _ => files.create_dir(path).await,
        }
    }

    async fn copy_all(self: Arc<Self>) -> AppResult<()> {
        let mut copies = JoinSet::new();
        let mut waiting = 0..self.copy.len();
        let mut lost = None;
        loop {
            while copies.len() < PARALLEL_COPIES
                && lost.is_none()
                && !self.cancel.is_cancelled()
                && let Some(index) = waiting.next()
            {
                let job = self.clone();
                copies.spawn(async move { (index, job.copy_one(&job.copy[index]).await) });
            }
            let Some(copied) = copies.join_next().await else {
                return lost.map_or(Ok(()), Err);
            };
            let (index, result) = copied.map_err(|_| AppError::internal())?;
            if let Err(error) = self.settle(&self.copy[index].path, result) {
                lost.get_or_insert(error);
            }
        }
    }

    /// Writes beside the target and then takes its place, so nobody ever sees half a file.
    async fn copy_one(&self, row: &SyncRow) -> AppResult<()> {
        self.update(false, |run| run.current = Some(row.path.clone()));
        let temporary = format!(".{}{TEMPORARY}", Uuid::new_v4());
        let mut created = false;
        let copying = async {
            if self.upload {
                self.upload_one(row, &temporary, &mut created).await
            } else {
                self.download_one(row, &temporary, &mut created).await
            }
        };
        let result = tokio::select! {
            biased;
            () = self.cancel.cancelled() => Err(AppError::cancelled()),
            result = copying => result,
        };
        if result.is_err() && created {
            if self.upload {
                if let Ok(path) = join_remote(split_remote(&self.remote(&row.path)).0, &temporary) {
                    let removing = self.access.files.remove_file(&path);
                    let _ = tokio::time::timeout(CLEANUP_TIMEOUT, removing).await;
                }
            } else {
                let path = self.local(&row.path).with_file_name(&temporary);
                let _ = fs::remove_file(path).await;
            }
        }
        result
    }

    async fn upload_one(
        &self,
        row: &SyncRow,
        temporary: &str,
        created: &mut bool,
    ) -> AppResult<()> {
        let files = self.access.files.as_ref();
        let target = self.remote(&row.path);
        let mut source = fs::File::open(self.local(&row.path))
            .await
            .map_err(local_error)?;
        let metadata = source.metadata().await.map_err(local_error)?;
        let existing = files.stat(&target).await?;
        check_unchanged(
            existing.map(|found| (found.size, found.modified_at)),
            row.remote,
        )?;
        let written = join_remote(split_remote(&target).0, temporary)?;
        *created = true;
        let mut sink = files.open_write(&written, WriteMode::CreateNew).await?;
        let copied = self
            .stream(&mut source, &mut sink, sftp_io_error, local_error)
            .await?;
        check_size(Some(metadata.len()), copied)?;
        let permissions = existing
            .and_then(|found| found.permissions)
            .or_else(|| local_permissions(&metadata))
            .map(|mode| mode & 0o777);
        if let Some(modified_at) = modified_ms(&metadata) {
            // Without it the next comparison has to read the file to see that it is the same.
            if let Err(error) = files
                .set_attributes(&written, modified_at, permissions)
                .await
            {
                tracing::debug!(code = ?error.code, "the server didn't take a file's time");
            }
        }
        if existing.is_some() {
            files.replace(&written, &target).await
        } else {
            files.rename(&written, &target).await
        }
    }

    async fn download_one(
        &self,
        row: &SyncRow,
        temporary: &str,
        created: &mut bool,
    ) -> AppResult<()> {
        let files = self.access.files.as_ref();
        let (source, target) = (self.remote(&row.path), self.local(&row.path));
        let found = files.stat(&source).await?.ok_or_else(|| {
            AppError::new(
                ErrorCode::SftpNotFound,
                "The file is no longer on the server.",
            )
        })?;
        let existing = self.local_state(&target).await?;
        check_unchanged(
            existing
                .as_ref()
                .map(|file| (Some(file.len()), modified_ms(file))),
            row.local,
        )?;
        let written = target.with_file_name(temporary);
        let mut reader = files.open_read(&source).await?;
        *created = true;
        let mut sink = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&written)
            .await
            .map_err(local_error)?;
        let copied = self
            .stream(&mut reader, &mut sink, local_error, sftp_io_error)
            .await?;
        check_size(found.size, copied)?;
        sink.sync_all().await.map_err(local_error)?;
        let file = sink.into_std().await;
        if let Some(time) = found.modified_at.and_then(|at| u64::try_from(at).ok()) {
            let _ = file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_millis(time));
        }
        set_local_permissions(&file, existing.as_ref(), found.permissions);
        drop(file);
        fs::rename(&written, &target).await.map_err(local_error)
    }

    async fn local_state(&self, path: &Path) -> AppResult<Option<Metadata>> {
        match fs::symlink_metadata(path).await {
            Ok(metadata) => Ok(Some(metadata)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(local_error(error)),
        }
    }

    async fn stream(
        &self,
        source: &mut (dyn AsyncRead + Send + Unpin),
        sink: &mut (dyn AsyncWrite + Send + Unpin),
        write_error: fn(std::io::Error) -> AppError,
        read_error: fn(std::io::Error) -> AppError,
    ) -> AppResult<i64> {
        let mut buffer = vec![0; BUFFER_BYTES];
        let mut copied = 0;
        loop {
            let count = source.read(&mut buffer).await.map_err(read_error)?;
            if count == 0 {
                break;
            }
            sink.write_all(&buffer[..count])
                .await
                .map_err(write_error)?;
            copied += count as i64;
            self.update(false, |run| {
                // A file may have grown since it was compared.
                run.done_bytes += count as u64;
                run.total_bytes = run.total_bytes.max(run.done_bytes);
            });
        }
        sink.shutdown().await.map_err(write_error)?;
        Ok(copied)
    }

    async fn delete_all(&self) -> AppResult<()> {
        for row in &self.delete {
            if self.cancel.is_cancelled() {
                return Ok(());
            }
            self.update(false, |run| run.current = Some(row.path.clone()));
            let result = self.delete_one(row).await;
            self.settle(&row.path, result)?;
        }
        // Folders the original doesn't have go too, once nothing is left in them.
        let emptied: BTreeSet<&str> = self
            .delete
            .iter()
            .flat_map(|row| row.path.match_indices('/').map(|(end, _)| &row.path[..end]))
            .filter(|dir| !self.source_dirs.contains(*dir))
            .collect();
        for dir in emptied.into_iter().rev() {
            // Fails when something is still inside, which is the point.
            if self.upload {
                let _ = self.access.files.remove_dir(&self.remote(dir)).await;
            } else {
                let _ = fs::remove_dir(self.local(dir)).await;
            }
        }
        Ok(())
    }

    async fn delete_one(&self, row: &SyncRow) -> AppResult<()> {
        if self.upload {
            let path = self.remote(&row.path);
            let Some(found) = self.access.files.stat(&path).await? else {
                return Ok(());
            };
            check_unchanged(Some((found.size, found.modified_at)), row.remote)?;
            self.access.files.remove_file(&path).await
        } else {
            let path = self.local(&row.path);
            let Some(found) = self.local_state(&path).await? else {
                return Ok(());
            };
            check_unchanged(Some((Some(found.len()), modified_ms(&found))), row.local)?;
            fs::remove_file(&path).await.map_err(local_error)
        }
    }
}

/// Refuses to touch a file that isn't the one the user saw in the comparison. One that is gone
/// can simply be written again.
fn check_unchanged(
    now: Option<(Option<u64>, Option<i64>)>,
    compared: Option<FileState>,
) -> AppResult<()> {
    match (now, compared) {
        (None, _) => Ok(()),
        (Some((size, modified_at)), Some(file))
            if size.unwrap_or_default() == file.size && modified_at == file.modified_at =>
        {
            Ok(())
        }
        _ => Err(AppError::new(
            ErrorCode::SyncChanged,
            "This file changed after the folders were compared. Compare them again.",
        )),
    }
}

#[cfg(unix)]
fn local_permissions(metadata: &Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode())
}

/// Windows has nothing like them, so the server uses its own default.
#[cfg(not(unix))]
fn local_permissions(_metadata: &Metadata) -> Option<u32> {
    None
}

/// A replaced file keeps its permissions. A new one takes the server's, but others never get to
/// write to it.
#[cfg(unix)]
fn set_local_permissions(file: &std::fs::File, existing: Option<&Metadata>, remote: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    let mode = match existing {
        Some(existing) => Some(existing.permissions().mode() & 0o777),
        None => remote.map(|mode| mode & 0o755),
    };
    if let Some(mode) = mode {
        let _ = file.set_permissions(std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn set_local_permissions(_: &std::fs::File, _: Option<&Metadata>, _: Option<u32>) {}
