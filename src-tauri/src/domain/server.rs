use super::{
    ids::{GroupId, ServerId, TagId, VpnId},
    required_text, text_enum,
};
use crate::error::{AppError, AppResult, ErrorCode};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, net::Ipv6Addr};
use ts_rs::TS;

text_enum!(AuthMethod {
    Password => "password",
    PrivateKey => "private_key",
    Agent => "agent",
    KeyboardInteractive => "keyboard_interactive",
});

text_enum!(
    /// What a mistake on this server would cost. Production asks before running snippets.
    Environment {
        Production => "production",
        Staging => "staging",
        Development => "development",
    }
);

/// A stored server profile. `credential_ref` points into the OS vault and never leaves the core.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerProfile {
    pub id: ServerId,
    pub group_id: Option<GroupId>,
    pub name: String,
    pub environment: Environment,
    pub is_pinned: bool,
    /// Terminals go on at the server when the connection drops.
    #[serde(default)]
    pub keeps_work: bool,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    #[serde(skip)]
    pub credential_ref: Option<String>,
    pub identity_path: Option<String>,
    /// The saved server this one is reached through.
    pub jump_server_id: Option<ServerId>,
    /// The VPN inside the app that leads to it. Only for servers that are reached directly.
    #[serde(default)]
    pub vpn_id: Option<VpnId>,
    pub connect_timeout: u32,
    pub keepalive_interval: u32,
    pub terminal_type: String,
    pub notes: Option<String>,
    pub tag_ids: Vec<TagId>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// What the frontend may know about a server.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerView {
    pub id: ServerId,
    pub group_id: Option<GroupId>,
    pub name: String,
    pub environment: Environment,
    pub is_pinned: bool,
    /// Terminals go on at the server when the connection drops.
    pub keeps_work: bool,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    pub has_credential: bool,
    pub identity_path: Option<String>,
    /// The saved server this one is reached through.
    pub jump_server_id: Option<ServerId>,
    /// The VPN inside the app that leads to it. Only for servers that are reached directly.
    pub vpn_id: Option<VpnId>,
    pub connect_timeout: u32,
    pub keepalive_interval: u32,
    pub terminal_type: String,
    pub notes: Option<String>,
    pub tag_ids: Vec<TagId>,
}

