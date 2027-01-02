#!/bin/bash
# Builds simulated VPN gateways on this machine, one network namespace each, for `vpn_lab.rs`.
# Every office uses the same inside addresses on purpose. Run as root on a throwaway machine.
# Needs: wireguard-go wireguard-tools openvpn strongswan-swanctl charon-systemd
#        libcharon-extra-plugins openssl python3
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
LAB=${LAB:-/tmp/vpn-lab}
"$HERE/down.sh"
mkdir -p "$LAB"
cd "$LAB"

openssl req -x509 -newkey rsa:2048 -nodes -keyout ca.key -out ca.pem -subj /CN=labca -days 30 2>/dev/null
cert() { # name, extensions
  openssl req -newkey rsa:2048 -nodes -keyout "$1.key" -out "$1.csr" -subj "/CN=$1" 2>/dev/null
  printf '%s\n' "$2" >"$1.ext"
  openssl x509 -req -in "$1.csr" -CA ca.pem -CAkey ca.key -CAcreateserial -out "$1.pem" -days 30 -extfile "$1.ext" 2>/dev/null
}
cert gate "subjectAltName=DNS:gate.lab,IP:203.0.113.2,IP:203.0.113.6,IP:203.0.113.10,IP:203.0.113.14
extendedKeyUsage=serverAuth"
cert client "extendedKeyUsage=clientAuth"

i=0
for office in wg ovpn ipsec ssl; do
  ip netns add "$office"
  ip link add "v$office" type veth peer name pub netns "$office"
  ip addr add "203.0.113.$((i * 4 + 1))/30" dev "v$office"
  ip link set "v$office" up
  ip -n "$office" addr add "203.0.113.$((i * 4 + 2))/30" dev pub
  ip -n "$office" link set pub up
  ip -n "$office" link set lo up
  ip -n "$office" addr add 10.10.0.10/32 dev lo
  ip netns exec "$office" python3 "$HERE/behind.py" 10.10.0.10 "$office" >/dev/null 2>&1 &
  i=$((i + 1))
done

# WireGuard, 203.0.113.2
wg genkey >wgs; wg genkey >wgc; wg genpsk >wgp
ip netns exec wg wireguard-go wg0 >wg.log 2>&1
ip netns exec wg wg set wg0 listen-port 51820 private-key wgs \
  peer "$(wg pubkey <wgc)" preshared-key wgp allowed-ips 10.99.0.2/32
ip -n wg addr add 10.99.0.1/24 dev wg0
ip -n wg link set wg0 up mtu 1420
cat >wg.conf <<C
[Interface]
PrivateKey = $(cat wgc)
Address = 10.99.0.2/32

[Peer]
PublicKey = $(wg pubkey <wgs)
PresharedKey = $(cat wgp)
AllowedIPs = 10.10.0.0/24
Endpoint = 203.0.113.2:51820
PersistentKeepalive = 25
C
# OpenVPN, 203.0.113.6: new and old ways of doing everything
openvpn --genkey secret ta.key
openvpn --genkey tls-crypt-v2-server v2s.key
openvpn --tls-crypt-v2 v2s.key --genkey tls-crypt-v2-client v2c.key >/dev/null
ovpn() { # port, protocol, net, more settings
  cat >"ovpn$1.conf" <<C
port $1
proto $2
dev tun$1
topology subnet
server $3 255.255.255.0
push "route 10.10.0.0 255.255.255.0"
keepalive 2 10
ca ca.pem
cert gate.pem
key gate.key
dh none
verb 4
$4
C
  ip netns exec ovpn openvpn --cd "$LAB" --config "ovpn$1.conf" --log "ovpn$1.log" --daemon
}
AUTH="script-security 2
auth-user-pass-verify $HERE/check.py via-file
verify-client-cert none"
ovpn 1194 udp 10.99.0.0 "tls-crypt ta.key
reneg-sec 12
hand-window 5
auth-gen-token 3600
$AUTH"
ovpn 1195 tcp-server 10.98.0.0 "tls-auth ta.key 0
data-ciphers AES-256-CBC
auth SHA256
comp-lzo no
push \"comp-lzo no\"
verify-client-cert require"
ovpn 1196 udp 10.97.0.0 "tls-crypt-v2 v2s.key force-cookie
$AUTH"
inline() { printf '<%s>\n%s\n</%s>\n' "$1" "$(cat "$2")" "$1"; }
{
  printf 'client\ndev tun\nremote 203.0.113.6 1194 udp\nauth-user-pass\nremote-cert-tls server\n'
  inline ca ca.pem; inline tls-crypt ta.key
} >ovpn-new.ovpn
{
  printf 'client\ndev tun\nremote 203.0.113.6 1195 tcp\ncipher AES-256-CBC\nauth SHA256\ncomp-lzo no\nkey-direction 1\n'
  inline ca ca.pem; inline cert client.pem; inline key client.key; inline tls-auth ta.key
} >ovpn-old.ovpn
{
  printf 'client\ndev tun\nremote 203.0.113.6 1196 udp\nauth-user-pass\n'
  inline ca ca.pem; inline tls-crypt-v2 v2c.key
} >ovpn-v2.ovpn
# FortiGate SSL VPN, 203.0.113.14
ip netns exec ssl python3 "$HERE/forti_ssl.py" 203.0.113.14 10443 gate.pem gate.key >ssl.log 2>&1 &
sleep 1
echo "the lab is up"
