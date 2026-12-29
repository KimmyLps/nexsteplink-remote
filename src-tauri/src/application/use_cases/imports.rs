//! Brings servers over from OpenSSH and MobaXterm: a preview first, then only what was chosen.

use super::catalog::profile;
use crate::{
    application::ports::{GroupRepository, ImportBatch, ImportPlaces, ServerRepository},
    domain::{
        ids::{GroupId, ServerId, TunnelId},
        import::*,
        now_ms,
        on_connect::{MAX_COMMANDS, OnConnect, validated_commands},
        required_text,
        server::{
            AuthMethod, GROUP_NAME_LENGTH, MAX_JUMPS, ServerGroup, ServerInput, canonical_hostname,
            check_jumps,
        },
        tunnel::{Tunnel, TunnelInput, TunnelRoute},
    },
    error::{AppError, AppResult, ErrorCode},
};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use ts_rs::TS;

const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SERVERS: usize = 5000;
/// Keys OpenSSH tries when a server names none.
const DEFAULT_KEYS: [&str; 3] = ["id_rsa", "id_ecdsa", "id_ed25519"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ImportFormat {
    SshConfig,
    Mobaxterm,
}

/// A file found where its program normally keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportSource {
    pub format: ImportFormat,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportPreview {
    pub source: ImportSource,
    pub servers: Vec<ImportRow>,
    pub skipped: Vec<SkippedEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportRow {
    pub name: String,
    pub hostname: String,
    pub port: u16,
    /// Missing when the file doesn't say. A server can't be added without one.
    pub username: Option<String>,
    pub auth_method: AuthMethod,
    pub identity_path: Option<String>,
    /// Whether the key file is there. False without a key.
    pub identity_found: bool,
    pub folder: Vec<String>,
    pub commands: Vec<String>,
    pub tunnels: Vec<TunnelRoute>,
    /// The place in this list of the server it is reached through.
    pub jump: Option<usize>,
    /// A saved server with the same user, host and port.
    pub existing: Option<ServerId>,
    pub obstacle: Option<ImportObstacle>,
}

/// One server the user ticked, with any changes made in the preview.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportChoice {
    pub server: ServerInput,
    /// Groups to put it in, from the outside in. Missing ones are made. Empty keeps the group in
    /// `server`.
    pub folder: Vec<String>,
    pub commands: Vec<String>,
    pub tunnels: Vec<TunnelRoute>,
    /// The place among the choices of the server it is reached through, when that one is new too.
    pub jump: Option<usize>,
}

pub struct ImportService {
    pub servers: Arc<dyn ServerRepository>,
    pub groups: Arc<dyn GroupRepository>,
    pub places: Arc<ImportPlaces>,
}

impl ImportService {
    /// Files that can be read without asking the user where they are.
    pub async fn sources(&self) -> AppResult<Vec<ImportSource>> {
        let places = self.places.clone();
        blocking(move || {
            Ok([ImportFormat::SshConfig, ImportFormat::Mobaxterm]
                .into_iter()
                .filter_map(|format| {
                    let path = places.usual(format)?.to_string_lossy().into_owned();
                    Some(ImportSource { format, path })
                })
                .collect())
        })
        .await
    }

    /// Reads the file a program normally uses.
    pub async fn read(&self, format: ImportFormat) -> AppResult<ImportPreview> {
        let places = self.places.clone();
        let path = blocking(move || {
            places
                .usual(format)
                .ok_or_else(|| AppError::not_found("file"))
        })
        .await?;
        self.read_file(path).await
    }

    /// Call only with a file the user just chose. Its content says which program wrote it.
    pub async fn read_file(&self, path: PathBuf) -> AppResult<ImportPreview> {
        let places = self.places.clone();
        let (format, display, found) = blocking(move || {
            let text = places.text(&path)?;
            let bookmarks = |line: &str| line.trim().starts_with("[Bookmarks");
            let format = if text.lines().any(bookmarks) {
                ImportFormat::Mobaxterm
            } else {
                ImportFormat::SshConfig
            };
            let mut found = match format {
                ImportFormat::Mobaxterm => parse_mobaxterm(&text),
                ImportFormat::SshConfig => {
                    parse_ssh_config(&text, &mut |pattern| places.include(pattern))
                }
            };
            found.servers.truncate(MAX_SERVERS);
            let mut rows: Vec<_> = found
                .servers
                .into_iter()
                .map(|server| places.row(format, server))
                .collect();
            block_dead_ends(&mut rows);
            Ok((
                format,
                path.to_string_lossy().into_owned(),
                (rows, found.skipped),
            ))
        })
        .await?;
        let (mut servers, skipped) = found;
        let saved = self.servers.list().await?;
        for row in &mut servers {
            let has_jump = row.jump.is_some();
            row.existing = saved
                .iter()
                .find(|server| {
                    server.hostname == row.hostname
                        && server.port == row.port
                        && Some(&server.username) == row.username.as_ref()
                        && server.jump_server_id.is_some() == has_jump
                })
                .map(|server| server.id);
        }
        Ok(ImportPreview {
            source: ImportSource {
                format,
                path: display,
            },
            servers,
            skipped,
        })
    }

    /// Adds every chosen server, or none when one of them can't be added.
    pub async fn add(&self, choices: Vec<ImportChoice>) -> AppResult<Vec<ServerId>> {
        if choices.len() > MAX_SERVERS {
            return Err(AppError::validation(format!(
                "Up to {MAX_SERVERS} servers can be added at once."
            )));
        }
        let mut groups = self.groups.list().await?;
        let mut batch = ImportBatch::default();
        let jumps: Vec<Option<usize>> = choices.iter().map(|choice| choice.jump).collect();
        for choice in choices {
            // Without a name, a problem in a long list couldn't be found.
            let name = choice.server.name.clone();
            add_choice(&mut batch, &mut groups, choice).map_err(|mut error| {
                error.message = format!("{name}: {}", error.message);
                error
            })?;
        }
        let ids: Vec<ServerId> = batch.servers.iter().map(|server| server.id).collect();
        for (server, jump) in batch.servers.iter_mut().zip(jumps) {
            if let Some(jump) = jump {
                let id = ids.get(jump).copied();
                server.jump_server_id = Some(id.ok_or_else(|| AppError::not_found("jump server"))?);
            }
        }
        let saved = self.servers.list().await?;
        for server in &batch.servers {
            check_jumps(server.id, server.jump_server_id, |id| {
                let mut all = batch.servers.iter().chain(&saved);
                let found = all.find(|other| other.id == id);
                Ok(found
                    .ok_or_else(|| AppError::not_found("jump server"))?
                    .jump_server_id)
            })?;
        }
        self.servers.import(&batch).await?;
        Ok(ids)
    }
}

/// A server behind one that can't be used can't be used either, nor can servers in a circle.
fn block_dead_ends(rows: &mut [ImportRow]) {
    let blocked: Vec<bool> = rows
        .iter()
        .map(|row| {
            let mut next = row.jump;
            for _ in 0..=MAX_JUMPS {
                let Some(jump) = next else { return false };
                match rows.get(jump) {
                    Some(hop) if hop.obstacle.is_none() => next = hop.jump,
                    _ => return true,
                }
            }
            true
        })
        .collect();
    for (row, blocked) in rows.iter_mut().zip(blocked) {
        if blocked {
            row.obstacle.get_or_insert(ImportObstacle::JumpHost);
        }
    }
}

fn add_choice(
    batch: &mut ImportBatch,
    groups: &mut Vec<ServerGroup>,
    choice: ImportChoice,
) -> AppResult<()> {
    let (id, now) = (ServerId::new(), now_ms());
    let mut server = profile(id, choice.server.validated()?, None, now, now);
    let commands = validated_commands(choice.commands)?;
    for route in choice.tunnels {
        let content = TunnelInput {
            server_id: id,
            route,
            start_with_app: false,
        };
        batch.tunnels.push(Tunnel {
            id: TunnelId::new(),
            content: content.validated()?,
        });
    }
    let mut parent_id = None;
    for name in &choice.folder {
        let name = required_text("Group name", name, GROUP_NAME_LENGTH)?;
        let lower = name.to_lowercase();
        let known = groups
            .iter()
            .find(|group| group.parent_id == parent_id && group.name.to_lowercase() == lower);
        parent_id = Some(match known {
            Some(group) => group.id,
            None => {
                let group = ServerGroup {
                    id: GroupId::new(),
                    name,
                    parent_id,
                    sort_order: 0,
                };
                groups.push(group.clone());
                batch.groups.push(group.clone());
                group.id
            }
        });
    }
    server.group_id = parent_id.or(server.group_id);
    if !commands.is_empty() {
        batch.on_connect.push(OnConnect {
            server_id: id,
            commands,
            after_reconnect: true,
            in_splits: true,
        });
    }
    batch.servers.push(server);
    Ok(())
}

impl ImportPlaces {
    fn usual(&self, format: ImportFormat) -> Option<PathBuf> {
        let config = [self.home.join(".ssh").join("config")];
        let candidates = match format {
            ImportFormat::SshConfig => &config[..],
            ImportFormat::Mobaxterm => &self.mobaxterm,
        };
        candidates.iter().find(|path| path.is_file()).cloned()
    }

    fn text(&self, path: &Path) -> AppResult<String> {
        let unreadable = |message: &str| AppError::new(ErrorCode::ImportUnreadable, message);
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|_| unreadable("This file can't be read."))?;
        if bytes.len() as u64 > MAX_FILE_BYTES || bytes.contains(&0) {
            return Err(unreadable(
                "This file isn't an SSH config or a MobaXterm session file.",
            ));
        }
        Ok(String::from_utf8(bytes).unwrap_or_else(|error| (self.decode)(error.as_bytes())))
    }

    /// The files an `Include` line names. Relative ones are in `~/.ssh`, as in OpenSSH.
    fn include(&self, pattern: &str) -> Vec<String> {
        let pattern = self.expand(pattern);
        let mut paths = vec![PathBuf::new()];
        for part in self.home.join(".ssh").join(pattern).components() {
            let name = part.as_os_str().to_string_lossy();
            if !name.contains(['*', '?']) {
                paths.iter_mut().for_each(|path| path.push(part));
                continue;
            }
            paths = paths.iter().flat_map(|dir| matching(dir, &name)).collect();
        }
        paths
            .iter()
            .filter(|path| path.is_file())
            .filter_map(|path| self.text(path).ok())
            .collect()
    }

    fn expand(&self, path: &str) -> PathBuf {
        match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
                self.home.join(rest.trim_start_matches(['/', '\\']))
            }
            _ => path.into(),
        }
    }

    fn key_path(&self, written: &str) -> PathBuf {
        let home = self.home.to_string_lossy();
        // MobaXterm writes this for the drive it runs from.
        let written = match written.strip_prefix("_CurrentDrive_") {
            Some(rest) => format!("C:{}", rest.trim_start_matches(':')),
            None => written
                .replace("%d", &home)
                .replace("%u", &self.username)
                .replace("%%", "%"),
        };
        let path = self.expand(written.strip_suffix(".pub").unwrap_or(&written));
        self.home.join(path)
    }

    fn row(&self, format: ImportFormat, server: FoundServer) -> ImportRow {
        let from_openssh = format == ImportFormat::SshConfig;
        let mut identity = server.identity_file.map(|file| self.key_path(&file));
        if identity.is_none() && server.auth_method.is_none() && from_openssh {
            identity = DEFAULT_KEYS
                .iter()
                .map(|name| self.home.join(".ssh").join(name))
                .find(|path| path.is_file());
        }
        let auth_method = match (server.auth_method, &identity) {
            (Some(AuthMethod::PrivateKey) | None, Some(_)) => AuthMethod::PrivateKey,
            (Some(AuthMethod::PrivateKey) | None, None) => AuthMethod::Password,
            (Some(method), _) => method,
        };
        let identity = identity.filter(|_| auth_method == AuthMethod::PrivateKey);
        let hostname = canonical_hostname(&server.hostname);
        let commands = server.command.into_iter().take(MAX_COMMANDS).collect();
        ImportRow {
            name: server.name,
            obstacle: match &hostname {
                Ok(_) => server.obstacle,
                Err(_) => Some(ImportObstacle::InvalidAddress),
            },
            hostname: hostname.unwrap_or(server.hostname),
            port: server.port,
            username: server.username.or_else(|| {
                Some(self.username.clone()).filter(|name| from_openssh && !name.is_empty())
            }),
            auth_method,
            identity_found: identity.as_ref().is_some_and(|path| path.is_file()),
            identity_path: identity.map(|path| path.to_string_lossy().into_owned()),
            folder: server.folder,
            commands: validated_commands(commands).unwrap_or_default(),
            tunnels: server.tunnels,
            jump: server.jump,
            existing: None,
        }
    }
}

/// Entries of `dir` that fit a wildcard, in name order. Hidden ones need a leading dot.
fn matching(dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with('.') == pattern.starts_with('.') && matches_pattern(pattern, &name)
        })
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AppError::internal())?
}
