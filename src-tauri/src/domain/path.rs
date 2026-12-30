//! Path rules for names and locations that arrive from the UI or a remote server.

use crate::error::{AppError, AppResult};

/// Parses an absolute remote path. `..` is refused rather than resolved, because the
/// server may resolve it differently when symlinks are involved.
pub fn remote_path(input: &str) -> AppResult<String> {
    if !input.starts_with('/') || input.contains('\0') || input.len() > 4096 {
        return Err(AppError::validation("That isn't a valid remote path."));
    }
    let mut path = String::with_capacity(input.len());
    for part in input
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
    {
        if part == ".." {
            return Err(AppError::validation("Remote paths can't contain \"..\"."));
        }
        path.push('/');
        path.push_str(part);
    }
    if path.is_empty() {
        path.push('/');
    }
    Ok(path)
}

/// Makes text safe to put in a script as one word. Control characters have no place in what is quoted.
pub fn shell_quote(text: &str) -> AppResult<String> {
    if text.is_empty() || text.len() > 4096 || text.contains(char::is_control) {
        return Err(AppError::validation("That isn't a valid folder."));
    }
    Ok(format!("'{}'", text.replace('\'', r"'\''")))
}

/// A whole path, or one that begins in the home of the account. Its characters are left alone,
/// because the name of a file may hold nearly anything.
pub fn is_absolute_or_home(path: &str) -> bool {
    let rest = path.strip_prefix("~/").or_else(|| path.strip_prefix('/'));
    rest.is_some_and(|rest| !rest.is_empty() && !rest.ends_with('/'))
        && path.len() <= 1000
        && !path.contains(char::is_control)
}

/// Checks a single file or folder name.
pub fn remote_name(input: &str) -> AppResult<&str> {
    let bad = input.is_empty()
        || matches!(input, "." | "..")
        || input.contains(['/', '\0'])
        || input.len() > 255;
    if bad {
        return Err(AppError::validation("Enter a name without \"/\"."));
    }
    Ok(input)
}

pub fn join_remote(dir: &str, name: &str) -> AppResult<String> {
    let name = remote_name(name)?;
    Ok(if dir == "/" {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    })
}

pub fn split_remote(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some((dir, name)) => (dir, name),
        None => ("/", path),
    }
}

/// Turns a server-supplied name into one that is safe to create in a local folder on any OS.
pub fn local_name(remote: &str) -> String {
    let cleaned: String = remote
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']);
    let stem = cleaned
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    if cleaned.is_empty() {
        "_".to_owned()
    } else if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered("COM")
        || numbered("LPT")
    {
        format!("_{cleaned}")
    } else {
        cleaned.to_owned()
    }
}

/// `report.txt` → `report (2).txt`, used when the user keeps both files.
pub fn numbered_name(name: &str, n: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem} ({n}).{extension}"),
        _ => format!("{name} ({n})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_paths_are_normalised_or_refused() {
        assert_eq!(remote_path("//var/./log/").unwrap(), "/var/log");
        assert_eq!(remote_path("/").unwrap(), "/");
        for bad in ["", "etc", "/a/../b", "/a\0b"] {
            assert!(remote_path(bad).is_err());
        }
        assert!(join_remote("/srv", "../etc").is_err());
        assert_eq!(join_remote("/", "a").unwrap(), "/a");
        assert_eq!(split_remote("/a"), ("/", "a"));
        assert_eq!(split_remote("/a/b"), ("/a", "b"));
    }

    #[test]
    fn hostile_remote_names_stay_inside_the_download_folder() {
        assert_eq!(local_name("..\\..\\evil.exe"), ".._.._evil.exe");
        assert_eq!(local_name("../x"), ".._x");
        assert_eq!(local_name(".."), "_");
        assert_eq!(local_name("con.txt"), "_con.txt");
        assert_eq!(local_name("a:b"), "a_b");
        assert_eq!(local_name("รายงาน.pdf"), "รายงาน.pdf");
    }

    #[test]
    fn numbered_names_keep_the_extension() {
        assert_eq!(numbered_name("a.tar.gz", 2), "a.tar (2).gz");
        assert_eq!(numbered_name(".bashrc", 2), ".bashrc (2)");
    }
}
