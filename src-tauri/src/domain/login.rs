//! Questions that commands ask on a server: who may sign in, what counts as a question, and
//! which failures mean that a registry wants a sign-in.

use super::{
    ids::{QuestionId, SavedLoginId, ServerId},
    text_enum,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

text_enum!(SwitchWith {
    Sudo => "sudo",
    // For accounts that may run nothing but `su` through sudo.
    SudoSu => "sudoSu",
    Su => "su",
});

/// Another account of the same server that does the work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunAs {
    pub with: SwitchWith,
    pub user: String,
}

impl RunAs {
    pub fn validated(self) -> AppResult<Self> {
        let user = self.user.trim();
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        if user.is_empty()
            || user.len() > 32
            || !user.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            || !user.chars().all(is_plain)
        {
            return Err(AppError::validation("This isn't a valid user name."));
        }
        Ok(Self {
            with: self.with,
            user: user.to_owned(),
        })
    }
}

/// Who wants to know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum LoginFor {
    /// Changing to another account.
    Account {
        user: String,
    },
    Registry {
        registry: String,
    },
    Code,
    Command,
}

/// A question that a command waits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LoginQuestion {
    pub id: QuestionId,
    pub server_id: ServerId,
    pub login: LoginFor,
    /// In the words of the program that asks.
    pub text: String,
    /// Not to be shown while it is typed.
    pub is_secret: bool,
    /// The same was asked just before, so the last answer wasn't accepted.
    pub is_again: bool,
}

/// An answer that the user chose to keep. The answer itself is in the vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedLogin {
    pub id: SavedLoginId,
    pub server_id: ServerId,
    /// What asked. The same words from something else aren't the same question.
    pub asker: String,
    pub question: String,
    #[serde(skip)]
    pub secret_ref: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SavedLoginView {
    pub id: SavedLoginId,
    pub server_id: ServerId,
    pub asker: String,
    pub question: String,
}

/// What the end of some output asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub text: String,
    pub is_secret: bool,
    /// Its words leave no doubt. Otherwise only a longer silence tells.
    pub is_sure: bool,
}

const MAX_QUESTION: usize = 300;
const SECRETS: [&str; 9] = [
    "password",
    "passphrase",
    "passcode",
    "token",
    "secret",
    "pin",
    "otp",
    "code",
    "รหัส",
];
const NAMES: [&str; 5] = ["username", "user name", "login", "email", "user"];
const CHOICES: [&str; 5] = ["yes/no", "y/n", "[y", "(y", "continue"];
/// How git and ssh begin their questions.
const STARTS: [&str; 5] = [
    "username for '",
    "password for '",
    "enter passphrase for ",
    "are you sure you want to continue connecting",
    "[sudo] password for ",
];

/// Text without colours and other control sequences.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '\u{1b}' {
            if rest.next_if_eq(&'[').is_some() {
                while rest.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
        } else if !c.is_control() {
            plain.push(c);
        }
    }
    plain.trim().to_owned()
}

fn has_word(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| {
        text.match_indices(word).any(|(at, _)| {
            // "pin" is not in "mapping".
            let before = text[..at].chars().next_back();
            let after = text[at + word.len()..].chars().next();
            let is_edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphabetic());
            !word.is_ascii() || (is_edge(before) && is_edge(after))
        })
    })
}

fn is_secret(lower: &str) -> bool {
    // "Username for 'https://token@…'" asks for a name.
    !NAMES.iter().any(|name| lower.starts_with(name)) && has_word(lower, &SECRETS)
}

/// Reads what the output since the last answer ends with.
pub fn asked(output: &str) -> Option<Asked> {
    let last = output.rsplit(['\n', '\r']).next().unwrap_or_default();
    let text = plain(last);
    let lower = text.to_lowercase();
    if text.chars().count() <= MAX_QUESTION && text.ends_with([':', '?', ']', ')', '>']) {
        let is_sure = text.ends_with([':', '?', ']', ')'])
            && (has_word(&lower, &SECRETS)
                || has_word(&lower, &NAMES)
                || CHOICES.iter().any(|choice| lower.contains(choice)));
        return Some(Asked {
            is_secret: is_secret(&lower),
            text,
            is_sure,
        });
    }
    // Questions go to the terminal and output takes a longer way, so the last of the output can
    // arrive behind the question.
    output.lines().rev().take(20).find_map(|line| {
        let line = plain(line);
        let lower = line.to_ascii_lowercase();
        let start = STARTS.iter().filter_map(|start| lower.find(start)).min()?;
        let question = &line[start..];
        let end = question.find(": ").or_else(|| question.find("? "))? + 1;
        Some(Asked {
            text: question[..end].chars().take(MAX_QUESTION).collect(),
            is_secret: is_secret(&lower[start..start + end]),
            is_sure: false,
        })
    })
}

/// How a question is kept. An address may carry a token in place of the name.
pub fn question_key(text: &str) -> String {
    let Some(start) = text.find("://").map(|at| at + 3) else {
        return text.to_owned();
    };
    let end = text[start..]
        .find(['/', '\'', '"', ' '])
        .map_or(text.len(), |at| start + at);
    match text[start..end].rfind('@') {
        Some(at) => format!("{}…{}", &text[..start], &text[start + at..]),
        None => text.to_owned(),
    }
}

/// The host in front of an image's name, or `None` for Docker Hub.
pub fn registry_of(image: &str) -> Option<&str> {
    let (host, _) = image.split_once('/')?;
    let is_host = host.contains(['.', ':']) || host == "localhost";
    is_host.then_some(host)
}

