//! Places that programs outside the app reach through one of its VPNs: a database gets a port on
//! this computer, a website gets a browser window.

use super::{
    ids::{DestinationId, VpnId},
    required_text,
    server::canonical_hostname,
    text_enum,
    vpn::Net,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use ts_rs::TS;

/// Ports below this need special rights on some systems.
pub const FIRST_PORT: u16 = 1024;
/// How far the port on this computer is from the real one: 3306 becomes 13306.
const PORT_STEP: u16 = 10_000;
const MAX_URL: usize = 2000;

text_enum!(DestinationKind {
    Mysql => "mysql",
    Postgres => "postgres",
    Mongodb => "mongodb",
    Redis => "redis",
    Sqlserver => "sqlserver",
    Other => "other",
    // Opens in a browser window and has no port here.
    Web => "web",
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DestinationInput {
    pub name: String,
    pub kind: DestinationKind,
    pub host: String,
    pub port: u16,
    /// The page to open. Only for websites.
    pub url: Option<String>,
    pub vpn_id: VpnId,
    /// Where programs on this computer connect. Missing for websites.
    pub local_port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Destination {
    pub id: DestinationId,
    #[serde(flatten)]
    pub content: DestinationInput,
}

/// Only what has a port here has one.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DestinationStatus {
    pub destination_id: DestinationId,
    /// Programs using it right now.
    pub connections: usize,
    /// Another program holds the port.
    pub is_taken: bool,
    /// A program was turned away because the user has to sign in first.
    pub wants_sign_in: bool,
    /// A program was turned away because the user had turned the VPN off.
    pub is_kept_off: bool,
}

/// Browsers that take a profile and a proxy of their own, so that one window goes through a VPN
/// while the user's other windows don't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BrowserKind {
    Edge,
    Chrome,
    Brave,
    Vivaldi,
    Opera,
    OperaGx,
    Firefox,
    Chromium,
}

impl BrowserKind {
    /// The order they are offered in.
    pub const ALL: [Self; 8] = [
        Self::Edge,
        Self::Chrome,
        Self::Firefox,
        Self::Brave,
        Self::Vivaldi,
        Self::Opera,
        Self::OperaGx,
        Self::Chromium,
    ];

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Edge => "edge",
            Self::Chrome => "chrome",
            Self::Brave => "brave",
            Self::Vivaldi => "vivaldi",
            Self::Opera => "opera",
            Self::OperaGx => "opera-gx",
            Self::Firefox => "firefox",
            Self::Chromium => "chromium",
        }
    }
}

/// Whether a browser that goes through a VPN is open.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BrowserWindow {
    pub vpn_id: VpnId,
    pub is_open: bool,
    /// It has been open for a while and nothing of it has come through the VPN.
    pub is_silent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DestinationTest {
    Reached,
    VpnOff,
    /// The VPN doesn't lead there.
    NoRoute,
    /// The machine or a firewall turned the connection down.
    Refused,
    NoAnswer,
    UnknownName,
}

impl DestinationInput {
    pub fn validated(mut self) -> AppResult<Self> {
        self.name = required_text("Name", &self.name, 120)?;
        if self.kind == DestinationKind::Web {
            let url = required_text("Address", self.url.as_deref().unwrap_or(""), MAX_URL)?;
            (self.host, self.port) = page_place(&url)?;
            self.url = Some(url);
            self.local_port = None;
            return Ok(self);
        }
        self.host = canonical_hostname(&self.host)?;
        self.url = None;
        if self.port == 0 {
            return Err(AppError::validation(
                "The port must be between 1 and 65535.",
            ));
        }
        if is_this_computer(&self.host) {
            return Err(own_address());
        }
        if self.local_port.is_none_or(|port| port < FIRST_PORT) {
            return Err(AppError::validation(
                "The port on this computer must be between 1024 and 65535.",
            ));
        }
        Ok(self)
    }

    /// Everything but the name, which can change while programs are connected.
    pub fn leads_like(&self, other: &Self) -> bool {
        let named = Self {
            name: other.name.clone(),
            ..self.clone()
        };
        named == *other
    }
}

fn own_address() -> AppError {
    AppError::validation("This address is your own computer. Enter the one behind the VPN.")
}

fn is_this_computer(host: &str) -> bool {
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback() || address.is_unspecified())
}

