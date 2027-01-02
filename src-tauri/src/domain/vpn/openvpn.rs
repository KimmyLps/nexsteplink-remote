//! Reads the `.ovpn` file of an OpenVPN client.

use super::{Net, ProfileProblem, ProfileProblemKind as Problem, VpnAuth, VpnProfile, VpnSummary};
use crate::domain::secret::Secret;
use std::{collections::HashMap, net::Ipv4Addr};
use zeroize::Zeroizing;

const DEFAULT_PORT: u16 = 1194;
/// Files that may sit inside the profile, between `<name>` and `</name>`.
const FILES: [&str; 7] = [
    "ca",
    "cert",
    "key",
    "tls-auth",
    "tls-crypt",
    "tls-crypt-v2",
    "extra-certs",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub host: String,
    pub port: u16,
    pub tcp: bool,
}

/// What protects the handshake from outsiders.
pub enum ControlKey {
    /// Signs it. The direction says which half of the key each side uses.
    Auth {
        key: Secret,
        direction: Option<u8>,
    },
    /// Encrypts it.
    Crypt(Secret),
    CryptV2(Secret),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameCheck {
    /// The whole subject, as OpenVPN writes it.
    Subject(String),
    Name(String),
    Prefix(String),
}

/// What the file says about the certificate of the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerCert {
    /// It says that it is for servers.
    Usage,
    /// The same by older rules, where saying nothing is fine too.
    Netscape,
}

/// A one-time code that is asked for together with the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub text: String,
    /// The code goes right behind the password, as if they were one.
    pub joined: bool,
}

pub struct OvpnProfile {
    pub remotes: Vec<Remote>,
    pub random_remote: bool,
    pub ca: String,
    pub cert: Option<String>,
    pub key: Option<Secret>,
    pub control: Option<ControlKey>,
    /// What the client may offer for data, best first.
    pub ciphers: Vec<String>,
    /// Used when the gateway doesn't pick one.
    pub cipher: Option<String>,
    /// The hash for `tls-auth` and for ciphers that don't protect themselves.
    pub digest: String,
    pub asks_password: bool,
    pub static_challenge: Option<Challenge>,
    pub name: Option<NameCheck>,
    pub needs_server_cert: Option<ServerCert>,
    pub compression: Option<Compression>,
    /// Zero for never.
    pub renegotiate_seconds: u64,
    pub routes: Vec<Net>,
    pub dns: Vec<Ipv4Addr>,
    all_traffic: bool,
    has_scripts: bool,
}

/// How packets are marked. Nothing is ever compressed by this side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    /// `comp-lzo`, and `compress lzo`.
    Lzo,
    /// `compress`, and `compress lz4`: the mark trades places with the last byte.
    Swap,
    V2,
}

pub(super) fn looks_like(text: &str) -> bool {
    text.lines().any(|line| {
        let mut words = line.split_whitespace();
        matches!(
            (words.next(), words.next()),
            (Some("client"), None) | (Some("remote"), Some(_))
        )
    })
}

/// Splits a line the way OpenVPN does: spaces, quotes, and `#` or `;` for comments.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), c) => word.get_or_insert_default().push(c),
            (_, '\\') => {
                if let Some(next) = chars.next() {
                    word.get_or_insert_default().push(next);
                }
            }
            (Some(_), '"') => quote = None,
            (Some(_), c) => word.get_or_insert_default().push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, '#' | ';') if word.is_none() => break,
            (None, c) if c.is_whitespace() => words.extend(word.take()),
            (None, c) => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// Files that the profile names instead of holding, as `(setting, name)`.
pub fn outside_files(text: &str) -> Vec<(String, String)> {
    let mut block: Option<String> = None;
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = &block {
            if line == format!("</{name}>") {
                block = None;
            }
            continue;
        }
        if let Some(name) = line
            .strip_prefix('<')
            .and_then(|rest| rest.strip_suffix('>'))
        {
            block = Some(name.to_owned());
            continue;
        }
        let words = words(line);
        if let [name, file, ..] = words.as_slice()
            && FILES.contains(&name.as_str())
            && file != "[inline]"
        {
            found.push((name.clone(), file.clone()));
        }
    }
    found
}

/// Puts the files next to the profile into it, so that one text holds everything.
pub fn with_files(text: &str, files: &HashMap<String, String>) -> Zeroizing<String> {
    let mut whole = Zeroizing::new(String::with_capacity(text.len()));
    let outside = outside_files(text);
    let mut blocks = Zeroizing::new(String::new());
    for line in text.lines() {
        let words = words(line.trim());
        let content = match words.as_slice() {
            [name, file, ..] if outside.contains(&(name.clone(), file.clone())) => {
                files.get(file).map(|content| (name, content))
            }
            _ => None,
        };
        match content {
            None => whole.push_str(line),
            Some((name, content)) => {
                if let ("tls-auth", Some(direction)) = (name.as_str(), words.get(2)) {
                    whole.push_str(&format!("key-direction {direction}"));
                }
                blocks.push_str(&format!("<{name}>\n{}\n</{name}>\n", content.trim()));
            }
        }
        whole.push('\n');
    }
    whole.push_str(&blocks);
    whole
}

