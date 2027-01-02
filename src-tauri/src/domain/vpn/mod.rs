//! VPNs that exist inside Nex Remote only. Nothing else on the computer goes through them.

pub mod openvpn;
pub mod wireguard;

use super::{
    ids::{ServerId, VpnId},
    rancher::CertificateTrust,
    required_text,
    secret::Secret,
    server::canonical_hostname,
    text_enum,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::{fmt, net::Ipv4Addr, str::FromStr};
use ts_rs::TS;

/// Longer than any profile seen, certificates included.
pub const MAX_PROFILE_BYTES: usize = 256 * 1024;

text_enum!(VpnKind {
    Wireguard => "wireguard",
    Openvpn => "openvpn",
    FortiSsl => "forti_ssl",
    FortiIpsec => "forti_ipsec",
});

impl VpnKind {
    /// Set up by a file from the admin rather than by filling in a form.
    pub fn has_profile(self) -> bool {
        matches!(self, Self::Wireguard | Self::Openvpn)
    }
}

text_enum!(VpnAuth {
    // Whatever the file holds is enough.
    Key => "key",
    Password => "password",
    // A password, then a one-time code.
    Code => "code",
    // The organisation's own page, in the user's browser.
    Sso => "sso",
});

text_enum!(IkeVersion {
    V1 => "v1",
    V2 => "v2",
});

text_enum!(IkeMode {
    Aggressive => "aggressive",
    Main => "main",
});

text_enum!(
    /// How the gateway shows who it is.
    IkeProof {
        SharedKey => "shared_key",
        Certificate => "certificate",
    }
);

/// Diffie-Hellman groups the app can use, strongest first.
pub const DH_GROUPS: [u16; 7] = [31, 20, 19, 16, 15, 14, 5];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IkeSettings {
    pub version: IkeVersion,
    /// Only matters for version 1.
    pub mode: IkeMode,
    pub proof: IkeProof,
    /// What the gateway knows this kind of user by, when the admin gave one.
    pub peer_id: Option<String>,
    /// The Diffie-Hellman group. Missing to let the app find one.
    pub group: Option<u16>,
    /// Where the gateway serves its sign-in page for SSO.
    pub sso_port: Option<u16>,
}

/// What a file says, for the user to check before saving.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnSummary {
    /// Missing when the gateway hands it out.
    pub address: Option<String>,
    /// Empty when the gateway says so later.
    pub networks: Vec<String>,
    pub dns: Vec<String>,
    /// The file asks for everything to go through the VPN. Here only chosen servers do.
    pub all_traffic: bool,
    /// The file names scripts to run. They never are.
    pub has_scripts: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnInput {
    pub name: String,
    pub kind: VpnKind,
    pub gateway: String,
    pub port: u16,
    pub auth: VpnAuth,
    /// The gateway wants the code right behind the password instead of asking for it. Only for
    /// FortiGate: OpenVPN's file or the lack of a question there says so.
    #[serde(default)]
    pub joins_code: bool,
    pub username: Option<String>,
    pub starts_with_app: bool,
    /// Only for IPsec.
    pub ike: Option<IkeSettings>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vpn {
    pub id: VpnId,
    pub content: VpnInput,
    /// For IPsec and SSL VPN, what the gateway said the last time.
    pub summary: VpnSummary,
    /// The file, or the pre-shared key.
    #[serde(skip)]
    pub key_ref: Option<String>,
    #[serde(skip)]
    pub password_ref: Option<String>,
    /// The gateway's certificate, when this computer knows none of its issuers.
    pub trust: Option<CertificateTrust>,
}

/// A VPN as the UI sees it, without secrets.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnView {
    pub id: VpnId,
    #[serde(flatten)]
    pub content: VpnInput,
    pub summary: VpnSummary,
    /// The file or the pre-shared key is there. Settings that came from a backup have neither.
    pub has_key: bool,
    pub has_password: bool,
}

impl From<&Vpn> for VpnView {
    fn from(vpn: &Vpn) -> Self {
        Self {
            id: vpn.id,
            content: vpn.content.clone(),
            summary: vpn.summary.clone(),
            has_key: vpn.key_ref.is_some() || !vpn.content.needs_key(),
            has_password: vpn.password_ref.is_some(),
        }
    }
}

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnSave {
    /// Missing for a new one.
    pub id: Option<VpnId>,
    pub content: VpnInput,
    /// The text of the file, or the pre-shared key. Missing to keep the one there is.
    pub key: Option<Secret>,
    /// Use the file that was chosen last.
    pub has_file: bool,
    /// Every server that goes through it. Others that did no longer do.
    pub servers: Vec<ServerId>,
}

impl VpnInput {
    /// Takes the gateway and the way to sign in from the file, when there is one.
    pub fn validated(mut self, key: Option<&Secret>) -> AppResult<(Self, Option<VpnSummary>)> {
        self.name = required_text("Name", &self.name, 120)?;
        let mut summary = None;
        if let (true, Some(text)) = (self.kind.has_profile(), key) {
            let profile = read_profile(self.kind, text.expose()).map_err(|problem| {
                AppError::validation(format!("This file can't be used ({:?}).", problem.kind))
            })?;
            self.gateway = profile.gateway;
            self.port = profile.port;
            // Some gateways want a code behind the password, and only the user knows it.
            let adds_code = self.kind == VpnKind::Openvpn && self.auth == VpnAuth::Code;
            if !(adds_code && profile.auth == VpnAuth::Password) {
                self.auth = profile.auth;
            }
            summary = Some(profile.summary);
        }
        let (host, realm) = split_realm(&self.gateway);
        let host = canonical_hostname(host)?;
        self.gateway = match (self.kind, realm) {
            (VpnKind::FortiSsl, Some(realm)) => {
                format!("{host}/{}", required_text("Realm", realm, 64)?)
            }
            _ => host,
        };
        if self.port == 0 {
            return Err(AppError::validation("Port must be between 1 and 65535."));
        }
        self.username = match self.username.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(name) => Some(required_text("User name", name, 256)?),
        };
        self.joins_code &= !self.kind.has_profile() && self.auth == VpnAuth::Code;
        if self.kind != VpnKind::FortiIpsec {
            self.ike = None;
        } else {
            self.ike = Some(self.ike.take().unwrap_or_default().validated(self.auth)?);
        }
        if !self.kind.has_profile() {
            match self.auth {
                VpnAuth::Key => return Err(AppError::validation("Choose how to sign in.")),
                VpnAuth::Sso => self.username = None,
                VpnAuth::Password | VpnAuth::Code if self.username.is_none() => {
                    return Err(AppError::validation("User name is required."));
                }
                VpnAuth::Password | VpnAuth::Code => {}
            }
        }
        Ok((self, summary))
    }

    /// Without the file or the pre-shared key there is nothing to connect with.
    pub fn needs_key(&self) -> bool {
        self.kind.has_profile()
            || self
                .ike
                .as_ref()
                .is_some_and(|ike| ike.proof == IkeProof::SharedKey)
    }

    /// Whether a change from `other` needs the VPN to connect again.
    pub fn connects_like(&self, other: &Self) -> bool {
        let place = |vpn: &Self| {
            (
                vpn.kind,
                vpn.gateway.clone(),
                vpn.port,
                (vpn.auth, vpn.joins_code),
                vpn.username.clone(),
                vpn.ike.clone(),
            )
        };
        place(self) == place(other)
    }

    pub fn host(&self) -> &str {
        split_realm(&self.gateway).0
    }

    /// The part of an SSL VPN's address that picks a group of users.
    pub fn realm(&self) -> Option<&str> {
        split_realm(&self.gateway).1
    }
}