/// The host and port of a web page that is safe to hand to a browser.
pub fn page_place(url: &str) -> AppResult<(String, u16)> {
    let bad = || AppError::validation("Enter a web address such as https://rancher.example.com/.");
    let is_plain =
        |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '`' | '\\' | '<' | '>');
    if !url.chars().all(is_plain) {
        return Err(bad());
    }
    let (rest, usual) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (rest, 443),
        (_, Some(rest)) => (rest, 80),
        _ => return Err(bad()),
    };
    let place = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // A name or password in an address belongs to nobody but the user.
    if place.contains('@') {
        return Err(bad());
    }
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => {
            let port = port.parse().ok().filter(|port| *port > 0);
            (host, port.ok_or_else(bad)?)
        }
        _ => (place, usual),
    };
    let host = canonical_hostname(host).map_err(|_| bad())?;
    if is_this_computer(&host) {
        return Err(own_address());
    }
    Ok((host, port))
}

/// The port to suggest first. It never changes by itself once it is saved.
pub fn usual_port(port: u16) -> u16 {
    port.checked_add(PORT_STEP).unwrap_or(port).max(FIRST_PORT)
}

/// Whether an address belongs to what a VPN leads to. One that leads everywhere is only meant to
/// carry what isn't on the public internet, so that signing in elsewhere works as usual.
pub fn belongs_inside(networks: &[String], address: Ipv4Addr) -> bool {
    let is_private = address.is_private() || address.is_link_local() || is_shared(address);
    networks.iter().any(|net| {
        net.parse::<Net>()
            .is_ok_and(|net| net.contains(address) && (net.prefix() > 1 || is_private))
    })
}

/// 100.64.0.0/10, which providers and some VPNs use like private addresses.
fn is_shared(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    a == 100 && (64..128).contains(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: DestinationKind) -> DestinationInput {
        DestinationInput {
            name: " MySQL UAT ".into(),
            kind,
            host: "DB.example.com.".into(),
            port: 3306,
            url: Some("https://Rancher.example.com:8443/dashboard?a=1#top".into()),
            vpn_id: VpnId::new(),
            local_port: Some(13306),
        }
    }

    #[test]
    fn databases_need_ports_and_websites_an_address() {
        let db = input(DestinationKind::Mysql).validated().unwrap();
        assert_eq!(
            (db.name.as_str(), db.host.as_str()),
            ("MySQL UAT", "db.example.com")
        );
        assert_eq!(db.url, None);
        let web = input(DestinationKind::Web).validated().unwrap();
        assert_eq!((web.host.as_str(), web.port), ("rancher.example.com", 8443));
        assert_eq!(web.local_port, None);

        let mut low = input(DestinationKind::Mysql);
        low.local_port = Some(80);
        assert!(low.validated().is_err());
        for host in ["localhost", "127.0.0.1", "127.9.9.9", "::1", "0.0.0.0"] {
            let mut own = input(DestinationKind::Redis);
            own.host = host.into();
            assert!(own.validated().is_err(), "{host}");
        }
    }

    #[test]
    fn only_plain_web_pages_are_accepted() {
        assert_eq!(
            page_place("http://10.20.4.9").unwrap(),
            ("10.20.4.9".into(), 80)
        );
        for url in [
            "rancher.example.com",
            "file:///etc/passwd",
            "--proxy-server=evil",
            "javascript:alert(1)",
            "https://",
            "https://a b/",
            "https://x.example.com:0/",
            "https://kim:secret@x.example.com/",
            "https://x.example.com/\" --flag",
            "https://localhost/",
        ] {
            assert!(page_place(url).is_err(), "{url}");
        }
    }

    #[test]
    fn ports_are_moved_up_by_a_fixed_step() {
        for (port, here) in [(3306, 13306), (27017, 37017), (60000, 60000), (80, 10080)] {
            assert_eq!(usual_port(port), here);
        }
    }

    #[test]
    fn a_vpn_that_leads_everywhere_only_takes_private_addresses() {
        let some = ["10.20.0.0/16".to_owned()];
        let all = ["0.0.0.0/0".to_owned()];
        let halves = ["0.0.0.0/1".to_owned(), "128.0.0.0/1".to_owned()];
        let (inside, other, public) = (
            Ipv4Addr::new(10, 20, 4, 15),
            Ipv4Addr::new(10, 30, 0, 1),
            Ipv4Addr::new(203, 0, 113, 7),
        );
        assert!(belongs_inside(&some, inside) && !belongs_inside(&some, other));
        for everywhere in [&all[..], &halves[..]] {
            assert!(belongs_inside(everywhere, other));
            assert!(!belongs_inside(everywhere, public));
        }
        assert!(!belongs_inside(&[], inside));
    }
}
