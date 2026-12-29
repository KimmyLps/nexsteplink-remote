//! Reads servers out of other programs' files. Passwords are never looked at.

use super::{
    server::AuthMethod,
    tunnel::{TunnelKind, TunnelRoute, TunnelTarget},
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_INCLUDE_DEPTH: usize = 16;

/// A server as its file describes it, before anything is checked or saved.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FoundServer {
    pub name: String,
    pub hostname: String,
    pub port: u16,
    pub username: Option<String>,
    /// Missing when the file doesn't say.
    pub auth_method: Option<AuthMethod>,
    /// As written, with the tokens the format allows still in it.
    pub identity_file: Option<String>,
    /// Folders from the outside in.
    pub folder: Vec<String>,
    pub command: Option<String>,
    pub tunnels: Vec<TunnelRoute>,
    /// The place in the list of the server this one is reached through.
    pub jump: Option<usize>,
    pub obstacle: Option<ImportObstacle>,
}

/// Why a server that was found can't be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ImportObstacle {
    /// Reached through another server, which can't be used itself.
    JumpHost,
    /// Reached through a program or proxy on this computer.
    Proxy,
    /// The hostname or port can't be used.
    InvalidAddress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SkipReason {
    /// A `Host` line with wildcards. Its settings still apply to the servers it matches.
    Pattern,
    /// Settings behind `Match` depend on conditions that aren't evaluated.
    Match,
    /// Not an SSH session.
    OtherKind,
    /// The line couldn't be understood.
    Unreadable,
    /// An included file couldn't be read.
    MissingInclude,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SkippedEntry {
    pub name: String,
    pub reason: SkipReason,
}

#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub servers: Vec<FoundServer>,
    pub skipped: Vec<SkippedEntry>,
}

impl Found {
    fn skip(&mut self, name: impl Into<String>, reason: SkipReason) {
        let entry = SkippedEntry {
            name: name.into(),
            reason,
        };
        if !self.skipped.contains(&entry) {
            self.skipped.push(entry);
        }
    }
}

// OpenSSH client configuration (ssh_config).

/// Settings under one `Host` line, or at the top of the file.
struct Block {
    /// Every line here must match: an included file adds its own to the one that includes it.
    conditions: Vec<Vec<String>>,
    options: Vec<(String, Vec<String>)>,
}

impl Block {
    fn applies_to(&self, host: &str) -> bool {
        self.conditions.iter().all(|patterns| {
            let matching = |pattern: &&String| match pattern.strip_prefix('!') {
                Some(refused) => matches_pattern(refused, host),
                None => matches_pattern(pattern, host),
            };
            let mut hits = patterns.iter().filter(matching).peekable();
            hits.peek().is_some() && hits.all(|pattern| !pattern.starts_with('!'))
        })
    }
}