impl OvpnProfile {
    pub fn read(text: &str) -> Result<Self, ProfileProblem> {
        let text = text.trim_start_matches('\u{feff}');
        if !looks_like(text) && text.to_ascii_lowercase().contains("[interface]") {
            return Err(Problem::IsWireguard.into());
        }
        let mut files: HashMap<&str, Zeroizing<String>> = HashMap::new();
        let mut settings: Vec<Vec<String>> = Vec::new();
        let mut block: Option<(&str, Zeroizing<String>)> = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some((name, mut content)) = block.take() {
                if trimmed
                    .strip_prefix("</")
                    .and_then(|rest| rest.strip_suffix('>'))
                    == Some(name)
                {
                    if name == "connection" {
                        settings
                            .extend(content.lines().map(words).filter(|words| !words.is_empty()));
                    } else {
                        files.insert(name, content);
                    }
                } else {
                    content.push_str(line);
                    content.push('\n');
                    block = Some((name, content));
                }
                continue;
            }
            if let Some(name) = trimmed
                .strip_prefix('<')
                .and_then(|rest| rest.strip_suffix('>'))
            {
                block = Some((name, Zeroizing::new(String::new())));
                continue;
            }
            // Easy-to-miss settings that Access Server hides in comments are for its own client.
            let words = words(trimmed);
            if !words.is_empty() {
                settings.push(words);
            }
        }

        let find = |name: &str| {
            settings
                .iter()
                .rev()
                .find(|words| words[0] == name)
                .map(|words| &words[1..])
        };
        let has = |name: &str| find(name).is_some();
        let first = |name: &str| find(name).and_then(|args| args.first()).cloned();

        let device = first("dev-type")
            .or_else(|| first("dev"))
            .unwrap_or_default();
        if device.starts_with("tap") {
            return Err(Problem::Tap.into());
        }
        if has("secret") || files.contains_key("secret") {
            return Err(Problem::StaticKey.into());
        }
        let default_port = first("port")
            .or_else(|| first("rport"))
            .and_then(|port| port.parse().ok())
            .unwrap_or(DEFAULT_PORT);
        let is_tcp = |proto: &str| proto.starts_with("tcp");
        let default_tcp = first("proto").is_some_and(|proto| is_tcp(&proto));
        let mut wrong = Vec::new();
        let mut remotes = Vec::new();
        for args in settings
            .iter()
            .filter(|words| words[0] == "remote" && words.len() > 1)
        {
            let port = match args.get(2).map(|port| port.parse::<u16>()) {
                None => default_port,
                Some(Ok(port)) if port != 0 => port,
                Some(_) => {
                    wrong.push("remote");
                    continue;
                }
            };
            remotes.push(Remote {
                host: args[1].clone(),
                port,
                tcp: args.get(3).map_or(default_tcp, |proto| is_tcp(proto)),
            });
        }
        if !wrong.is_empty() {
            return Err(ProfileProblem::new(Problem::Wrong, wrong));
        }
        if remotes.is_empty() {
            return Err(Problem::NoRemote.into());
        }

        let outside = outside_files(text);
        let absent: Vec<_> = outside
            .iter()
            .filter(|(name, _)| !files.contains_key(name.as_str()))
            .map(|(_, file)| file.clone())
            .collect();
        if let Some(file) = first("pkcs12") {
            return Err(ProfileProblem::new(Problem::NeedsFile, [file]));
        }
        if files.contains_key("pkcs12") {
            return Err(ProfileProblem::new(Problem::Unsupported, ["pkcs12"]));
        }
        if !absent.is_empty() {
            return Err(ProfileProblem::new(Problem::NeedsFile, absent));
        }
        for name in ["http-proxy", "socks-proxy", "fragment"] {
            if has(name) {
                return Err(ProfileProblem::new(Problem::Unsupported, [name]));
            }
        }

