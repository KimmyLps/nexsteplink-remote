//! Lets the UI show folders the user chose in a native dialog, and nothing outside them.

use super::connections::lock;
use crate::{
    domain::{ids::LocalFolderId, now_ms},
    error::{AppError, AppResult, ErrorCode},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
    time::UNIX_EPOCH,
};
use tokio::fs;
use ts_rs::TS;

const MAX_ENTRIES: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalFolder {
    pub id: LocalFolderId,
    /// For display only. Commands take the id.
    pub path: String,
}

/// A place inside a chosen folder, named one component at a time.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalPlace {
    pub folder_id: LocalFolderId,
    pub path: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalEntry {
    pub name: String,
    pub is_directory: bool,
    pub size: Option<u64>,
    pub modified_at: Option<i64>,
}

#[derive(Default)]
pub struct LocalFileService {
    folders: Mutex<HashMap<LocalFolderId, PathBuf>>,
}

impl LocalFileService {
    /// Call only with a folder the user just chose.
    pub async fn allow(&self, folder: &Path) -> AppResult<LocalFolder> {
        let folder = fs::canonicalize(folder).await.map_err(unreadable)?;
        let id = LocalFolderId::new();
        let path = display(&folder);
        lock(&self.folders).insert(id, folder);
        Ok(LocalFolder { id, path })
    }

    pub async fn list(&self, place: &LocalPlace) -> AppResult<Vec<LocalEntry>> {
        let mut dir = fs::read_dir(self.resolve(place).await?)
            .await
            .map_err(unreadable)?;
        let mut entries = Vec::new();
        while let Some(entry) = dir.next_entry().await.map_err(unreadable)? {
            if entries.len() == MAX_ENTRIES {
                return Err(AppError::new(
                    ErrorCode::LimitReached,
                    "This folder has too many files to show.",
                ));
            }
            // Names that aren't valid text, and links that lead nowhere, can't be used.
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(metadata) = fs::metadata(entry.path()).await else {
                continue;
            };
            let modified = metadata
                .modified()
                .ok()
                .and_then(|at| at.duration_since(UNIX_EPOCH).ok());
            entries.push(LocalEntry {
                name,
                is_directory: metadata.is_dir(),
                size: metadata.is_file().then_some(metadata.len()),
                modified_at: modified.map(|since| (since.as_millis() as i64).min(now_ms())),
            });
        }
        Ok(entries)
    }

    /// The real folder behind `place`. Symlinks may not lead out of what the user chose.
    pub async fn resolve(&self, place: &LocalPlace) -> AppResult<PathBuf> {
        let root = lock(&self.folders)
            .get(&place.folder_id)
            .cloned()
            .ok_or_else(|| AppError::validation("Choose the folder again."))?;
        let mut path = root.clone();
        for name in &place.path {
            path.push(component(name)?);
        }
        let path = fs::canonicalize(path).await.map_err(unreadable)?;
        if !path.starts_with(&root) {
            return Err(AppError::validation(
                "This link leads outside the folder you chose. Choose that folder instead.",
            ));
        }
        Ok(path)
    }

    /// Files directly inside `place`.
    pub async fn files(&self, place: &LocalPlace, names: &[String]) -> AppResult<Vec<PathBuf>> {
        let mut files = Vec::with_capacity(names.len());
        for name in names {
            let mut inside = place.clone();
            inside.path.push(name.clone());
            self.resolve(&inside).await?;
            // The name the user sees, even when it is a link to a differently named file.
            files.push(self.resolve(place).await?.join(component(name)?));
        }
        Ok(files)
    }
}

fn component(name: &str) -> AppResult<&str> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(std::path::Component::Normal(part)), None) if part == name => Ok(name),
        _ => Err(AppError::validation("This name can't be used.")),
    }
}

fn unreadable(error: std::io::Error) -> AppError {
    let message = match error.kind() {
        std::io::ErrorKind::NotFound => "The file or folder on this computer no longer exists.",
        _ => "This folder on your computer can't be read.",
    };
    AppError::new(ErrorCode::LocalFileFailed, message)
}

/// Windows prefixes canonical paths with `\\?\`, which means nothing to the user.
pub(super) fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stays_inside_the_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = dir.path().join("chosen");
        std::fs::create_dir_all(chosen.join("sub")).unwrap();
        std::fs::write(chosen.join("sub/a.txt"), "abc").unwrap();
        std::fs::write(dir.path().join("private"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path(), chosen.join("out")).unwrap();

        let service = LocalFileService::default();
        let folder = service.allow(&chosen).await.unwrap();
        let place = |path: &[&str]| LocalPlace {
            folder_id: folder.id,
            path: path.iter().map(|part| (*part).to_owned()).collect(),
        };
        let entries = service.list(&place(&["sub"])).await.unwrap();
        assert_eq!(
            (entries[0].name.as_str(), entries[0].size),
            ("a.txt", Some(3))
        );
        assert!(
            service
                .files(&place(&["sub"]), &["a.txt".into()])
                .await
                .is_ok()
        );

        for bad in ["..", "sub/a.txt", "/etc", "", ".", "out"] {
            assert!(
                service.list(&place(&[bad])).await.is_err(),
                "{bad:?} was allowed"
            );
        }
        assert!(
            service
                .files(&place(&[]), &["../private".into()])
                .await
                .is_err()
        );
        let unknown = LocalPlace {
            folder_id: LocalFolderId::new(),
            path: vec![],
        };
        assert!(service.list(&unknown).await.is_err());
    }
}