/// `*` stands for any text and `?` for one character. Case doesn't matter in host names.
pub fn matches_pattern(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
            }
            Some(&c) if c == '?' || c == text[t] => {
                p += 1;
                t += 1;
            }
            _ => match star {
                // Let the last star take one more character.
                Some((at, taken)) => {
                    star = Some((at, taken + 1));
                    p = at + 1;
                    t = taken + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// Splits a line into its keyword and arguments. `None` when a quote isn't closed.
fn words(line: &str) -> Option<Vec<String>> {
    let mut words: Vec<String> = Vec::new();
    let mut chars = line.trim().chars().peekable();
    while let Some(&next) = chars.peek() {
        if next.is_whitespace() || (next == '=' && words.len() == 1) {
            chars.next();
            continue;
        }
        if next == '#' {
            break;
        }
        let (mut word, mut quoted) = (String::new(), false);
        while let Some(&c) = chars.peek() {
            if c == '"' {
                quoted = !quoted;
            } else if !quoted && (c.is_whitespace() || (c == '=' && words.is_empty())) {
                break;
            } else {
                word.push(c);
            }
            chars.next();
        }
        if quoted {
            return None;
        }
        words.push(word);
    }
    Some(words)
}

/// Reads an `ssh_config`. `include` returns the text of the files an `Include` names, or nothing
/// when there are none.
pub fn parse_ssh_config(text: &str, include: &mut dyn FnMut(&str) -> Vec<String>) -> Found {
    let mut reader = ConfigReader {
        blocks: vec![],
        hosts: vec![],
        found: Found::default(),
        include,
    };
    reader.read(text, &[], 0);
    let ConfigReader {
        blocks,
        hosts,
        mut found,
        ..
    } = reader;
    let mut seen: Vec<String> = Vec::new();
    for names in hosts {
        let mut added: Vec<FoundServer> = Vec::new();
        for name in names {
            if seen.contains(&name) {
                continue;
            }
            let server = resolve(&name, &blocks);
            seen.push(name);
            // `Host web web.example.com` is one server with two names.
            let same = |other: &FoundServer| {
                (&other.hostname, other.port) == (&server.hostname, server.port)
            };
            if !added.iter().any(same) {
                added.push(server);
            }
        }
        found.servers.append(&mut added);
    }
    // Servers that are only named as a jump server join the list, and may have one themselves.
    let mut index = 0;
    while index < found.servers.len() {
        let server = &found.servers[index];
        if server.jump.is_none()
            && let Some(way) = way_to(&server.name, &blocks)
        {
            let hops = way.split(',').map(|hop| jump_host(hop, &blocks));
            match hops.collect() {
                Some(hops) => link_jumps(&mut found.servers, index, hops),
                None => found.servers[index].obstacle = Some(ImportObstacle::JumpHost),
            }
        }
        index += 1;
    }
    found
}

/// The first value given for a setting by the blocks that apply to a host.
fn setting<'a>(name: &str, blocks: &'a [Block], keyword: &str) -> Option<&'a Vec<String>> {
    let applying = blocks.iter().filter(|block| block.applies_to(name));
    let mut options = applying.flat_map(|block| &block.options);
    options
        .find(|(key, _)| key == keyword)
        .map(|(_, values)| values)
}

/// `ProxyJump`, or the same thing said with `ProxyCommand ssh -W %h:%p host`.
fn way_to(name: &str, blocks: &[Block]) -> Option<String> {
    if let Some(way) = setting(name, blocks, "proxyjump").and_then(|values| values.first()) {
        return Some(way.clone()).filter(|way| !way.eq_ignore_ascii_case("none"));
    }
    let mut words = setting(name, blocks, "proxycommand")?.iter();
    let program = words.next()?.rsplit(['/', '\\']).next()?;
    if !matches!(program, "ssh" | "ssh.exe") {
        return None;
    }
    let (mut host, mut user, mut port, mut forwards) = (None, None, None, false);
    while let Some(word) = words.next() {
        match word.as_str() {
            "-W" => forwards = matches!(words.next()?.as_str(), "%h:%p" | "[%h]:%p"),
            "-l" => user = words.next(),
            "-p" => port = words.next(),
            "-q" | "-x" | "-a" | "-T" => {}
            _ if !word.starts_with('-') && host.is_none() => host = Some(word),
            _ => return None,
        }
    }
    let user = user.map(|user| format!("{user}@")).unwrap_or_default();
    let port = port.map(|port| format!(":{port}")).unwrap_or_default();
    host.filter(|_| forwards)
        .map(|host| format!("{user}{host}{port}"))
}

/// `[ssh://][user@]host[:port]`, with the settings the file has for that host.
fn jump_host(text: &str, blocks: &[Block]) -> Option<FoundServer> {
    let text = text.trim();
    let text = text.strip_prefix("ssh://").unwrap_or(text);
    let (user, address) = match text.rsplit_once('@') {
        Some((user, address)) => (Some(user), address),
        None => (None, text),
    };
    let (host, port) = match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') || host.ends_with(']') => (host, Some(port)),
        _ => (address, None),
    };
    let host = host.trim_matches(['[', ']']);
    if host.is_empty() || host.contains('%') {
        return None;
    }
    let mut server = resolve(host, blocks);
    if let Some(port) = port {
        server.port = port.parse().ok().filter(|&port| port > 0)?;
    }
    if let Some(user) = user {
        server.username = Some(user.to_owned());
    }
    Some(server)
}