        let mut take = |name: &str| files.remove(name);
        let Some(ca) = take("ca") else {
            return Err(ProfileProblem::new(Problem::Missing, ["ca"]));
        };
        let cert = take("cert");
        let key = take("key");
        if key.as_ref().is_some_and(|key| key.contains("ENCRYPTED")) {
            return Err(Problem::EncryptedKey.into());
        }
        let asks_password = has("auth-user-pass");
        if cert.is_some() != key.is_some() {
            let name = if cert.is_some() { "key" } else { "cert" };
            return Err(ProfileProblem::new(Problem::Missing, [name]));
        }
        let secret = |text: Zeroizing<String>| Secret::new(text.to_string());
        let control = if let Some(key) = take("tls-crypt-v2") {
            Some(ControlKey::CryptV2(secret(key)))
        } else if let Some(key) = take("tls-crypt") {
            Some(ControlKey::Crypt(secret(key)))
        } else {
            take("tls-auth").map(|key| ControlKey::Auth {
                key: secret(key),
                direction: first("key-direction").and_then(|direction| direction.parse().ok()),
            })
        };

        let name = find("verify-x509-name").and_then(|args| {
            let value = args.first()?.clone();
            Some(match args.get(1).map(String::as_str) {
                Some("name") => NameCheck::Name(value),
                Some("name-prefix") => NameCheck::Prefix(value),
                _ => NameCheck::Subject(value),
            })
        });
        let is_server = |name| first(name).as_deref() == Some("server");
        let needs_server_cert = if is_server("remote-cert-tls") || has("remote-cert-eku") {
            Some(ServerCert::Usage)
        } else {
            is_server("ns-cert-type").then_some(ServerCert::Netscape)
        };
        let compression = match (find("compress"), find("comp-lzo")) {
            (Some(args), _) => match args.first().map(String::as_str) {
                Some("lzo") => Some(Compression::Lzo),
                Some("stub-v2" | "lz4-v2") => Some(Compression::V2),
                Some("migrate") => None,
                _ => Some(Compression::Swap),
            },
            (None, Some(_)) => Some(Compression::Lzo),
            (None, None) => None,
        };
        let list = |name: &str| {
            first(name).map(|names| {
                names
                    .split(':')
                    .map(|name| name.trim_start_matches('?').to_ascii_uppercase())
                    .collect::<Vec<_>>()
            })
        };
        let routes = settings
            .iter()
            .filter(|words| words[0] == "route")
            .filter_map(|words| {
                let address = words.get(1)?.parse().ok()?;
                let netmask = match words.get(2) {
                    Some(netmask) => netmask.parse().ok()?,
                    None => Ipv4Addr::BROADCAST,
                };
                Net::with_netmask(address, netmask)
            })
            .collect::<Vec<_>>();
        let dns = settings
            .iter()
            .filter(|words| words[0] == "dhcp-option" && words.len() > 2 && words[1] == "DNS")
            .filter_map(|words| words[2].parse().ok())
            .collect();
        let scripts = [
            "up",
            "down",
            "route-up",
            "route-pre-down",
            "ipchange",
            "up-restart",
            "tls-verify",
            "plugin",
            "client-connect",
        ];
        Ok(Self {
            random_remote: has("remote-random"),
            remotes,
            ca: ca.to_string(),
            cert: cert.map(|cert| cert.to_string()),
            key: key.map(secret),
            control,
            ciphers: list("data-ciphers")
                .or_else(|| list("ncp-ciphers"))
                .unwrap_or_else(|| {
                    ["AES-256-GCM", "AES-128-GCM", "CHACHA20-POLY1305"]
                        .map(String::from)
                        .into()
                }),
            cipher: first("data-ciphers-fallback")
                .or_else(|| first("cipher"))
                .map(|cipher| cipher.to_ascii_uppercase()),
            digest: first("auth")
                .map_or_else(|| "SHA1".into(), |digest| digest.to_ascii_uppercase()),
            asks_password,
            static_challenge: find("static-challenge").and_then(|args| {
                Some(Challenge {
                    text: args.first()?.clone(),
                    joined: args.get(2).is_some_and(|form| form == "concat"),
                })
            }),
            name,
            needs_server_cert,
            compression,
            renegotiate_seconds: first("reneg-sec")
                .and_then(|seconds| seconds.parse().ok())
                .unwrap_or(3600),
            all_traffic: has("redirect-gateway")
                || has("redirect-private")
                || routes.iter().any(Net::is_everything),
            routes,
            dns,
            has_scripts: scripts.iter().any(|name| has(name)),
        })
    }

    pub(super) fn shown(&self) -> VpnProfile {
        let remote = &self.remotes[0];
        VpnProfile {
            gateway: remote.host.clone(),
            port: remote.port,
            auth: match (self.asks_password, &self.static_challenge) {
                (true, Some(_)) => VpnAuth::Code,
                (true, None) => VpnAuth::Password,
                _ => VpnAuth::Key,
            },
            summary: VpnSummary {
                address: None,
                networks: self.routes.iter().map(ToString::to_string).collect(),
                dns: self.dns.iter().map(ToString::to_string).collect(),
                all_traffic: self.all_traffic,
                has_scripts: self.has_scripts,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "client\ndev tun\nproto udp\nremote vpn.example.com 1194\n\
        remote \"vpn2.example.com\" 443 tcp-client # second\n;remote old.example.com\n\
        auth-user-pass\nstatic-challenge \"Enter code\" 1\ncipher AES-256-CBC\nauth SHA256\n\
        route 10.30.0.0 255.255.0.0\nredirect-gateway def1\nup /etc/openvpn/up.sh\n\
        key-direction 1\nverify-x509-name gate name\nremote-cert-tls server\n\
        <ca>\nCA\n</ca>\n<tls-auth>\nKEY\n</tls-auth>\n";

    fn problem(text: &str) -> ProfileProblem {
        match OvpnProfile::read(text) {
            Ok(_) => panic!("read"),
            Err(problem) => problem,
        }
    }

    #[test]
    fn a_whole_file() {
        let profile = OvpnProfile::read(FILE).unwrap();
        assert_eq!(profile.remotes.len(), 2);
        assert!(!profile.remotes[0].tcp && profile.remotes[1].tcp);
        assert_eq!(profile.remotes[1].host, "vpn2.example.com");
        assert!(matches!(
            profile.control,
            Some(ControlKey::Auth {
                direction: Some(1),
                ..
            })
        ));
        assert_eq!(profile.name, Some(NameCheck::Name("gate".into())));
        assert_eq!(profile.digest, "SHA256");
        let shown = profile.shown();
        assert_eq!(shown.auth, VpnAuth::Code);
        assert!(shown.summary.all_traffic && shown.summary.has_scripts);
        assert_eq!(shown.summary.networks, ["10.30.0.0/16"]);
    }

    #[test]
    fn codes_and_certificates_as_the_file_wants_them() {
        let read = |more: &str| {
            let text = format!("client\nremote a\n{more}\n<ca>\nx\n</ca>\n");
            OvpnProfile::read(&text).unwrap()
        };
        let joined = |line: &str| read(line).static_challenge.unwrap().joined;
        assert!(!joined("static-challenge \"Your code\" 1"));
        assert!(!joined("static-challenge \"Your code\" 1 scrv1"));
        assert!(joined("static-challenge \"Your code\" 1 concat"));
        let wants = |line: &str| read(line).needs_server_cert;
        assert_eq!(wants(""), None);
        assert_eq!(wants("ns-cert-type server"), Some(ServerCert::Netscape));
        assert_eq!(wants("remote-cert-tls server"), Some(ServerCert::Usage));
        let long = "verify-x509-name \"C=TH, O=Example, CN=gate, emailAddress=it@example.com\"";
        assert_eq!(
            read(long).name,
            Some(NameCheck::Subject(
                "C=TH, O=Example, CN=gate, emailAddress=it@example.com".into()
            ))
        );
    }

    #[test]
    fn files_next_to_it_are_put_in() {
        let text = "client\nremote a\nca ca.crt\ntls-auth ta.key 1\n";
        let asked = problem(text);
        assert_eq!(asked.kind, Problem::NeedsFile);
        assert_eq!(asked.names, ["ca.crt", "ta.key"]);
        let files = HashMap::from([
            ("ca.crt".to_owned(), "CA\n".to_owned()),
            ("ta.key".to_owned(), "KEY".to_owned()),
        ]);
        let profile = OvpnProfile::read(&with_files(text, &files)).unwrap();
        assert_eq!(profile.ca.trim(), "CA");
        assert!(matches!(
            profile.control,
            Some(ControlKey::Auth {
                direction: Some(1),
                ..
            })
        ));
    }

    #[test]
    fn says_what_is_wrong() {
        let kinds = [
            ("client\ndev tun\n", Problem::NoRemote),
            ("client\ndev tap0\nremote a\n", Problem::Tap),
            ("[Interface]\nAddress = 10.0.0.1\n", Problem::IsWireguard),
            ("client\nremote a\nsecret static.key\n", Problem::StaticKey),
            ("client\nremote a\n", Problem::Missing),
            ("client\nremote a 99999\n", Problem::Wrong),
            (
                "client\nremote a\n<ca>\nx\n</ca>\n<cert>\nx\n</cert>\n<key>\nENCRYPTED\n</key>\n",
                Problem::EncryptedKey,
            ),
            (
                "client\nremote a\nhttp-proxy p 80\n<ca>\nx\n</ca>\n",
                Problem::Unsupported,
            ),
        ];
        for (text, kind) in kinds {
            assert_eq!(problem(text).kind, kind, "{text}");
        }
    }
}