impl From<ServerProfile> for ServerView {
    fn from(server: ServerProfile) -> Self {
        Self {
            has_credential: server.credential_ref.is_some(),
            id: server.id,
            group_id: server.group_id,
            name: server.name,
            environment: server.environment,
            is_pinned: server.is_pinned,
            keeps_work: server.keeps_work,
            hostname: server.hostname,
            port: server.port,
            username: server.username,
            auth_method: server.auth_method,
            identity_path: server.identity_path,
            jump_server_id: server.jump_server_id,
            vpn_id: server.vpn_id,
            connect_timeout: server.connect_timeout,
            keepalive_interval: server.keepalive_interval,
            terminal_type: server.terminal_type,
            notes: server.notes,
            tag_ids: server.tag_ids,
        }
    }
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerInput {
    pub group_id: Option<GroupId>,
    pub name: String,
    pub environment: Environment,
    pub is_pinned: bool,
    /// Terminals go on at the server when the connection drops.
    pub keeps_work: bool,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub auth_method: AuthMethod,
    pub identity_path: Option<String>,
    /// The saved server this one is reached through.
    pub jump_server_id: Option<ServerId>,
    /// The VPN inside the app that leads to it. Only for servers that are reached directly.
    pub vpn_id: Option<VpnId>,
    pub connect_timeout: u32,
    pub keepalive_interval: u32,
    pub terminal_type: String,
    pub notes: Option<String>,
    pub tag_ids: Vec<TagId>,
}

impl ServerInput {
    /// Returns a normalised copy, or the first problem found.
    pub fn validated(mut self) -> AppResult<Self> {
        self.name = required_text("Name", &self.name, 120)?;
        self.hostname = canonical_hostname(&self.hostname)?;
        self.username = required_text("Username", &self.username, 120)?;
        if self.port == 0 {
            return Err(AppError::validation("Port must be between 1 and 65535."));
        }
        if !(1..=300).contains(&self.connect_timeout) {
            return Err(AppError::validation(
                "Connection timeout must be between 1 and 300 seconds.",
            ));
        }
        if self.keepalive_interval > 600 {
            return Err(AppError::validation(
                "Keepalive must be between 0 and 600 seconds.",
            ));
        }
        let valid_terminal =
            |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+');
        self.terminal_type = required_text("Terminal type", &self.terminal_type, 64)?;
        if !self.terminal_type.chars().all(valid_terminal) {
            return Err(AppError::validation(
                "Terminal type can only use letters, numbers, - _ . and +.",
            ));
        }
        self.identity_path = match (self.auth_method, self.identity_path) {
            (AuthMethod::PrivateKey, Some(path)) if !path.trim().is_empty() => {
                if !std::path::Path::new(&path).is_absolute() || path.contains('\0') {
                    return Err(AppError::validation("Choose the private key file again."));
                }
                Some(path)
            }
            (AuthMethod::PrivateKey, _) => {
                return Err(AppError::validation("Choose a private key file."));
            }
            _ => None,
        };
        self.notes = self
            .notes
            .map(|notes| notes.trim().to_owned())
            .filter(|notes| !notes.is_empty());
        if self
            .notes
            .as_ref()
            .is_some_and(|notes| notes.chars().count() > 4000)
        {
            return Err(AppError::validation(
                "Notes must be 4000 characters or fewer.",
            ));
        }
        if self.jump_server_id.is_some() {
            self.vpn_id = None;
        }
        self.tag_ids.sort();
        self.tag_ids.dedup();
        Ok(self)
    }
}

/// How many servers a connection may pass through.
pub const MAX_JUMPS: usize = 8;

/// Checks that the way to `id` ends at a server reached directly. `jump_of` gives the server that
/// another one goes through.
pub fn check_jumps(
    id: ServerId,
    jump: Option<ServerId>,
    jump_of: impl Fn(ServerId) -> AppResult<Option<ServerId>>,
) -> AppResult<()> {
    let mut next = jump;
    for _ in 0..=MAX_JUMPS {
        match next {
            None => return Ok(()),
            Some(server) if server == id => {
                return Err(AppError::validation(
                    "A server can't be reached through itself.",
                ));
            }
            Some(server) => next = jump_of(server)?,
        }
    }
    Err(AppError::validation(format!(
        "A server can be reached through up to {MAX_JUMPS} others."
    )))
}

/// One spelling per host, so trust lookups can't miss because of case, a trailing dot,
/// brackets or an uncompressed IPv6 address.
pub fn canonical_hostname(input: &str) -> AppResult<String> {
    let host = required_text("Hostname", input, 255)?;
    let unbracketed = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(&host);
    let (address, zone) = match unbracketed.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (unbracketed, None),
    };
    if let Ok(ip) = address.parse::<Ipv6Addr>() {
        return Ok(match zone {
            Some(zone) => format!("{ip}%{zone}"),
            None => ip.to_string(),
        });
    }
    let host = host.trim_end_matches('.').to_lowercase();
    let invalid = |c: char| c.is_whitespace() || "/\\@:[]%?#".contains(c);
    if host.is_empty() || host.starts_with('-') || host.contains(invalid) {
        return Err(AppError::validation(
            "Enter a hostname or IP address, without a username or port.",
        ));
    }
    Ok(host)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerGroup {
    pub id: GroupId,
    pub name: String,
    pub parent_id: Option<GroupId>,
    pub sort_order: i32,
}

pub const GROUP_NAME_LENGTH: usize = 80;

/// The group a server belongs in, or none.
#[derive(Debug, Clone, Copy, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerPlace {
    pub server_id: ServerId,
    pub group_id: Option<GroupId>,
}

/// A deleted group and what was directly inside it, so that deleting it can be undone.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeletedGroup {
    pub group: ServerGroup,
    pub subgroups: Vec<ServerGroup>,
    pub server_ids: Vec<ServerId>,
}

fn has_sibling_named(groups: &[ServerGroup], group: &ServerGroup, name: &str) -> bool {
    let name = name.to_lowercase();
    groups.iter().any(|other| {
        other.id != group.id
            && other.parent_id == group.parent_id
            && other.name.to_lowercase() == name
    })
}

/// Two groups in the same place can't share a name, whatever its case.
pub fn check_group_name(groups: &[ServerGroup], group: &ServerGroup) -> AppResult<()> {
    if has_sibling_named(groups, group, &group.name) {
        return Err(AppError::new(
            ErrorCode::Conflict,
            "There is already a group with this name here.",
        ));
    }
    Ok(())
}