/// Connects `index` to its last hop, that one to the hop before it, and so on. A hop that is
/// already in the list is used as it is there.
fn link_jumps(servers: &mut Vec<FoundServer>, index: usize, hops: Vec<FoundServer>) {
    let mut previous = None;
    for hop in hops {
        let same = |other: &FoundServer| {
            (&other.hostname, other.port, &other.username)
                == (&hop.hostname, hop.port, &hop.username)
        };
        // `Host *` may name a jump server that it applies to as well.
        if previous.is_none() && same(&servers[index]) {
            return;
        }
        let known = servers
            .iter()
            .position(|other| same(other) && (previous.is_none() || other.jump == previous));
        previous = Some(known.unwrap_or_else(|| {
            servers.push(FoundServer {
                jump: previous,
                ..hop
            });
            servers.len() - 1
        }));
    }
    servers[index].jump = previous;
}

struct ConfigReader<'a> {
    blocks: Vec<Block>,
    /// The plain names on each `Host` line.
    hosts: Vec<Vec<String>>,
    found: Found,
    include: &'a mut dyn FnMut(&str) -> Vec<String>,
}

impl ConfigReader<'_> {
    fn open(&mut self, conditions: Vec<Vec<String>>) {
        self.blocks.push(Block {
            conditions,
            options: vec![],
        });
    }

    fn read(&mut self, text: &str, outer: &[Vec<String>], depth: usize) {
        let mut current = outer.to_vec();
        // Settings behind `Match` are read past, up to the next `Host`.
        let mut ignoring = false;
        self.open(current.clone());
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some(mut words) = words(line) else {
                self.found.skip(line.trim(), SkipReason::Unreadable);
                continue;
            };
            if words.is_empty() {
                continue;
            }
            let keyword = words.remove(0).to_lowercase();
            if keyword == "remotecommand" {
                // The rest of the line is the command, quotes and all.
                let rest = line.trim_start()[keyword.len()..].trim_start();
                words = vec![rest.strip_prefix('=').unwrap_or(rest).trim().to_owned()];
            }
            match keyword.as_str() {
                "host" => {
                    ignoring = false;
                    let plain =
                        |name: &&String| !name.contains(['*', '?']) && !name.starts_with('!');
                    let names: Vec<String> = words.iter().filter(plain).cloned().collect();
                    if names.is_empty() {
                        self.found.skip(words.join(" "), SkipReason::Pattern);
                    }
                    self.hosts.push(names);
                    current = outer.to_vec();
                    current.push(words);
                    self.open(current.clone());
                }
                "match" => {
                    ignoring = !(words.len() == 1 && words[0].eq_ignore_ascii_case("all"));
                    if ignoring {
                        self.found
                            .skip(format!("Match {}", words.join(" ")), SkipReason::Match);
                    }
                    current = outer.to_vec();
                    self.open(current.clone());
                }
                _ if ignoring => {}
                "include" => {
                    for pattern in words {
                        let files = (self.include)(&pattern);
                        if files.is_empty() || depth == MAX_INCLUDE_DEPTH {
                            self.found.skip(pattern, SkipReason::MissingInclude);
                            continue;
                        }
                        for file in files {
                            self.read(&file, &current, depth + 1);
                        }
                    }
                    self.open(current.clone());
                }
                _ => {
                    if let Some(block) = self.blocks.last_mut() {
                        block.options.push((keyword, words));
                    }
                }
            }
        }
    }
}