/// `https://vpn.example.com/staff` and `vpn.example.com/staff` both lead to the realm `staff`.
fn split_realm(gateway: &str) -> (&str, Option<&str>) {
    let gateway = gateway.trim();
    let gateway = gateway.strip_prefix("https://").unwrap_or(gateway);
    match gateway.split_once('/') {
        Some((host, realm)) => {
            let realm = realm.trim_matches('/');
            (host, (!realm.is_empty()).then_some(realm))
        }
        None => (gateway, None),
    }
}

impl Default for IkeSettings {
    fn default() -> Self {
        Self {
            version: IkeVersion::V2,
            mode: IkeMode::Aggressive,
            proof: IkeProof::SharedKey,
            peer_id: None,
            group: None,
            sso_port: None,
        }
    }
}

impl IkeSettings {
    fn validated(mut self, auth: VpnAuth) -> AppResult<Self> {
        self.peer_id = match self.peer_id.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(id) => Some(required_text("Peer ID", id, 128)?),
        };
        if self.group.is_some_and(|group| !DH_GROUPS.contains(&group)) {
            return Err(AppError::validation("This DH group isn't supported."));
        }
        if self.version == IkeVersion::V1 {
            if self.proof == IkeProof::Certificate {
                return Err(AppError::validation(
                    "With IKEv1 the gateway needs a pre-shared key.",
                ));
            }
            if auth == VpnAuth::Sso {
                return Err(AppError::validation("SSO needs IKEv2."));
            }
        }
        self.sso_port = match (auth, self.sso_port) {
            (VpnAuth::Sso, None | Some(0)) => {
                return Err(AppError::validation("Enter the gateway's SSO port."));
            }
            (VpnAuth::Sso, port) => port,
            _ => None,
        };
        Ok(self)
    }
}

