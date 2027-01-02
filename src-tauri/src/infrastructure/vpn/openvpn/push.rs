//! What the gateway tells the client to use.

use crate::domain::vpn::{Net, openvpn::Compression};
use std::{net::Ipv4Addr, time::Duration};

#[derive(Debug, Default, PartialEq)]
pub(super) struct Pushed {
    pub address: Option<Ipv4Addr>,
    pub networks: Vec<Net>,
    pub dns: Vec<Ipv4Addr>,
    pub domains: Vec<String>,
    pub peer: Option<u32>,
    pub cipher: Option<String>,
    pub ping: Option<Duration>,
    pub ping_restart: Option<Duration>,
    pub token: Option<String>,
    pub token_user: Option<String>,
    pub mtu: Option<usize>,
    /// Keys come from the TLS session itself.
    pub tls_keys: bool,
    /// The outer value says whether the gateway mentioned it at all.
    pub compression: Option<Option<Compression>>,
    /// Another message with more of the same follows.
    pub more: bool,
}

impl Pushed {
    /// Adds the contents of one `PUSH_REPLY`.
    pub(super) fn read(&mut self, message: &str) {
        self.more = false;
        for option in message.split(',').skip(1) {
            let words: Vec<_> = option.split_whitespace().collect();
            let [name, args @ ..] = words.as_slice() else {
                continue;
            };
            let first = args.first().copied();
            let seconds = || Some(Duration::from_secs(first?.parse().ok()?));
            match *name {
                "ifconfig" => {
                    self.address = first.and_then(|address| address.parse().ok());
                    let net = self.address.zip(args.get(1)).and_then(|(address, mask)| {
                        // Otherwise it is the address of the other end.
                        Net::with_netmask(address, mask.parse().ok()?)
                    });
                    self.networks.extend(net.filter(|net| net.prefix() != 0));
                }
                "route" => {
                    let net = first.and_then(|address| {
                        let mask = match args.get(1) {
                            Some(&"default") | None => Ipv4Addr::BROADCAST,
                            Some(mask) => mask.parse().ok()?,
                        };
                        Net::with_netmask(address.parse().ok()?, mask)
                    });
                    self.networks.extend(net);
                }
                "redirect-gateway" => self.networks.extend("0.0.0.0/0".parse::<Net>()),
                "dhcp-option" => match args {
                    ["DNS", server] => self.dns.extend(server.parse::<Ipv4Addr>()),
                    ["DOMAIN" | "DOMAIN-SEARCH" | "ADAPTER_DOMAIN_SUFFIX", domain] => {
                        self.domains.push((*domain).to_owned());
                    }
                    _ => {}
                },
                "dns" => match args {
                    ["server", _, "address", servers @ ..] => {
                        self.dns.extend(servers.iter().filter_map(|server| {
                            let host = server.split(':').next()?;
                            host.parse::<Ipv4Addr>().ok()
                        }));
                    }
                    ["search-domains", domains @ ..] => {
                        self.domains
                            .extend(domains.iter().map(|domain| (*domain).to_owned()));
                    }
                    _ => {}
                },
                "peer-id" => self.peer = first.and_then(|id| id.parse().ok()),
                "cipher" => self.cipher = first.map(str::to_owned),
                "ping" => self.ping = seconds(),
                "ping-restart" => self.ping_restart = seconds(),
                "auth-token" => self.token = first.map(str::to_owned),
                "auth-token-user" => self.token_user = first.map(str::to_owned),
                "tun-mtu" => self.mtu = first.and_then(|mtu| mtu.parse().ok()),
                "key-derivation" => self.tls_keys |= first == Some("tls-ekm"),
                "protocol-flags" => self.tls_keys |= args.contains(&"tls-ekm"),
                "comp-lzo" => self.compression = Some(Some(Compression::Lzo)),
                "compress" => {
                    self.compression = Some(Some(match first {
                        Some("lzo") => Compression::Lzo,
                        Some("stub-v2" | "lz4-v2") => Compression::V2,
                        _ => Compression::Swap,
                    }));
                }
                "push-continuation" => self.more = first == Some("2"),
                _ => {}
            }
        }
        self.dns.dedup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_in_two_parts() {
        let mut pushed = Pushed::default();
        pushed.read(
            "PUSH_REPLY,route 10.10.0.0 255.255.255.0,dhcp-option DNS 10.10.0.1,\
             dhcp-option DOMAIN corp.example,push-continuation 2",
        );
        assert!(pushed.more);
        pushed.read(
            "PUSH_REPLY,ifconfig 10.8.0.6 255.255.255.0,ping 10,ping-restart 60,peer-id 4,\
             cipher AES-256-GCM,protocol-flags cc-exit tls-ekm,auth-token SESS_ID_x,\
             comp-lzo no,push-continuation 1",
        );
        assert!(!pushed.more && pushed.tls_keys);
        assert_eq!(pushed.address, Some(Ipv4Addr::new(10, 8, 0, 6)));
        let networks: Vec<_> = pushed.networks.iter().map(ToString::to_string).collect();
        assert_eq!(networks, ["10.10.0.0/24", "10.8.0.0/24"]);
        assert_eq!(pushed.peer, Some(4));
        assert_eq!(pushed.domains, ["corp.example"]);
        assert_eq!(pushed.token.as_deref(), Some("SESS_ID_x"));
        assert_eq!(pushed.compression, Some(Some(Compression::Lzo)));
    }
}