/// Applies every block that matches. As in OpenSSH, the first value found for a setting wins.
fn resolve(name: &str, blocks: &[Block]) -> FoundServer {
    let options: Vec<&(String, Vec<String>)> = blocks
        .iter()
        .filter(|block| block.applies_to(name))
        .flat_map(|block| &block.options)
        .collect();
    let all = |keyword: &'static str| {
        options
            .iter()
            .filter(move |(key, _)| key == keyword)
            .map(|(_, values)| values)
    };
    let first = |keyword| all(keyword).next().and_then(|values| values.first());
    let set = |keyword| first(keyword).filter(|value| !value.eq_ignore_ascii_case("none"));

    let hostname = first("hostname").map_or_else(
        || name.to_owned(),
        |host| host.replace("%h", name).replace("%%", "%"),
    );
    let port = first("port").map_or(Some(22), |port| port.parse().ok().filter(|&port| port > 0));
    let identity_file = set("identityfile").cloned();
    let auth_method = first("preferredauthentications")
        .and_then(|methods| {
            methods.split(',').find_map(|method| match method.trim() {
                "publickey" => Some(None),
                "password" => Some(Some(AuthMethod::Password)),
                "keyboard-interactive" => Some(Some(AuthMethod::KeyboardInteractive)),
                _ => None,
            })
        })
        .unwrap_or_default()
        .or_else(|| identity_file.is_some().then_some(AuthMethod::PrivateKey));

    let mut tunnels = Vec::new();
    for (keyword, kind) in [
        ("localforward", TunnelKind::Local),
        ("remoteforward", TunnelKind::Remote),
        ("dynamicforward", TunnelKind::Socks),
    ] {
        tunnels.extend(all(keyword).filter_map(|values| forward(kind, values)));
    }
    let obstacle = if port.is_none() {
        Some(ImportObstacle::InvalidAddress)
    } else if set("proxyjump").is_none()
        && set("proxycommand").is_some()
        && way_to(name, blocks).is_none()
    {
        Some(ImportObstacle::Proxy)
    } else {
        None
    };
    FoundServer {
        name: name.to_owned(),
        hostname,
        port: port.unwrap_or(22),
        username: first("user").cloned(),
        auth_method,
        identity_file,
        folder: vec![],
        // Tokens such as %h would reach the server unexpanded.
        command: set("remotecommand")
            .filter(|command| !command.is_empty() && !command.contains('%'))
            .cloned(),
        tunnels,
        jump: None,
        obstacle,
    }
}

/// `[bind:]port host:port`. The bind address is left out, because tunnels only ever listen on the
/// machine itself. Sockets and reverse SOCKS aren't supported and return nothing.
fn forward(kind: TunnelKind, values: &[String]) -> Option<TunnelRoute> {
    let listen = values.first()?;
    let listen_port = listen.rsplit(':').next()?.parse().ok()?;
    let target = match (kind, values.get(1)) {
        (TunnelKind::Socks, _) => None,
        (_, target) => {
            let (host, port) = target?.rsplit_once([':', '/'])?;
            Some(TunnelTarget {
                host: host.trim_matches(['[', ']']).to_owned(),
                port: port.parse().ok()?,
            })
        }
    };
    let name = match &target {
        Some(target) => format!("{}:{}", target.host, target.port),
        None => "SOCKS".to_owned(),
    };
    TunnelRoute {
        name,
        kind,
        listen_port,
        target,
    }
    .validated()
    .ok()
}

// MobaXterm: `MobaXterm.ini` and exported `.mxtsessions` files.

const MOBA_SSH: &str = "0";

/// Reads the `[Bookmarks]` sections. Each holds one folder:
/// `SubRep=Folder\Subfolder`, then `Name=#icon#type%host%port%user%…#terminal settings#…`.
pub fn parse_mobaxterm(text: &str) -> Found {
    let mut found = Found::default();
    let mut folder: Option<Vec<String>> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if let Some(section) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            let bookmarks = section == "Bookmarks" || section.starts_with("Bookmarks_");
            folder = bookmarks.then(Vec::new);
            continue;
        }
        let (Some(folder), Some((name, value))) = (folder.as_mut(), line.split_once('=')) else {
            continue;
        };
        match name {
            "SubRep" => {
                *folder = value
                    .split('\\')
                    .map(unescape_moba)
                    .filter(|part| !part.trim().is_empty())
                    .collect();
            }
            "ImgNum" => {}
            _ => match moba_session(name, value, folder) {
                Ok((server, gateways)) => {
                    found.servers.push(server);
                    let index = found.servers.len() - 1;
                    link_jumps(&mut found.servers, index, gateways);
                }
                Err(reason) => found.skip(unescape_moba(name), reason),
            },
        }
    }
    found
}