/// The group's own name, or that name with the first number that makes it unique.
pub fn free_group_name(groups: &[ServerGroup], group: &ServerGroup) -> String {
    let mut name = group.name.clone();
    let mut number = 2;
    while has_sibling_named(groups, group, &name) {
        let suffix = format!(" ({number})");
        let kept = GROUP_NAME_LENGTH - suffix.len();
        name = group.name.chars().take(kept).collect::<String>() + &suffix;
        number += 1;
    }
    name
}

/// Rejects a move that would place a group inside itself or one of its descendants.
pub fn check_group_parent(
    groups: &[ServerGroup],
    id: GroupId,
    parent_id: Option<GroupId>,
) -> AppResult<()> {
    let parents: HashMap<GroupId, Option<GroupId>> = groups
        .iter()
        .map(|group| (group.id, group.parent_id))
        .collect();
    let mut current = parent_id;
    let mut remaining = groups.len() + 1;
    while let Some(ancestor) = current {
        if ancestor == id || remaining == 0 {
            return Err(AppError::validation(
                "A group can't be moved inside itself.",
            ));
        }
        remaining -= 1;
        current = *parents
            .get(&ancestor)
            .ok_or_else(|| AppError::not_found("group"))?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerTag {
    pub id: TagId,
    pub name: String,
    pub color: Option<String>,
}

impl ServerTag {
    /// Returns a normalised copy, or the first problem found. Tag names ignore case.
    pub fn validated(mut self, tags: &[ServerTag]) -> AppResult<Self> {
        self.name = required_text("Tag name", &self.name, 40)?;
        validate_tag_color(self.color.as_deref())?;
        let name = self.name.to_lowercase();
        if tags
            .iter()
            .any(|tag| tag.id != self.id && tag.name.to_lowercase() == name)
        {
            return Err(AppError::new(
                ErrorCode::Conflict,
                "There is already a tag with this name.",
            ));
        }
        Ok(self)
    }
}

/// A deleted tag and where it was, so that deleting it can be undone.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeletedTag {
    pub tag: ServerTag,
    pub server_ids: Vec<ServerId>,
}

pub fn validate_tag_color(color: Option<&str>) -> AppResult<()> {
    let valid = |color: &str| {
        color.len() == 7
            && color.starts_with('#')
            && color[1..].chars().all(|c| c.is_ascii_hexdigit())
    };
    match color {
        Some(color) if !color.is_ascii() || !valid(color) => {
            Err(AppError::validation("Choose a colour like #0B7A70."))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames_are_canonical() {
        for (input, expected) in [
            (" Web-01.Example.COM. ", "web-01.example.com"),
            ("[2001:0DB8:0:0::1]", "2001:db8::1"),
            ("fe80::1%eth0", "fe80::1%eth0"),
            ("10.0.0.4", "10.0.0.4"),
        ] {
            assert_eq!(canonical_hostname(input).unwrap(), expected);
        }
        for input in ["", "root@host", "host:22", "a b", "-oProxy", "http://x"] {
            assert!(
                canonical_hostname(input).is_err(),
                "{input} should be rejected"
            );
        }
    }

    fn group(id: GroupId, parent_id: Option<GroupId>) -> ServerGroup {
        ServerGroup {
            id,
            name: "g".into(),
            parent_id,
            sort_order: 0,
        }
    }

    #[test]
    fn group_cycles_are_rejected() {
        let [a, b, c] = std::array::from_fn(|_| GroupId::new());
        let groups = [group(a, None), group(b, Some(a)), group(c, Some(b))];
        assert!(check_group_parent(&groups, a, Some(c)).is_err());
        assert!(check_group_parent(&groups, a, Some(a)).is_err());
        assert!(check_group_parent(&groups, c, Some(a)).is_ok());
        assert!(check_group_parent(&groups, c, Some(GroupId::new())).is_err());
    }

    #[test]
    fn tag_colors_must_be_hex() {
        assert!(validate_tag_color(Some("#0B7A70")).is_ok());
        assert!(validate_tag_color(None).is_ok());
        assert!(validate_tag_color(Some("red;}")).is_err());
        assert!(validate_tag_color(Some("#ééé")).is_err());
    }
}
