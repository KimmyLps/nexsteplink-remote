"""Stands in for a FortiGate with SSL VPN: password and code, SSO, and PPP over TLS.

Written from what open clients send and expect, not from a real FortiGate. Runs inside a network
namespace: `forti_ssl.py address port certificate key`. Opening /lab/cut drops every tunnel, and
/lab/forget also signs everyone out.
"""

import fcntl
import ipaddress
import os
import secrets
import socket
import ssl
import struct
import sys
import threading
import urllib.parse

ADDRESS, PORT, CERTIFICATE, KEY = sys.argv[1:]
CLIENT = ipaddress.ip_address("10.99.0.2").packed
SERVER = ipaddress.ip_address("10.99.0.1").packed
LCP, IPCP, IPV4 = 0xC021, 0x8021, 0x0021

tun = os.open("/dev/net/tun", os.O_RDWR)
fcntl.ioctl(tun, 0x400454CA, struct.pack("16sH22x", b"ssl0", 0x1001))
os.system("ip addr add 10.99.0.1/24 dev ssl0; ip link set ssl0 up mtu 1354")

cookies, sign_ins, tunnels = set(), set(), []


def frame(packet):
    return struct.pack("!HHH", len(packet) + 6, 0x5050, len(packet)) + packet


def control(protocol, code, number, body=b""):
    return frame(struct.pack("!HHBBH", 0xFF03, protocol, code, number, len(body) + 4) + body)


def read(file, length):
    data = file.read(length)
    if len(data) < length:
        raise EOFError
    return data


class Tunnel:
    def __init__(self, stream):
        self.stream, self.lock = stream, threading.Lock()

    def send(self, data):
        with self.lock:
            self.stream.sendall(data)

    def run(self, file):
        magic = b"\x05\x06" + secrets.token_bytes(4)
        self.send(control(LCP, 1, 1, b"\x01\x04" + struct.pack("!H", 1354) + magic))
        tunnels.append(self)
        while True:
            total, mark, length = struct.unpack("!HHH", read(file, 6))
            assert mark == 0x5050 and total == length + 6, (total, mark, length)
            packet = read(file, length).removeprefix(b"\xff\x03")
            protocol, packet = struct.unpack("!H", packet[:2])[0], packet[2:]
            if protocol == IPV4:
                os.write(tun, packet)
                continue
            code, number, length = struct.unpack("!BBH", packet[:4])
            body = packet[4:length]
            if protocol == LCP and code == 1:
                self.send(control(LCP, 2, number, body))
                self.send(control(IPCP, 1, 1, b"\x03\x06" + SERVER))
            elif protocol == LCP and code == 9:
                self.send(control(LCP, 10, number, body))
            elif protocol == LCP and code == 5:
                self.send(control(LCP, 6, number))
                return
            elif protocol == IPCP and code == 1:
                wrong = unknown = b""
                rest = body
                while rest:
                    option, rest = rest[: rest[1]], rest[rest[1] :]
                    if option[0] != 3:
                        unknown += option
                    elif option[2:] != CLIENT:
                        wrong += b"\x03\x06" + CLIENT
                if unknown:
                    self.send(control(IPCP, 4, number, unknown))
                elif wrong:
                    self.send(control(IPCP, 3, number, wrong))
                else:
                    self.send(control(IPCP, 2, number, body))


def packets():
    while True:
        packet = os.read(tun, 2000)
        for tunnel in tunnels[-1:]:
            try:
                tunnel.send(frame(b"\xff\x03\x00\x21" + packet))
            except OSError:
                pass


SETTINGS = """<?xml version='1.0'?><sslvpn-tunnel ver='2' dtls='0' patch='1'>
<auth-ses tun-connect-without-reauth='1'/><ipv4><assigned-addr ipv4='10.99.0.2'/>
<split-tunnel-info><addr ip='10.10.0.0' mask='255.255.255.0'/></split-tunnel-info></ipv4>
</sslvpn-tunnel>"""
QUESTION = "ret=2,reqid=5,polid=1-1-9,grp=g,portal=p,magic=1-777,tokeninfo=,chal_msg=Enter code"