/// The session, and the gateways on the way to it from this computer.
fn moba_session(
    name: &str,
    value: &str,
    folder: &[String],
) -> Result<(FoundServer, Vec<FoundServer>), SkipReason> {
    let settings = value.split('#').nth(2).ok_or(SkipReason::Unreadable)?;
    let fields: Vec<&str> = settings.split('%').collect();
    let field = |index: usize| {
        fields
            .get(index)
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
    };
    match field(0) {
        Some(MOBA_SSH) => {}
        Some(kind) if kind.bytes().all(|byte| byte.is_ascii_digit()) => {
            return Err(SkipReason::OtherKind);
        }
        _ => return Err(SkipReason::Unreadable),
    }
    let hostname = unescape_moba(field(1).ok_or(SkipReason::Unreadable)?);
    let read_port = |port: Option<&str>| {
        port.map_or(Some(22), |port| port.parse().ok().filter(|&port| port > 0))
    };
    // `<default>` and `[name]` stand for a user kept elsewhere in MobaXterm.
    let read_user = |user: Option<&str>| {
        user.filter(|user| !user.is_empty() && !user.starts_with(['<', '[']))
            .map(unescape_moba)
    };
    let port = read_port(field(2));
    // Several gateways are kept side by side in each field.
    let part = |index: usize, nth: usize| {
        let mut parts = field(index)?.split("__PIPE__");
        parts
            .nth(nth)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let count = field(8).map_or(0, |hosts| hosts.split("__PIPE__").count());
    let gateways: Option<Vec<FoundServer>> = (0..count)
        .map(|nth| {
            let hostname = unescape_moba(part(8, nth)?);
            let identity_file = part(15, nth).map(unescape_moba);
            Some(FoundServer {
                name: hostname.clone(),
                hostname,
                port: read_port(part(9, nth))?,
                username: read_user(part(10, nth)),
                auth_method: identity_file.as_ref().map(|_| AuthMethod::PrivateKey),
                identity_file,
                folder: folder.to_vec(),
                ..FoundServer::default()
            })
        })
        .collect();
    let identity_file = field(14).map(unescape_moba);
    let proxied = field(19).is_some_and(|kind| !matches!(kind, "0" | "-1"));
    let server = FoundServer {
        name: unescape_moba(name),
        hostname,
        port: port.unwrap_or(22),
        username: read_user(field(3)),
        auth_method: identity_file.as_ref().map(|_| AuthMethod::PrivateKey),
        identity_file,
        folder: folder.to_vec(),
        command: field(7).map(unescape_moba),
        tunnels: vec![],
        jump: None,
        obstacle: if port.is_none() {
            Some(ImportObstacle::InvalidAddress)
        } else if gateways.is_none() {
            Some(ImportObstacle::JumpHost)
        } else if proxied {
            Some(ImportObstacle::Proxy)
        } else {
            None
        },
    };
    Ok((server, gateways.unwrap_or_default()))
}

/// MobaXterm spells out the characters its format uses.
fn unescape_moba(text: &str) -> String {
    let mut text = text.trim().to_owned();
    for (escaped, plain) in [
        ("__DIEZE__", "#"),
        ("__PTVIRG__", ";"),
        ("__DBLQUO__", "\""),
        ("__PIPE__", "|"),
        ("__PERCENT__", "%"),
    ] {
        text = text.replace(escaped, plain);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ssh(text: &str) -> Found {
        parse_ssh_config(text, &mut |_| vec![])
    }

    #[test]
    fn the_first_value_wins_and_patterns_apply() {
        let found = ssh("\u{feff}# mine\n\
             Host web-01 web-01.example.com\n  HostName = 10.0.0.4\n\tUser deploy\n\
             Host \"db\" !old\n  Port 2222 # comment\n  IdentityFile \"~/my keys/db\"\n\
             Host old-*\n  User nobody\n\
             Host *\n  User kim\n  Port 22\n  ServerAliveInterval 30\n");
        let [web, db] = &found.servers[..] else {
            panic!("{found:?}")
        };
        assert_eq!(
            (web.name.as_str(), web.hostname.as_str()),
            ("web-01", "10.0.0.4")
        );
        assert_eq!((web.username.as_deref(), web.port), (Some("deploy"), 22));
        assert_eq!((db.username.as_deref(), db.port), (Some("kim"), 2222));
        assert_eq!(db.identity_file.as_deref(), Some("~/my keys/db"));
        assert_eq!(db.auth_method, Some(AuthMethod::PrivateKey));
        let names: Vec<_> = found
            .skipped
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        assert_eq!(names, ["old-*", "*"]);
    }

    #[test]
    fn negated_patterns_keep_a_host_out() {
        let found = ssh("Host a b\nHost * !b\n  User kim\n");
        let users: Vec<_> = found
            .servers
            .iter()
            .map(|s| s.username.as_deref())
            .collect();
        assert_eq!(users, [Some("kim"), None]);
    }

    #[test]
    fn forwards_commands_and_jump_hosts_are_understood() {
        let found = ssh(
            "Host db\n  HostName %h.internal\n  RemoteCommand cd \"/srv/a b\" && bash -l\n\
               LocalForward 5432 localhost:5432\n  LocalForward *:8080 [::1]:80\n\
               LocalForward /tmp/a.sock /tmp/b.sock\n  DynamicForward 127.0.0.1:1080\n\
               RemoteForward 9000 127.0.0.1:3000\n\
             Host inner\n  ProxyJump db\nHost odd\n  ProxyCommand nc %h %p\n\
             Host plain\n  ProxyJump none\nHost bad\n  Port x\n",
        );
        let db = &found.servers[0];
        assert_eq!(db.hostname, "db.internal");
        assert_eq!(db.command.as_deref(), Some("cd \"/srv/a b\" && bash -l"));
        let routes: Vec<_> = db
            .tunnels
            .iter()
            .map(|t| (t.kind, t.listen_port, t.name.as_str()))
            .collect();
        assert_eq!(
            routes,
            [
                (TunnelKind::Local, 5432, "localhost:5432"),
                (TunnelKind::Local, 8080, "::1:80"),
                (TunnelKind::Remote, 9000, "127.0.0.1:3000"),
                (TunnelKind::Socks, 1080, "SOCKS"),
            ]
        );
        let obstacles: Vec<_> = found.servers[1..].iter().map(|s| s.obstacle).collect();
        assert_eq!(
            obstacles,
            [
                None,
                Some(ImportObstacle::Proxy),
                None,
                Some(ImportObstacle::InvalidAddress),
            ]
        );
    }

    #[test]
    fn jump_servers_are_linked_and_added_when_only_named() {
        let found = ssh(
            "Host db\n  ProxyJump kim@gate:2200\nHost app\n  ProxyCommand ssh -q -W %h:%p gate2\n\
             Host deep\n  ProxyJump gate2,mid\nHost gate2\n  HostName 10.0.0.2\n\
             Host nc\n  ProxyCommand ssh gate2 nc %h %p\nHost bad\n  ProxyJump a:x\n\
             Host * !gate2\n  User all\nHost z\n  ProxyJump z\n",
        );
        let place = |name: &str| found.servers.iter().position(|s| s.name == name).unwrap();
        let way = |name: &str| {
            let (mut names, mut next) = (vec![], found.servers[place(name)].jump);
            while let Some(jump) = next {
                names.push(found.servers[jump].name.as_str());
                next = found.servers[jump].jump;
            }
            names
        };
        assert_eq!(way("db"), ["gate"]);
        let gate = &found.servers[place("gate")];
        assert_eq!((gate.username.as_deref(), gate.port), (Some("kim"), 2200));
        assert_eq!(way("app"), ["gate2"]);
        assert_eq!(way("deep"), ["mid", "gate2"]);
        assert_eq!(way("z"), [""; 0]);
        let obstacle = |name| found.servers[place(name)].obstacle;
        assert_eq!(obstacle("nc"), Some(ImportObstacle::Proxy));
        assert_eq!(obstacle("bad"), Some(ImportObstacle::JumpHost));
        assert_eq!(obstacle("deep"), None);
    }

    #[test]
    fn match_blocks_are_skipped_and_includes_keep_their_condition() {
        let mut include = |pattern: &str| match pattern {
            "work/*" => vec!["User inner\nHost c\n  Port 7\n".to_owned()],
            _ => vec![],
        };
        let found = parse_ssh_config(
            "Match host a exec true\n  User wrong\nHost a\n  Include work/*\n  Port 5\nHost b\n  Include none\nHost c\n",
            &mut include,
        );
        let summary: Vec<_> = found
            .servers
            .iter()
            .map(|s| (s.name.as_str(), s.username.as_deref(), s.port))
            .collect();
        // `c` is only named inside a file that applies to `a`, so nothing in it reaches `c`.
        assert_eq!(summary[0], ("a", Some("inner"), 5));
        assert!(summary.contains(&("b", None, 22)));
        assert!(summary.contains(&("c", None, 22)));
        let reasons: Vec<_> = found.skipped.iter().map(|entry| entry.reason).collect();
        assert_eq!(reasons, [SkipReason::Match, SkipReason::MissingInclude]);
    }

    #[test]
    fn an_endless_include_stops() {
        let mut include = |_: &str| vec!["Include again\nHost x\n".to_owned()];
        let found = parse_ssh_config("Include again\n", &mut include);
        assert_eq!(found.servers.len(), 1);
    }

    #[test]
    fn mobaxterm_folders_sessions_and_escapes() {
        let ssh = |host: &str, port: &str, user: &str, command: &str, gateway: &str, key: &str| {
            format!(
                "#109#0%{host}%{port}%{user}%%-1%-1%{command}%{gateway}%%%0%0%0%{key}%%-1%0%0%0%%1080%%0%0%1#MobaFont%10%0#0# #-1"
            )
        };
        let text = format!(
            "[Misc]\nWeb=#109#0%no%22%x\n[Bookmarks]\nSubRep=\nImgNum=42\nplain={}\n\
             [Bookmarks_1]\nSubRep=Asia\\Bangkok\nImgNum=41\nweb__DIEZE__1={}\ninner={}\n\
             win=#91#4%10.0.0.9%3389%admin\nbroken=text\n[Passwords]\nssh=secret=x\n",
            ssh("10.0.0.1", "22", "<default>", "", "", ""),
            ssh(
                "10.0.0.2",
                "2222",
                "root",
                "cd /srv__PTVIRG__ ls",
                "",
                r"_CurrentDrive_:\k\id.ppk"
            ),
            ssh("10.0.0.3", "22", "root", "", "gate.example.com", ""),
        )
        .replace('\n', "\r\n");
        let found = parse_mobaxterm(&text);
        let [plain, web, inner, gate] = &found.servers[..] else {
            panic!("{found:?}")
        };
        assert_eq!((plain.username.as_deref(), plain.folder.len()), (None, 0));
        assert_eq!((web.name.as_str(), web.port), ("web#1", 2222));
        assert_eq!(web.folder, ["Asia", "Bangkok"]);
        assert_eq!(web.command.as_deref(), Some("cd /srv; ls"));
        assert_eq!(
            web.identity_file.as_deref(),
            Some(r"_CurrentDrive_:\k\id.ppk")
        );
        assert_eq!((inner.obstacle, inner.jump), (None, Some(3)));
        assert_eq!(
            (gate.hostname.as_str(), gate.port, &gate.username),
            ("gate.example.com", 22, &None)
        );
        let skipped: Vec<_> = found
            .skipped
            .iter()
            .map(|entry| (entry.name.as_str(), entry.reason))
            .collect();
        assert_eq!(
            skipped,
            [
                ("win", SkipReason::OtherKind),
                ("broken", SkipReason::Unreadable)
            ]
        );
    }

    #[test]
    fn patterns_match_like_openssh() {
        for (pattern, text, expected) in [
            ("*", "", true),
            ("web-*", "WEB-01", true),
            ("*.log", "a.log.gz", false),
            ("a*b*c", "aXbYbZc", true),
            ("?", "ab", false),
        ] {
            assert_eq!(matches_pattern(pattern, text), expected, "{pattern} {text}");
        }
    }
}
