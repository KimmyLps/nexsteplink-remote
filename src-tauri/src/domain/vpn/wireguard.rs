//! Reads the `.conf` file of a WireGuard client.

use super::{
    Net, ProfileProblem, ProfileProblemKind as Problem, VpnAuth, VpnProfile, VpnSummary, is_for_one,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::net::Ipv4Addr;
use zeroize::Zeroizing;

const DEFAULT_PORT: u16 = 51820;

pub type WgKey = Zeroizing<[u8; 32]>;

pub struct WgProfile {
    pub private_key: WgKey,
    pub address: Ipv4Addr,
    pub dns: Vec<Ipv4Addr>,
    /// Names without a dot are looked up in these.
    pub domains: Vec<String>,
    pub mtu: Option<u16>,
    pub peers: Vec<WgPeer>,
    has_scripts: bool,
}

pub struct WgPeer {
    pub public_key: [u8; 32],
    pub shared_key: Option<WgKey>,
    pub allowed: Vec<Net>,
    /// Missing for a peer that only ever calls this side. It can't be reached first.
    pub endpoint: Option<(String, u16)>,
    pub keepalive: Option<u16>,
}

#[derive(Default)]
struct PeerDraft {
    public_key: Option<[u8; 32]>,
    shared_key: Option<WgKey>,
    allowed: Vec<Net>,
    endpoint: Option<(String, u16)>,
    keepalive: Option<u16>,
}

fn key(text: &str) -> Option<WgKey> {
    let bytes = Zeroizing::new(STANDARD.decode(text).ok()?);
    Some(Zeroizing::new(bytes.as_slice().try_into().ok()?))
}

fn endpoint(text: &str) -> Option<(String, u16)> {
    let (host, port) = match text.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (text, DEFAULT_PORT),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (!host.is_empty() && port != 0).then(|| (host.to_owned(), port))
}

fn list(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
}

impl WgProfile {
    pub fn read(text: &str) -> Result<Self, ProfileProblem> {
        let mut private_key = None;
        let mut addresses = Vec::new();
        let (mut dns, mut domains) = (Vec::new(), Vec::new());
        let (mut mtu, mut has_scripts) = (None, false);
        let mut peers: Vec<PeerDraft> = Vec::new();
        let mut section = None;
        let mut wrong = Vec::new();

        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                section = Some(line.to_ascii_lowercase());
                if line.eq_ignore_ascii_case("[peer]") {
                    peers.push(PeerDraft::default());
                }
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                continue;
            };
            let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
            let mut ok = true;
            match (section.as_deref(), name.as_str()) {
                (Some("[interface]"), "privatekey") => {
                    private_key = key(value);
                    ok = private_key.is_some();
                }
                (Some("[interface]"), "address") => {
                    addresses.extend(list(value).map(str::to_owned))
                }
                (Some("[interface]"), "dns") => {
                    for item in list(value) {
                        match item.parse::<std::net::IpAddr>() {
                            Ok(std::net::IpAddr::V4(server)) => dns.push(server),
                            Ok(std::net::IpAddr::V6(_)) => {}
                            Err(_) => domains.push(item.to_owned()),
                        }
                    }
                }
                (Some("[interface]"), "mtu") => {
                    mtu = value.parse().ok().filter(|mtu| (576..=9000).contains(mtu));
                }
                (Some("[interface]"), "preup" | "postup" | "predown" | "postdown") => {
                    has_scripts = true;
                }
                (Some("[peer]"), name) => {
                    let Some(peer) = peers.last_mut() else {
                        continue;
                    };
                    match name {
                        "publickey" => {
                            peer.public_key = key(value).map(|key| *key);
                            ok = peer.public_key.is_some();
                        }
                        "presharedkey" => {
                            peer.shared_key = key(value);
                            ok = peer.shared_key.is_some();
                        }
                        "allowedips" => {
                            for item in list(value).filter(|item| !item.contains(':')) {
                                match item.parse() {
                                    Ok(net) => peer.allowed.push(net),
                                    Err(()) => ok = false,
                                }
                            }
                        }
                        "endpoint" => {
                            peer.endpoint = endpoint(value);
                            ok = peer.endpoint.is_some();
                        }
                        "persistentkeepalive" => {
                            peer.keepalive = value.parse().ok().filter(|seconds| *seconds != 0);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            if !ok {
                wrong.push(line.split('=').next().unwrap_or_default().trim().to_owned());
            }
        }

        if section.is_none() || !text.to_ascii_lowercase().contains("[interface]") {
            let other = super::openvpn::looks_like(text);
            return Err(if other {
                Problem::IsOpenvpn
            } else {
                Problem::Unreadable
            }
            .into());
        }
        if !wrong.is_empty() {
            return Err(ProfileProblem::new(Problem::Wrong, wrong));
        }
        let mut missing = Vec::new();
        if private_key.is_none() {
            missing.push("PrivateKey");
        }
        if addresses.is_empty() {
            missing.push("Address");
        }
        if peers.is_empty() || peers.iter().any(|peer| peer.public_key.is_none()) {
            missing.push("PublicKey");
        }
        if !peers.iter().any(|peer| peer.endpoint.is_some()) {
            missing.push("Endpoint");
        }
        let (Some(private_key), true) = (private_key, missing.is_empty()) else {
            return Err(ProfileProblem::new(Problem::Missing, missing));
        };
        let address = addresses.iter().find_map(|text| {
            let address = text.split('/').next()?;
            address.parse().ok().filter(|one| is_for_one(*one))
        });
        let Some(address) = address else {
            let v6 = addresses.iter().any(|address| address.contains(':'));
            return Err(if v6 {
                Problem::Ipv6Only.into()
            } else {
                ProfileProblem::new(Problem::Wrong, ["Address"])
            });
        };
        Ok(Self {
            private_key,
            address,
            dns,
            domains,
            mtu,
            peers: peers
                .into_iter()
                .filter_map(|peer| {
                    Some(WgPeer {
                        public_key: peer.public_key?,
                        shared_key: peer.shared_key,
                        allowed: peer.allowed,
                        endpoint: peer.endpoint,
                        keepalive: peer.keepalive,
                    })
                })
                .collect(),
            has_scripts,
        })
    }

    pub(super) fn shown(&self) -> VpnProfile {
        let allowed = self.peers.iter().flat_map(|peer| &peer.allowed);
        let (gateway, port) = self
            .peers
            .iter()
            .find_map(|peer| peer.endpoint.clone())
            .unwrap_or_default();
        VpnProfile {
            gateway,
            port,
            auth: VpnAuth::Key,
            summary: VpnSummary {
                address: Some(self.address.to_string()),
                all_traffic: allowed.clone().any(Net::is_everything),
                networks: allowed.map(ToString::to_string).collect(),
                dns: self.dns.iter().map(ToString::to_string).collect(),
                has_scripts: self.has_scripts,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn file() -> String {
        format!(
            "[Interface]\r\nPrivateKey = {KEY} # mine\r\nAddress = 10.7.0.4/24, fd00::4/64\r\n\
             DNS = 10.7.0.1, lab.example\r\nPostUp = echo hi\r\n\r\n[Peer]\r\nPublicKey={KEY}\r\n\
             AllowedIPs = 10.7.0.0/24, ::/0\r\nEndpoint = lab.example.org:51000\r\n\
             PersistentKeepalive = 25\r\n"
        )
    }

    fn problem(text: &str) -> ProfileProblem {
        match WgProfile::read(text) {
            Ok(_) => panic!("read"),
            Err(problem) => problem,
        }
    }

    #[test]
    fn an_address_that_no_computer_can_have_is_wrong() {
        for address in ["0.0.0.0/0", "224.0.0.1/32", "255.255.255.255/32"] {
            let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
            let file = format!(
                "[Interface]\nPrivateKey = {key}\nAddress = {address}\n\
                 [Peer]\nPublicKey = {key}\nAllowedIPs = 10.0.0.0/8\nEndpoint = gate:51820\n"
            );
            let problem = WgProfile::read(&file).err().unwrap();
            assert_eq!(problem, ProfileProblem::new(Problem::Wrong, ["Address"]));
        }
    }

    #[test]
    fn a_whole_file() {
        let profile = WgProfile::read(&file()).unwrap();
        assert_eq!(profile.address, Ipv4Addr::new(10, 7, 0, 4));
        assert_eq!(profile.domains, ["lab.example"]);
        assert_eq!(profile.peers[0].keepalive, Some(25));
        let shown = profile.shown();
        assert_eq!(
            (shown.gateway.as_str(), shown.port),
            ("lab.example.org", 51000)
        );
        assert_eq!(shown.summary.networks, ["10.7.0.0/24"]);
        assert!(shown.summary.has_scripts && !shown.summary.all_traffic);
    }

    #[test]
    fn says_what_is_wrong() {
        let cut = problem(&format!("[Interface]\nPrivateKey = {KEY}\n"));
        assert_eq!(cut.kind, Problem::Missing);
        assert_eq!(cut.names, ["Address", "PublicKey", "Endpoint"]);
        assert_eq!(problem("client\nremote a 1194\n").kind, Problem::IsOpenvpn);
        assert_eq!(problem("hello").kind, Problem::Unreadable);
        let typo = problem(&file().replacen(KEY, "AAEC", 1));
        assert_eq!(
            (typo.kind, typo.names),
            (Problem::Wrong, vec!["PrivateKey".into()])
        );
        let v6 = problem(&file().replace("10.7.0.4/24, ", ""));
        assert_eq!(v6.kind, Problem::Ipv6Only);
    }
}
