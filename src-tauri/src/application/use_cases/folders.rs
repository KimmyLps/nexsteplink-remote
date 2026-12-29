//! Finds the git branch of the folder a terminal is in, without typing anything in the terminal.

use crate::{
    application::ports::SshTransport,
    domain::{
        folder::{self, FolderInfo},
        path::shell_quote,
    },
    error::{AppError, AppResult},
};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const FOLDER: &str = include_str!("scripts/folder.sh");
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_FILE_BYTES: u64 = 4096;

pub(super) async fn remote(transport: &dyn SshTransport, folder: &str) -> AppResult<FolderInfo> {
    let script = format!("f={}\n{FOLDER}", shell_quote(folder)?);
    Ok(folder::read(&transport.run_script(&script, TIMEOUT).await?))
}

pub(super) async fn local(folder: String) -> AppResult<FolderInfo> {
    tokio::task::spawn_blocking(move || FolderInfo {
        branch: resolve(&folder).and_then(|folder| branch(&folder)),
        shell: None,
    })
    .await
    .map_err(|_| AppError::internal())
}

/// Turns the folder in a prompt or a shell's report into a path.
fn resolve(folder: &str) -> Option<PathBuf> {
    let path = match folder.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            std::env::home_dir()?.join(rest.trim_start_matches(['/', '\\']))
        }
        // Reports write a Windows folder as `/C:/Users`.
        _ if cfg!(windows) => folder.trim_start_matches('/').into(),
        _ => folder.into(),
    };
    path.is_absolute().then_some(path)
}

fn branch(folder: &Path) -> Option<String> {
    let root = folder
        .ancestors()
        .find(|folder| folder.join(".git").exists())?;
    let mut git = root.join(".git");
    if git.is_file() {
        // A worktree or submodule keeps its state elsewhere.
        let link = read(&git)?;
        git = root.join(link.strip_prefix("gitdir: ")?.trim_end());
    }
    folder::branch_of(&read(&git.join("HEAD"))?)
}

fn read(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let mut text = String::new();
    let file = File::open(path).ok()?;
    file.take(MAX_FILE_BYTES).read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn finds_the_branch_from_inside_a_repository_or_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("shop/app/ตะกร้า");
        fs::create_dir_all(&inside).unwrap();
        let of = async |folder: &Path| {
            let folder = folder.to_str().unwrap().to_owned();
            local(folder).await.unwrap().branch
        };
        assert_eq!(of(&inside).await, None);

        fs::create_dir_all(dir.path().join("shop/.git/worktrees/fix")).unwrap();
        fs::write(dir.path().join("shop/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(of(&inside).await.as_deref(), Some("main"));

        let tree = dir.path().join("fix");
        fs::create_dir(&tree).unwrap();
        fs::write(tree.join(".git"), "gitdir: ../shop/.git/worktrees/fix\n").unwrap();
        fs::write(
            dir.path().join("shop/.git/worktrees/fix/HEAD"),
            "ref: refs/heads/fix\n",
        )
        .unwrap();
        assert_eq!(of(&tree).await.as_deref(), Some("fix"));
        assert_eq!(of(Path::new("app")).await, None);
    }
}