/// What a file holds that the app can show and use.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnProfile {
    pub gateway: String,
    pub port: u16,
    pub auth: VpnAuth,
    pub summary: VpnSummary,
}

text_enum!(ProfileProblemKind {
    Empty => "empty",
    // It belongs to the other kind of VPN.
    IsOpenvpn => "is_openvpn",
    IsWireguard => "is_wireguard",
    Unreadable => "unreadable",
    Missing => "missing",
    // Lines whose value makes no sense.
    Wrong => "wrong",
    Ipv6Only => "ipv6_only",
    NoRemote => "no_remote",
    Tap => "tap",
    // A file it names isn't part of it.
    NeedsFile => "needs_file",
    EncryptedKey => "encrypted_key",
    // One fixed key for both sides, without certificates.
    StaticKey => "static_key",
    // A setting that the app can't do, and that the gateway would insist on.
    Unsupported => "unsupported",
});

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProfileProblem {
    pub kind: ProfileProblemKind,
    /// The settings or files it is about.
    pub names: Vec<String>,
}

impl ProfileProblem {
    fn new(kind: ProfileProblemKind, names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            kind,
            names: names.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<ProfileProblemKind> for ProfileProblem {
    fn from(kind: ProfileProblemKind) -> Self {
        Self {
            kind,
            names: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "result", rename_all = "camelCase")]
#[ts(export)]
pub enum VpnReading {
    Usable(VpnProfile),
    Problem(ProfileProblem),
}

pub fn read_profile(kind: VpnKind, text: &str) -> Result<VpnProfile, ProfileProblem> {
    if text.trim().is_empty() {
        return Err(ProfileProblemKind::Empty.into());
    }
    if text.len() > MAX_PROFILE_BYTES {
        return Err(ProfileProblemKind::Unreadable.into());
    }
    match kind {
        VpnKind::Wireguard => wireguard::WgProfile::read(text).map(|profile| profile.shown()),
        VpnKind::Openvpn => openvpn::OvpnProfile::read(text).map(|profile| profile.shown()),
        VpnKind::FortiSsl | VpnKind::FortiIpsec => Err(ProfileProblemKind::Unreadable.into()),
    }
}

/// A range of IPv4 addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Net {
    address: Ipv4Addr,
    prefix: u8,
}

/// Whether one computer can have this address.
pub fn is_for_one(address: Ipv4Addr) -> bool {
    !(address.is_unspecified() || address.is_multicast() || address.is_broadcast())
}

impl Net {
    pub fn new(address: Ipv4Addr, prefix: u8) -> Option<Self> {
        (prefix <= 32).then(|| Self {
            address: Ipv4Addr::from_bits(address.to_bits() & mask(prefix)),
            prefix,
        })
    }

    pub fn with_netmask(address: Ipv4Addr, netmask: Ipv4Addr) -> Option<Self> {
        let prefix = netmask.to_bits().leading_ones() as u8;
        (mask(prefix) == netmask.to_bits()).then(|| Self::new(address, prefix))?
    }

    pub fn contains(&self, address: Ipv4Addr) -> bool {
        address.to_bits() & mask(self.prefix) == self.address.to_bits()
    }

    pub fn is_everything(&self) -> bool {
        self.prefix == 0
    }

    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// The first and last address.
    pub fn bounds(&self) -> (Ipv4Addr, Ipv4Addr) {
        let last = self.address.to_bits() | !mask(self.prefix);
        (self.address, Ipv4Addr::from_bits(last))
    }
}

fn mask(prefix: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0)
}

impl fmt::Display for Net {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix)
    }
}

