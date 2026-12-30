//! One-way folder sync: what differs between a folder here and one on a server.

use super::{
    ids::{ServerId, SyncPairId},
    import::matches_pattern,
    path::remote_path,
    required_text,
    transfer::TransferDirection,
};
use crate::error::{AppError, AppResult, ErrorCode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

const MAX_EXCLUDES: usize = 100;
/// SFTP keeps whole seconds and FAT drives keep even ones.
const SAME_TIME_MS: i64 = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncPairInput {
    pub server_id: ServerId,
    pub name: String,
    /// Absolute, or below the user's home when it starts with `~/`.
    pub remote_path: String,
    /// Upload makes the server like this computer; download is the other way round.
    pub direction: TransferDirection,
    /// File and folder names to leave out anywhere in the tree. `*` and `?` are wildcards.
    pub excludes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS, Deserialize)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncPair {
    pub id: SyncPairId,
    #[serde(flatten)]
    pub content: SyncPairInput,
    /// For display only. It changes only through a native dialog.
    pub local_path: String,
    #[ts(type = "number | null")]
    pub last_synced_at: Option<i64>,
}

impl SyncPairInput {
    pub fn validated(mut self) -> AppResult<Self> {
        self.name = required_text("Name", &self.name, 120)?;
        let written = self.remote_path.trim();
        self.remote_path = match written.strip_prefix('~') {
            Some(rest) => format!(
                "~{}",
                remote_path(if rest.is_empty() { "/" } else { rest })?
            ),
            None => remote_path(written)?,
        };
        if matches!(self.remote_path.as_str(), "/" | "~/") {
            return Err(AppError::validation(
                "Choose a folder on the server, not all of it.",
            ));
        }
        let mut excludes = Vec::new();
        for name in self.excludes {
            let name = name.trim().trim_end_matches('/');
            if name.is_empty() {
                continue;
            }
            if name.contains(['/', '\\']) {
                return Err(AppError::validation(
                    "Leave out files by name, such as node_modules or *.log.",
                ));
            }
            let name = required_text("A name to leave out", name, 255)?;
            if !excludes.contains(&name) {
                excludes.push(name);
            }
        }
        if excludes.len() > MAX_EXCLUDES {
            return Err(AppError::validation(format!(
                "Up to {MAX_EXCLUDES} names can be left out."
            )));
        }
        self.excludes = excludes;
        Ok(self)
    }

    /// The remote folder's full path, given the home folder of the user on the server.
    pub fn remote_root(&self, home: &str) -> String {
        match self.remote_path.strip_prefix('~') {
            Some(rest) => format!("{}{rest}", home.trim_end_matches('/')),
            None => self.remote_path.clone(),
        }
    }

    pub fn leaves_out(&self, name: &str) -> bool {
        self.excludes
            .iter()
            .any(|pattern| matches_pattern(pattern, name))
    }
}

/// What is at one path, on one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Node {
    File(FileState),
    Directory,
    /// Links, devices and names the other side can't hold.
    Unusable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileState {
    #[ts(type = "number")]
    pub size: u64,
    #[ts(type = "number | null")]
    pub modified_at: Option<i64>,
}

/// Paths relative to the pair's folder, with `/` between names.
pub type Tree = BTreeMap<String, Node>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SyncSide {
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncRow {
    pub path: String,
    /// Missing on one side means the file is only on the other.
    pub local: Option<FileState>,
    pub remote: Option<FileState>,
    /// Which copy changed last, when both exist and their times say so.
    pub newer: Option<SyncSide>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Differences {
    pub rows: Vec<SyncRow>,
    /// Same size, different time: only their content can tell.
    pub unsure: Vec<SyncRow>,
    pub identical: usize,
    /// Links and special files, and files whose path is a folder on the other side.
    pub skipped: Vec<String>,
}

/// Whether something above `path` is a link, a file or a folder that couldn't be read on either
/// side. What is below it can't be compared, and above all must not look deleted.
fn is_out_of_reach(path: &str, trees: [&Tree; 2]) -> bool {
    path.match_indices('/').any(|(end, _)| {
        trees.iter().any(|tree| {
            tree.get(&path[..end])
                .is_some_and(|node| *node != Node::Directory)
        })
    })
}

pub fn compare(local: &Tree, remote: &Tree) -> Differences {
    let mut result = Differences::default();
    let only_remote = remote.keys().filter(|path| !local.contains_key(*path));
    for path in local.keys().chain(only_remote) {
        if is_out_of_reach(path, [local, remote]) {
            continue;
        }
        let file = |tree: &Tree| match tree.get(path) {
            Some(Node::File(state)) => Ok(Some(*state)),
            Some(other) => Err(*other),
            None => Ok(None),
        };
        let (here, there) = match (file(local), file(remote)) {
            // Folders are created when a file needs them.
            (Err(Node::Directory), Err(Node::Directory) | Ok(None))
            | (Ok(None), Err(Node::Directory)) => continue,
            (Ok(here), Ok(there)) => (here, there),
            _ => {
                result.skipped.push(path.clone());
                continue;
            }
        };
        let times = here
            .and_then(|state| state.modified_at)
            .zip(there.and_then(|state| state.modified_at));
        let same_time = times.is_some_and(|(here, there)| (here - there).abs() < SAME_TIME_MS);
        let row = SyncRow {
            path: path.clone(),
            local: here,
            remote: there,
            newer: times.filter(|_| !same_time).map(|(here, there)| {
                if here > there {
                    SyncSide::Local
                } else {
                    SyncSide::Remote
                }
            }),
        };
        match (here, there) {
            (Some(here), Some(there)) if here.size == there.size => {
                if same_time {
                    result.identical += 1;
                } else {
                    result.unsure.push(row);
                }
            }
            _ => result.rows.push(row),
        }
    }
    result
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncComparison {
    pub pair_id: SyncPairId,
    /// Sorted by path.
    pub rows: Vec<SyncRow>,
    pub identical: usize,
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SyncRunState {
    Running,
    /// Some files may still have failed.
    Finished,
    Cancelled,
    /// Stopped early because of `error`.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncFailure {
    pub path: String,
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncRun {
    pub pair_id: SyncPairId,
    pub state: SyncRunState,
    pub total_files: usize,
    pub done_files: usize,
    #[ts(type = "number")]
    pub total_bytes: u64,
    #[ts(type = "number")]
    pub done_bytes: u64,
    /// A file being copied right now.
    pub current: Option<String>,
    pub failures: Vec<SyncFailure>,
    pub error: Option<AppError>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: u64, seconds: i64) -> Node {
        Node::File(FileState {
            size,
            modified_at: Some(seconds * 1000),
        })
    }

    fn tree(nodes: &[(&str, Node)]) -> Tree {
        nodes
            .iter()
            .map(|(path, node)| ((*path).to_owned(), *node))
            .collect()
    }

    #[test]
    fn tells_new_changed_unsure_and_identical_apart() {
        let local = tree(&[
            ("dir", Node::Directory),
            ("dir/new", file(1, 10)),
            ("grown", file(5, 20)),
            ("same", file(3, 10)),
            ("touched", file(3, 10)),
            ("link", Node::Unusable),
            ("clash", Node::Directory),
            ("clash/below", file(1, 1)),
            ("locked/kept", file(1, 1)),
        ]);
        let remote = tree(&[
            ("grown", file(4, 10)),
            ("same", file(3, 11)),
            ("touched", file(3, 50)),
            ("extra", file(9, 1)),
            ("link", file(1, 1)),
            ("clash", file(1, 1)),
            ("locked", Node::Unusable),
        ]);
        let result = compare(&local, &remote);
        let rows: Vec<_> = result
            .rows
            .iter()
            .map(|row| {
                (
                    row.path.as_str(),
                    row.local.is_some(),
                    row.remote.is_some(),
                    row.newer,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("dir/new", true, false, None),
                ("grown", true, true, Some(SyncSide::Local)),
                ("extra", false, true, None),
            ]
        );
        assert_eq!(result.unsure[0].path, "touched");
        assert_eq!(result.unsure[0].newer, Some(SyncSide::Remote));
        assert_eq!(
            (result.identical, result.skipped),
            (1, ["clash", "link", "locked"].map(String::from).to_vec())
        );
    }

    #[test]
    fn exclusions_are_names_not_paths() {
        let input = |excludes: &[&str]| SyncPairInput {
            server_id: ServerId::new(),
            name: "Shop".into(),
            remote_path: "/srv//shop/".into(),
            direction: TransferDirection::Upload,
            excludes: excludes.iter().map(|&name| name.into()).collect(),
        };
        let pair = input(&[" node_modules/ ", "", "*.log", "*.log"])
            .validated()
            .unwrap();
        assert_eq!(pair.remote_path, "/srv/shop");
        let in_home = |path: &str| {
            let remote_path = path.into();
            SyncPairInput {
                remote_path,
                ..pair.clone()
            }
            .validated()
        };
        assert_eq!(
            in_home("~/www//").unwrap().remote_root("/home/a"),
            "/home/a/www"
        );
        assert!(in_home("~").is_err() && in_home("~bob/x").is_err());
        assert_eq!(pair.excludes, ["node_modules", "*.log"]);
        assert!(pair.leaves_out("a.log") && !pair.leaves_out("a.log.gz"));
        assert!(input(&["a/b"]).validated().is_err());
    }
}
