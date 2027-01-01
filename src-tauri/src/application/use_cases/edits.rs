//! Opens one text file of a server, and saves it without losing what somebody else wrote.

use super::{
    connections::{ManagedConnection, lock},
    remote_run::{self, Order, Talk, Work, quoted},
    sessions::FileAccess,
};
use crate::{
    application::{
        lifecycle::Lifecycle,
        ports::{RemoteFiles, WriteMode},
    },
    domain::{
        ids::ServerId,
        login::{Asked, RunAs, SwitchWith},
        now_ms,
        path::remote_path,
        secret::Secret,
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fmt::Write as _,
    sync::{Arc, Mutex, atomic::AtomicUsize},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use ts_rs::TS;

const SCRIPT: &str = include_str!("scripts/edit.sh");
/// Larger files are downloaded instead.
const MAX_BYTES: usize = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long a password typed to save a file also does for checking and reloading nginx. `sudo`
/// itself remembers it for about as long.
const HELD_FOR: Duration = Duration::from_mins(5);
const SBIN: &str = "PATH=$PATH:/usr/local/sbin:/usr/sbin:/sbin\n";

/// A file as it is on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditedFile {
    /// Lines end with `\n`, whatever they end with on the server.
    pub text: String,
    pub has_windows_lines: bool,
    /// Names these contents. Saving compares it with what is on the server by then.
    pub seen: String,
    /// Where the path leads when it is a link.
    pub real_path: String,
    /// The account can't write it, so it takes `sudo`.
    pub needs_root: bool,
    pub has_nginx: bool,
    /// When each earlier version was replaced, newest first.
    #[ts(type = "Array<number>")]
    pub versions: Vec<i64>,
}

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EditSave {
    pub text: String,
    pub has_windows_lines: bool,
    pub seen: String,
    pub as_root: bool,
    /// For `sudo`. Missing when it may not ask.
    pub password: Option<Secret>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum EditOutcome {
    Saved {
        seen: String,
        #[ts(type = "Array<number>")]
        versions: Vec<i64>,
    },
    /// Somebody else changed the file, so nothing was saved. This is what is there now.
    Moved {
        text: String,
        has_windows_lines: bool,
        seen: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NginxCheck {
    pub is_fine: bool,
    /// What nginx says is wrong.
    pub problem: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
}

type Held = HashMap<ServerId, (Secret, Instant)>;

pub struct EditService {
    lifecycle: Lifecycle,
    held: Arc<Mutex<Held>>,
    /// Files with changes that only the window knows.
    pub unsaved: AtomicUsize,
}

/// What the script found.
#[derive(Default)]
struct Found {
    needs_root: bool,
    has_nginx: bool,
    real_path: String,
    /// The folder of the earlier versions.
    kept: String,
    versions: Vec<i64>,
}

fn script(what: &str, path: &str, more: &[(&str, &str)]) -> String {
    let mut text = format!("what={what}\npath={}\n", quoted(path));
    for (name, value) in more {
        let _ = writeln!(text, "{name}={}", quoted(value));
    }
    text + SCRIPT
}

fn name_of(bytes: &[u8]) -> String {
    let mut name = String::new();
    for byte in Sha256::digest(bytes) {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

fn not_found() -> AppError {
    AppError::new(ErrorCode::SftpNotFound, "This file no longer exists.")
}

fn save_failed() -> AppError {
    AppError::new(
        ErrorCode::EditFailed,
        "The server couldn't write the file. The disk may be full or read only.",
    )
}

fn too_big() -> AppError {
    AppError::new(
        ErrorCode::EditTooBig,
        "Files up to 2 MB can be edited here.",
    )
}

/// The text of a file whose lines all end the same way, so that saving it changes nothing but
/// what the user changed.
fn as_text(bytes: Vec<u8>) -> AppResult<(String, bool)> {
    let not_text = || AppError::new(ErrorCode::EditNotText, "This isn't a UTF-8 text file.");
    let text = String::from_utf8(bytes).map_err(|_| not_text())?;
    if text.contains('\0') {
        return Err(not_text());
    }
    let returns = text.matches('\r').count();
    if returns == 0 {
        return Ok((text, false));
    }
    if returns == text.matches("\r\n").count() && returns == text.matches('\n').count() {
        return Ok((text.replace("\r\n", "\n"), true));
    }
    Err(not_text())
}

/// Types the password once, and gives up when `sudo` wants more than that.
struct SudoTalk {
    password: Option<Secret>,
    has_answered: bool,
    /// Why it gave up.
    missing: Option<ErrorCode>,
    text: Vec<u8>,
}

#[async_trait]
impl Talk for SudoTalk {
    fn output(&mut self, data: &[u8]) {
        if self.text.len() < MAX_BYTES {
            self.text.extend_from_slice(data);
        }
    }

    async fn answer(&mut self, asked: Option<&Asked>, is_switching: bool) -> Option<Secret> {
        if asked.is_none() || !is_switching || self.missing.is_some() {
            return std::future::pending().await;
        }
        if let Some(password) = self.password.take() {
            self.has_answered = true;
            return Some(password);
        }
        self.missing = Some(if self.has_answered {
            ErrorCode::SudoPasswordWrong
        } else {
            ErrorCode::SudoPasswordNeeded
        });
        None
    }

    fn withdraw(&mut self) {}

    fn switched(&mut self) {}
}

async fn read(files: &dyn RemoteFiles, path: &str) -> AppResult<Vec<u8>> {
    let mut bytes = Vec::new();
    files
        .open_read(path)
        .await?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| AppError::new(ErrorCode::SftpFailed, "The file couldn't be read."))?;
    if bytes.len() > MAX_BYTES {
        return Err(too_big());
    }
    Ok(bytes)
}

async fn write(files: &dyn RemoteFiles, path: &str, bytes: &[u8]) -> AppResult<()> {
    let mut file = files.open_write(path, WriteMode::Overwrite).await?;
    let written = async {
        file.write_all(bytes).await?;
        file.shutdown().await
    };
    written.await.map_err(|_| save_failed())
}

impl EditService {
    pub fn new(lifecycle: Lifecycle) -> Self {
        Self {
            lifecycle,
            held: Arc::default(),
            unsaved: AtomicUsize::new(0),
        }
    }

    async fn ask(
        &self,
        connection: &ManagedConnection,
        what: &str,
        path: &str,
        more: &[(&str, &str)],
    ) -> AppResult<Found> {
        let script = script(what, path, more);
        let output = connection.transport.run_script(&script, TIMEOUT).await?;
        let mut found = Found::default();
        for line in output.lines() {
            match line.split_once(' ').unwrap_or((line, "")) {
                ("gone", _) => return Err(not_found()),
                ("failed", _) => return Err(save_failed()),
                ("root", _) => found.needs_root = true,
                ("nginx", _) => found.has_nginx = true,
                ("file", file) => file.clone_into(&mut found.real_path),
                ("kept", kept) => kept.clone_into(&mut found.kept),
                ("copy", at) => found.versions.extend(at.parse::<i64>()),
                _ => {}
            }
        }
        if found.kept.is_empty() {
            return Err(AppError::new(
                ErrorCode::EditFailed,
                "The server didn't say where earlier versions are kept.",
            ));
        }
        Ok(found)
    }

    /// Runs a script as root. Returns what it prints and how it ended.
    async fn as_root(
        &self,
        connection: &Arc<ManagedConnection>,
        script: String,
        password: Option<Secret>,
    ) -> AppResult<(String, Option<u32>)> {
        let server = connection.server.id;
        let typed = password.filter(|typed| !typed.expose().is_empty());
        let run_as = (connection.server.username != "root").then(|| RunAs {
            with: SwitchWith::Sudo,
            user: "root".to_owned(),
        });
        let mut talk = SudoTalk {
            password: typed.clone().or_else(|| self.held(server)),
            has_answered: false,
            missing: None,
            text: Vec::new(),
        };
        let order = Order {
            folder: None,
            work: &Work::BuiltIn(script),
            run_as: run_as.as_ref(),
            limit: Some(TIMEOUT),
        };
        let result = remote_run::run(connection, &self.lifecycle, &order, &mut talk).await;
        let code = match (result, talk.missing) {
            (Ok(code), _) => code,
            (Err(_), Some(missing)) => {
                lock(&self.held).remove(&server);
                let message = if missing == ErrorCode::SudoPasswordWrong {
                    "sudo didn't accept this password."
                } else {
                    "sudo needs a password."
                };
                return Err(AppError::new(missing, message));
            }
            (Err(mut error), None) => {
                if error.code == ErrorCode::ReleaseSwitchFailed {
                    error.code = ErrorCode::SudoRefused;
                }
                return Err(error);
            }
        };
        if let Some(typed) = typed.filter(|_| talk.has_answered) {
            self.hold(server, typed);
        }
        Ok((String::from_utf8_lossy(&talk.text).into_owned(), code))
    }

    fn held(&self, server: ServerId) -> Option<Secret> {
        let held = lock(&self.held);
        let (password, until) = held.get(&server)?;
        (Instant::now() < *until).then(|| password.clone())
    }

    fn hold(&self, server: ServerId, password: Secret) {
        lock(&self.held).insert(server, (password, Instant::now() + HELD_FOR));
        let held = self.held.clone();
        let stop = self.lifecycle.child_token();
        self.lifecycle.spawn(async move {
            tokio::select! {
                () = tokio::time::sleep(HELD_FOR) => {}
                () = stop.cancelled() => {}
            }
            lock(&held).retain(|_, (_, until)| Instant::now() < *until);
        });
    }

    /// Puts what is in the file into `old`, and `new` into the file. `false` when the file isn't
    /// what the user saw. The outer `Option` of `root` says whether root does it.
    async fn place(
        &self,
        connection: &Arc<ManagedConnection>,
        path: &str,
        more: &[(&str, &str)],
        root: Option<Option<Secret>>,
    ) -> AppResult<bool> {
        let script = script("place", path, more);
        let output = match root {
            Some(password) => self.as_root(connection, script, password).await?.0,
            None => connection.transport.run_script(&script, TIMEOUT).await?,
        };
        match output.lines().last().unwrap_or_default() {
            "saved" => Ok(true),
            "moved" => Ok(false),
            "gone" => Err(not_found()),
            _ => Err(save_failed()),
        }
    }

    /// Reads a file that only root may read, through a copy that the account may read.
    async fn read_as_root(
        &self,
        access: &FileAccess,
        path: &str,
        password: Option<Secret>,
    ) -> AppResult<Vec<u8>> {
        let connection = &access.connection;
        let turn = now_ms().to_string();
        let turns = [("turn", turn.as_str())];
        let kept = self.ask(connection, "prepare", path, &turns).await?.kept;
        let old = format!("{kept}/old.{turn}");
        let more = [("old", old.as_str()), ("seen", ""), ("new", "")];
        let bytes = match self.place(connection, path, &more, Some(password)).await {
            Ok(_) => read(access.files.as_ref(), &old).await,
            Err(error) => Err(error),
        };
        let _ = self.ask(connection, "forget", path, &turns).await;
        bytes
    }

    /// `as_root` is for a file that the account may not read.
    pub async fn open(
        &self,
        access: &FileAccess,
        path: &str,
        as_root: bool,
        password: Option<Secret>,
    ) -> AppResult<EditedFile> {
        let path = remote_path(path)?;
        let files = access.files.as_ref();
        let stat = files.stat(&path).await?.ok_or_else(not_found)?;
        if stat.is_directory {
            return Err(AppError::validation("This is a folder."));
        }
        if stat.size.is_some_and(|size| size > MAX_BYTES as u64) {
            return Err(too_big());
        }
        let bytes = if as_root {
            self.read_as_root(access, &path, password).await?
        } else {
            read(files, &path).await.map_err(|error| {
                if error.code == ErrorCode::SftpPermissionDenied {
                    return AppError::new(
                        ErrorCode::EditNeedsRoot,
                        "Only root may read this file.",
                    );
                }
                error
            })?
        };
        let seen = name_of(&bytes);
        let (text, has_windows_lines) = as_text(bytes)?;
        let found = self.ask(&access.connection, "look", &path, &[]).await?;
        Ok(EditedFile {
            text,
            has_windows_lines,
            seen,
            real_path: found.real_path,
            needs_root: found.needs_root || as_root,
            has_nginx: found.has_nginx,
            versions: found.versions,
        })
    }

    pub async fn save(
        &self,
        access: &FileAccess,
        path: &str,
        save: EditSave,
    ) -> AppResult<EditOutcome> {
        let path = remote_path(path)?;
        let (files, connection) = (access.files.as_ref(), &access.connection);
        let text = if save.has_windows_lines {
            save.text.replace('\n', "\r\n")
        } else {
            save.text
        };
        if text.len() > MAX_BYTES {
            return Err(too_big());
        }
        // Without it nothing would be compared.
        if save.seen.len() != 64 {
            return Err(AppError::validation("The file wasn't opened first."));
        }
        let turn = now_ms().to_string();
        let turns = [("turn", turn.as_str())];
        let kept = self.ask(connection, "prepare", &path, &turns).await?.kept;
        let (new, old) = (format!("{kept}/new.{turn}"), format!("{kept}/old.{turn}"));
        let work = async {
            write(files, &new, text.as_bytes()).await?;
            let more = [
                ("old", old.as_str()),
                ("new", new.as_str()),
                ("seen", save.seen.as_str()),
            ];
            let root = save.as_root.then_some(save.password);
            if self.place(connection, &path, &more, root).await? {
                return Ok(None);
            }
            read(files, &old).await.map(Some)
        };
        let result: AppResult<Option<Vec<u8>>> = work.await;
        if matches!(result, Ok(None)) {
            // The file is saved, whatever happens to the copy.
            let found = self.ask(connection, "finish", &path, &turns).await;
            return Ok(EditOutcome::Saved {
                seen: name_of(text.as_bytes()),
                versions: found.map(|found| found.versions).unwrap_or_default(),
            });
        }
        let _ = self.ask(connection, "forget", &path, &turns).await;
        let bytes = result?.unwrap_or_default();
        let seen = name_of(&bytes);
        let (text, has_windows_lines) = as_text(bytes)?;
        Ok(EditOutcome::Moved {
            text,
            has_windows_lines,
            seen,
        })
    }

    /// The text of an earlier version.
    pub async fn version(&self, access: &FileAccess, path: &str, at: i64) -> AppResult<String> {
        let path = remote_path(path)?;
        let found = self.ask(&access.connection, "look", &path, &[]).await?;
        if !found.versions.contains(&at) {
            return Err(AppError::not_found("earlier version"));
        }
        let bytes = read(access.files.as_ref(), &format!("{}/{at}", found.kept)).await?;
        Ok(as_text(bytes)?.0)
    }

    /// Lets nginx read its settings without using them.
    pub async fn check_nginx(
        &self,
        access: &FileAccess,
        password: Option<Secret>,
    ) -> AppResult<NginxCheck> {
        let script = format!("{SBIN}nginx -t 2>&1\n");
        let (output, code) = self.as_root(&access.connection, script, password).await?;
        Ok(nginx_check(&output, code == Some(0)))
    }

    /// Settings with a mistake are never loaded, whoever changed them since the check.
    pub async fn reload_nginx(
        &self,
        access: &FileAccess,
        password: Option<Secret>,
    ) -> AppResult<()> {
        let script = format!(
            "{SBIN}nginx -t 2>&1 || exit 1\n\
             if systemctl is-active --quiet nginx 2>/dev/null; then\n\
               systemctl reload nginx 2>&1\n\
             else\n\
               nginx -s reload 2>&1\n\
             fi\n"
        );
        let (output, code) = self.as_root(&access.connection, script, password).await?;
        if code == Some(0) {
            return Ok(());
        }
        let last = output.lines().rfind(|line| !line.trim().is_empty());
        let said: String = last.unwrap_or_default().chars().take(300).collect();
        Err(AppError::new(ErrorCode::NginxFailed, said))
    }
}

fn nginx_check(output: &str, is_fine: bool) -> NginxCheck {
    let mut check = NginxCheck {
        is_fine,
        problem: None,
        file: None,
        line: None,
    };
    if is_fine {
        return check;
    }
    let serious = ["[emerg]", "[crit]", "[alert]", "[error]"];
    let said = output
        .lines()
        .find(|line| serious.iter().any(|level| line.contains(level)))
        .or_else(|| output.lines().rfind(|line| !line.trim().is_empty()))
        .unwrap_or_default();
    let said = said.split_once("] ").map_or(said, |(_, said)| said);
    // Some versions put `123#123: ` in front.
    let said = match said.split_once("#") {
        Some((process, rest)) if process.parse::<u32>().is_ok() => {
            rest.split_once(": ").map_or(said, |(_, said)| said)
        }
        _ => said,
    };
    // `unknown directive "x" in /etc/nginx/nginx.conf:12`
    let place = said.rsplit_once(" in ").and_then(|(said, place)| {
        let (file, line) = place.trim().rsplit_once(':')?;
        Some((said, file, line.parse().ok()?))
    });
    let said = match place {
        Some((said, file, line)) => {
            check.file = Some(file.to_owned());
            check.line = Some(line);
            said
        }
        None => said,
    };
    check.problem = Some(said.trim().chars().take(300).collect());
    check
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_ends() {
        assert_eq!(as_text(b"a\nb".to_vec()).unwrap(), ("a\nb".into(), false));
        assert_eq!(as_text(b"a\r\n".to_vec()).unwrap(), ("a\n".into(), true));
        for odd in [&b"a\r\nb\n"[..], b"a\rb", b"a\0", b"\xa1\xa2"] {
            let error = as_text(odd.to_vec()).unwrap_err();
            assert_eq!(error.code, ErrorCode::EditNotText);
        }
    }

    #[test]
    fn nginx_names_the_line() {
        let check = nginx_check(
            "nginx: [warn] something\n\
             nginx: [emerg] 20462#20462: invalid number of arguments in \"listen\" directive in /etc/nginx/shop.conf:4\n\
             nginx: configuration file /etc/nginx/nginx.conf test failed\n",
            false,
        );
        assert_eq!(check.file.as_deref(), Some("/etc/nginx/shop.conf"));
        assert_eq!(check.line, Some(4));
        assert_eq!(
            check.problem.as_deref(),
            Some("invalid number of arguments in \"listen\" directive")
        );
        assert!(nginx_check("", true).is_fine);
    }
}