/// Whether a registry turned a command away for want of a sign-in. Returns the registry when the
/// output names it.
pub fn wants_registry_login(output: &str) -> Option<Option<String>> {
    const SIGNS: [&str; 7] = [
        "no basic auth credentials",
        "unauthorized: ",
        "401 unauthorized",
        "authentication required",
        "denied: requested access",
        "denied: access forbidden",
        "pull access denied",
    ];
    const ABOUT_IMAGES: [&str; 8] = [
        "unauthorized: ",
        "denied: ",
        "no basic auth",
        "failed to resolve",
        "failed to authorize",
        "failed to push",
        "pull access denied",
        "registry",
    ];
    let mut found = None;
    for line in output.lines().map(plain) {
        let lower = line.to_ascii_lowercase();
        let has = |signs: &[&str]| signs.iter().any(|sign| lower.contains(sign));
        // Package managers inside a build print a plain "401 Unauthorized" too.
        if !has(&SIGNS) || !has(&ABOUT_IMAGES) {
            continue;
        }
        let registry = line
            .split([' ', '"', '\'', ',', '(', ')', '='])
            .filter(|word| !word.contains("://auth."))
            .map(|word| {
                let word = word.strip_prefix("https://").unwrap_or(word);
                word.strip_prefix("http://").unwrap_or(word)
            })
            .filter_map(registry_of)
            .find(|host| is_registry(host));
        if registry.is_some() {
            return Some(registry.map(str::to_owned));
        }
        found = Some(None);
    }
    found
}

fn is_registry(host: &str) -> bool {
    host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(output: &str) -> Option<(String, bool, bool)> {
        asked(output).map(|asked| (asked.text, asked.is_secret, asked.is_sure))
    }

    #[test]
    fn questions_are_told_from_output() {
        for (output, text, is_secret, is_sure) in [
            (
                "[sudo] password for dev: ",
                "[sudo] password for dev:",
                true,
                true,
            ),
            ("Password: ", "Password:", true, true),
            (
                "Fetching\nUsername for 'https://git.example.com': ",
                "Username for 'https://git.example.com':",
                false,
                true,
            ),
            (
                "Password for 'https://dev@git.example.com': ",
                "Password for 'https://dev@git.example.com':",
                true,
                true,
            ),
            ("Username (dev): ", "Username (dev):", false, true),
            (
                "ED25519 key fingerprint is SHA256:x.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ",
                "Are you sure you want to continue connecting (yes/no/[fingerprint])?",
                false,
                true,
            ),
            (
                "Do you want to continue? [Y/n] ",
                "Do you want to continue? [Y/n]",
                false,
                true,
            ),
            ("\u{1b}[1mEnter OTP:\u{1b}[0m ", "Enter OTP:", true, true),
            ("Which one? ", "Which one?", false, false),
            ("Mapping: ", "Mapping:", false, false),
            // Output that arrived behind the question.
            (
                "Username for 'https://git.example.com': From origin\n",
                "Username for 'https://git.example.com':",
                false,
                false,
            ),
        ] {
            assert_eq!(
                seen(output),
                Some((text.into(), is_secret, is_sure)),
                "{output}"
            );
        }
        for output in [
            "",
            "Step 1/4 : FROM php\n",
            "Downloading 12%",
            "a password: \n",
        ] {
            assert_eq!(seen(output), None, "{output}");
        }
    }

    #[test]
    fn a_kept_question_holds_no_token() {
        assert_eq!(
            question_key("Password for 'https://secret-token@git.example.com':"),
            "Password for 'https://…@git.example.com':"
        );
        assert_eq!(question_key("Password:"), "Password:");
        assert_eq!(
            question_key("Username for 'https://git.example.com':"),
            "Username for 'https://git.example.com':"
        );
    }

    #[test]
    fn a_registry_that_wants_a_sign_in_is_recognized() {
        let host = |output| wants_registry_login(output);
        assert_eq!(host("no basic auth credentials"), Some(None));
        assert_eq!(
            host(
                "ERROR: failed to resolve source metadata for registry.example.com:5555/base/php:8: 401 Unauthorized"
            ),
            Some(Some("registry.example.com:5555".into()))
        );
        assert_eq!(
            host("Get \"https://registry.example.com:5555/v2/\": unauthorized: HTTP Basic"),
            Some(Some("registry.example.com:5555".into()))
        );
        assert_eq!(host("denied: access forbidden"), Some(None));
        for output in [
            "npm error 401 Unauthorized - GET https://npm.example.com/x",
            "permission denied while trying to connect to the Docker daemon socket",
            "fatal: Authentication failed for 'https://git.example.com/a.git/'",
        ] {
            assert_eq!(host(output), None, "{output}");
        }
        assert_eq!(
            registry_of("registry.example.com:5555/a/b"),
            Some("registry.example.com:5555")
        );
        assert_eq!(registry_of("library/php"), None);
    }

    #[test]
    fn a_user_name_is_no_option() {
        let user = |name: &str| {
            let with = SwitchWith::Sudo;
            RunAs {
                with,
                user: name.into(),
            }
            .validated()
        };
        assert_eq!(user(" root ").unwrap().user, "root");
        for bad in ["", "-u", "a b", "a;id", "$(id)"] {
            assert!(user(bad).is_err(), "{bad}");
        }
    }
}