def serve(stream):
    file = stream.makefile("rb")
    while line := file.readline().decode().split():
        headers = {}
        while header := file.readline().decode().strip():
            name, value = header.split(":", 1)
            headers[name.lower()] = value.strip()
        body = file.read(int(headers.get("content-length", 0))).decode()
        form = dict(urllib.parse.parse_qsl(body))
        url = urllib.parse.urlsplit(line[1])
        query = dict(urllib.parse.parse_qsl(url.query))

        def reply(status, text="", *more):
            head = [f"HTTP/1.1 {status}", "Transfer-Encoding: chunked", *more, "", ""]
            chunks = f"{len(text.encode()):x}\r\n{text}\r\n" if text else ""
            stream.sendall(("\r\n".join(head) + chunks + "0\r\n\r\n").encode())

        def welcome():
            cookie = secrets.token_hex(16)
            cookies.add(cookie)
            flags = "path=/; secure; httponly"
            reply("200 OK", "ret=1,redir=/x", f"Set-Cookie: SVPNCOOKIE={cookie}; {flags}")

        known = next((c for c in cookies if f"SVPNCOOKIE={c}" in headers.get("cookie", "")), None)
        if url.path == "/remote/logincheck":
            if form.get("username") == "joined":
                if form.get("credential") == "good & well123456":
                    welcome()
                else:
                    reply("200 OK", "ret=0,redir=/remote/login", "Set-Cookie: SVPNCOOKIE=; path=/")
            elif form.get("code") == "123456" and form.get("magic") == "1-777":
                welcome()
            elif "code" not in form and form.get("credential") == "good & well":
                reply("200 OK", QUESTION)
            else:
                reply("200 OK", "ret=0,redir=/remote/login", "Set-Cookie: SVPNCOOKIE=; path=/")
        elif url.path == "/remote/saml/start":
            reply("302 Found", "", f"Location: https://{ADDRESS}:{PORT}/idp")
        elif url.path == "/idp":
            number = secrets.token_hex(8)
            sign_ins.add(number)
            reply("302 Found", "", f"Location: http://127.0.0.1:8020/?id={number}")
        elif url.path == "/remote/saml/auth_id" and query.get("id") in sign_ins:
            sign_ins.discard(query["id"])
            welcome()
        elif url.path == "/saml_login":
            # The same for IPsec, where a number of the client's own stands for the attempt.
            reply("200 OK", f'<script>window.location="/saml?uid={form["UID"]}";</script>')
        elif url.path == "/saml":
            token = secrets.token_hex(16)
            with open("sso-tokens", "a") as tokens:
                print(query["uid"], token, file=tokens)
            reply("302 Found", "", f"Location: http://127.0.0.1:8020/?tokenid={token}&username=kim")
        elif url.path == "/remote/fortisslvpn_xml" and known:
            reply("200 OK", SETTINGS)
        elif url.path == "/remote/sslvpn-tunnel" and known:
            return Tunnel(stream).run(file)
        elif url.path == "/remote/logout" and known:
            cookies.discard(known)
            reply("200 OK")
        elif url.path in ("/lab/cut", "/lab/forget"):
            if url.path == "/lab/forget":
                cookies.clear()
            for tunnel in tunnels:
                try:
                    tunnel.stream.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass  # It ended by itself.
            tunnels.clear()
            reply("200 OK", f"{len(cookies)}")
        else:
            reply("403 Forbidden")


def handle(connection):
    try:
        serve(context.wrap_socket(connection, server_side=True))
    except (EOFError, OSError) as error:
        print("closed", repr(error), flush=True)


context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain(CERTIFICATE, KEY)
threading.Thread(target=packets, daemon=True).start()
listener = socket.create_server((ADDRESS, int(PORT)))
while True:
    threading.Thread(target=handle, args=(listener.accept()[0],), daemon=True).start()
