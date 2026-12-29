//! What the terminal shows about the folder it is in.

use serde::Serialize;
use ts_rs::TS;

const MAX_BRANCH_CHARS: usize = 200;
const SHORT_HASH: usize = 7;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FolderInfo {
    /// The git branch, or the start of the commit when no branch is checked out.
    pub branch: Option<String>,
    /// The name of the account's login shell, such as `bash`. Only for servers.
    pub shell: Option<String>,
}

/// Reads git's `HEAD` file. It comes from whoever made the repository, so only plain text is kept.
pub fn branch_of(head: &str) -> Option<String> {
    let head = head.lines().next()?.trim();
    let name = match head.strip_prefix("ref: ") {
        Some(name) => name.strip_prefix("refs/heads/").unwrap_or(name),
        None if head.len() >= 40 && head.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            &head[..SHORT_HASH]
        }
        None => return None,
    };
    let name: String = name
        .chars()
        .filter(|letter| !letter.is_control())
        .take(MAX_BRANCH_CHARS)
        .collect();
    (!name.is_empty()).then_some(name)
}

/// Reads the output of `scripts/folder.sh`.
pub fn read(text: &str) -> FolderInfo {
    let value = |marker: &str| text.lines().find_map(|line| line.strip_prefix(marker));
    let shell = value("@@shell ").and_then(|path| path.trim().rsplit('/').next());
    FolderInfo {
        branch: value("@@head ").and_then(branch_of),
        shell: shell.filter(|name| !name.is_empty()).map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_branch_or_the_commit() {
        let branch = |head| branch_of(head);
        assert_eq!(
            branch("ref: refs/heads/feature/ตะกร้า\n").as_deref(),
            Some("feature/ตะกร้า")
        );
        assert_eq!(
            branch("9ad7f31c0de19ad7f31c0de19ad7f31c0de19ad7").as_deref(),
            Some("9ad7f31")
        );
        assert_eq!(
            branch("ref: refs/heads/a\u{1b}[31mb").as_deref(),
            Some("a[31mb")
        );
        assert_eq!(branch("root:x:0:0"), None);
        assert_eq!(branch(""), None);
    }

    #[test]
    fn reads_what_the_script_prints() {
        let info = read("@@shell /usr/bin/zsh\n@@head ref: refs/heads/main\n");
        assert_eq!(info.shell.as_deref(), Some("zsh"));
        assert_eq!(info.branch.as_deref(), Some("main"));
        assert_eq!(read(""), FolderInfo::default());
    }
}