impl FromStr for Net {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (address, prefix) = text.trim().split_once('/').unwrap_or((text.trim(), "32"));
        let address = address.trim().parse().map_err(|_| ())?;
        Self::new(address, prefix.trim().parse().map_err(|_| ())?).ok_or(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum VpnStep {
    FindGateway,
    Verify,
    SignIn,
    GetAddress,
}

/// What the user has to do before the VPN can go on.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum VpnQuestion {
    Certificate {
        host: String,
        fingerprint: String,
        issuer: String,
        valid_until: Option<String>,
        /// Another certificate was accepted here before.
        changed: bool,
    },
    Password {
        username: Option<String>,
        /// The gateway didn't take the last one.
        refused: bool,
    },
    Code {
        refused: bool,
        /// The gateway's own words, when it has any.
        prompt: Option<String>,
        /// The password was saved earlier rather than typed just now.
        saved_password: bool,
    },
    /// The sign-in page is open in the user's browser.
    Browser,
}

#[derive(Debug, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum VpnAnswer {
    Trust {
        fingerprint: String,
    },
    Password {
        username: String,
        password: Secret,
        keep: bool,
    },
    Code {
        code: Secret,
    },
    /// Forget the password used so far and ask for another.
    OtherPassword,
    OpenBrowser,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum VpnState {
    Off,
    Starting {
        step: VpnStep,
    },
    Asking {
        step: VpnStep,
        question: VpnQuestion,
    },
    On {
        /// Milliseconds since 1970.
        since: i64,
    },
    /// It dropped and is being made again.
    Retrying {
        tries: u32,
    },
    /// The gateway wants a new sign-in.
    Expired,
    Failed {
        step: VpnStep,
        error: AppError,
    },
}

impl VpnState {
    /// Counts as switched on, even while it isn't ready.
    pub fn is_running(&self) -> bool {
        !matches!(self, Self::Off | Self::Expired | Self::Failed { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VpnStatus {
    pub vpn_id: VpnId,
    pub state: VpnState,
    pub address: Option<String>,
    pub networks: Vec<String>,
    /// Seconds since anything came from the gateway.
    pub last_reply: Option<u32>,
}

impl VpnStatus {
    pub fn off(vpn_id: VpnId) -> Self {
        Self {
            vpn_id,
            state: VpnState::Off,
            address: None,
            networks: Vec::new(),
            last_reply: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forti(kind: VpnKind, auth: VpnAuth) -> VpnInput {
        VpnInput {
            name: "Office".into(),
            kind,
            gateway: " https://VPN.example.com/staff/ ".into(),
            port: 443,
            auth,
            username: Some(" kimmy ".into()),
            joins_code: false,
            starts_with_app: false,
            ike: None,
        }
    }

    #[test]
    fn networks() {
        let net: Net = "10.20.7.9/16".parse().unwrap();
        assert_eq!(net.to_string(), "10.20.0.0/16");
        assert!(net.contains(Ipv4Addr::new(10, 20, 255, 1)));
        assert!(!net.contains(Ipv4Addr::new(10, 21, 0, 1)));
        assert_eq!(net.bounds().1, Ipv4Addr::new(10, 20, 255, 255));
        assert!("0.0.0.0/0".parse::<Net>().unwrap().is_everything());
        assert!("10.0.0.0/33".parse::<Net>().is_err());
        let one = Net::with_netmask(Ipv4Addr::new(10, 1, 2, 3), Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(one.unwrap().to_string(), "10.1.2.0/24");
        assert!(Net::with_netmask(Ipv4Addr::LOCALHOST, Ipv4Addr::new(255, 0, 255, 0)).is_none());
    }

    #[test]
    fn the_realm_belongs_to_ssl_vpn() {
        let (vpn, _) = forti(VpnKind::FortiSsl, VpnAuth::Code)
            .validated(None)
            .unwrap();
        assert_eq!(
            (vpn.host(), vpn.realm()),
            ("vpn.example.com", Some("staff"))
        );
        assert_eq!(vpn.username.as_deref(), Some("kimmy"));
        let (vpn, _) = forti(VpnKind::FortiIpsec, VpnAuth::Password)
            .validated(None)
            .unwrap();
        assert_eq!(
            (vpn.gateway.as_str(), vpn.realm()),
            ("vpn.example.com", None)
        );
        assert!(vpn.ike.is_some());
    }

    #[test]
    fn a_code_goes_behind_the_password_only_where_it_can() {
        let joins = |kind, auth| {
            let vpn = VpnInput {
                joins_code: true,
                ..forti(kind, auth)
            };
            vpn.validated(None).unwrap().0.joins_code
        };
        assert!(joins(VpnKind::FortiIpsec, VpnAuth::Code));
        assert!(joins(VpnKind::FortiSsl, VpnAuth::Code));
        assert!(!joins(VpnKind::FortiIpsec, VpnAuth::Password));
        assert!(!joins(VpnKind::Openvpn, VpnAuth::Code));

        // VPNs from before this setting.
        let mut saved = serde_json::to_value(forti(VpnKind::FortiSsl, VpnAuth::Code)).unwrap();
        saved.as_object_mut().unwrap().remove("joinsCode");
        let old: VpnInput = serde_json::from_value(saved).unwrap();
        assert!(!old.joins_code);
        let new = VpnInput {
            joins_code: true,
            ..old.clone()
        };
        assert!(!new.connects_like(&old));
    }

    #[test]
    fn forms_need_what_the_sign_in_uses() {
        let nobody = VpnInput {
            username: None,
            ..forti(VpnKind::FortiSsl, VpnAuth::Password)
        };
        assert!(nobody.validated(None).is_err());
        assert!(
            forti(VpnKind::FortiSsl, VpnAuth::Key)
                .validated(None)
                .is_err()
        );
        let sso = |port, version| VpnInput {
            ike: Some(IkeSettings {
                sso_port: port,
                version,
                ..IkeSettings::default()
            }),
            ..forti(VpnKind::FortiIpsec, VpnAuth::Sso)
        };
        assert!(sso(None, IkeVersion::V2).validated(None).is_err());
        assert!(sso(Some(10443), IkeVersion::V1).validated(None).is_err());
        let (vpn, _) = sso(Some(10443), IkeVersion::V2).validated(None).unwrap();
        assert_eq!(vpn.username, None);
    }
}
