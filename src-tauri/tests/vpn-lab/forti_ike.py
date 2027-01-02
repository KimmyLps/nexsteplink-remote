"""Stands in for the parts of a FortiGate's IPsec that strongSwan doesn't have: asking for a code.

IKEv1 (main mode) asks with a second XAuth question, and IKEv2 with FortiGate's own addition to EAP.
The user "joined" has to put the code right behind the password instead.
SSO tokens come from `forti_ssl.py` through a file. Written from what other open clients describe,
not from a real FortiGate. Only IKE is here: no packets go through.
`forti_ike.py address`.
"""

import hashlib
import hmac
import os
import select
import socket
import struct
import sys

from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

ADDRESS = sys.argv[1]
KEY, USER, PASSWORD, CODE = b"shared & secret", b"kim", "good & well", b"123456"
JOINED = b"joined"
VENDOR_CODES = bytes.fromhex("c1dc4350476b98a429b91781914ca43e")


def sha1(*parts):
    return hashlib.sha1(b"".join(parts)).digest()


def prf(key, *parts):
    return hmac.new(key, b"".join(parts), "sha256").digest()


def md4(data):
    a = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476]
    data += b"\x80" + b"\0" * ((55 - len(data)) % 64) + struct.pack("<Q", len(data) * 8)
    rounds = [
        (lambda x, y, z: x & y | ~x & z, 0, range(16), (3, 7, 11, 19)),
        (
            lambda x, y, z: x & y | x & z | y & z,
            0x5A827999,
            [0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15],
            (3, 5, 9, 13),
        ),
        (
            lambda x, y, z: x ^ y ^ z,
            0x6ED9EBA1,
            [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15],
            (3, 9, 11, 15),
        ),
    ]
    for at in range(0, len(data), 64):
        words, h = struct.unpack("<16I", data[at : at + 64]), a[:]
        for mix, add, order, shifts in rounds:
            for step, word in enumerate(order):
                total = (h[0] + mix(*h[1:]) + words[word] + add) & 0xFFFFFFFF
                shift = shifts[step % 4]
                h = [h[3], (total << shift | total >> (32 - shift)) & 0xFFFFFFFF, h[1], h[2]]
        a = [(x + y) & 0xFFFFFFFF for x, y in zip(a, h)]
    return struct.pack("<4I", *a)


def des(key, block):
    bits = int.from_bytes(key, "big")
    key = bytes((bits >> (49 - 7 * at) & 0x7F) << 1 for at in range(8))
    encryptor = Cipher(algorithms.TripleDES(key * 3), modes.ECB()).encryptor()
    return encryptor.update(block)


def mschap(name, password, theirs, ours):
    challenge = sha1(ours, theirs, name)[:8]
    once = md4(password.encode("utf-16-le"))
    twice, key = md4(once), once + b"\0" * 5
    answer = b"".join(des(key[at : at + 7], challenge) for at in (0, 7, 14))
    proof = sha1(twice, answer, b"Magic server to client signing constant")
    proof = sha1(proof, challenge, b"Pad to make it do more than one iteration")
    master = sha1(twice, answer, b"This is the MPPE Master Key")[:16]
    side = b"On the client side, this is the %s key; on the server side, it is the %s key."
    ways = (side % (b"send", b"receive"), side % (b"receive", b"send"))
    shared = b"".join(sha1(master, b"\0" * 40, way, b"\xf2" * 40)[:16] for way in ways)
    return answer, proof, shared + b"\0" * 32


def payloads(kind, data):
    found = []
    while kind:
        following, _, length = struct.unpack("!BBH", data[:4])
        found.append((kind, data[4:length]))
        kind, data = following, data[length:]
    return found


def chain(found):
    out = b""
    for at, (_, body) in enumerate(found):
        following = found[at + 1][0] if at + 1 < len(found) else 0
        out += struct.pack("!BBH", following, 0, len(body) + 4) + body
    return out


def get(found, kind):
    return next(body for have, body in found if have == kind)


class Exchange:
    """A P-256 key."""

    def __init__(self, theirs):
        own = ec.generate_private_key(ec.SECP256R1())
        peer = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), b"\4" + theirs)
        self.secret = own.exchange(ec.ECDH(), peer)
        point = (Encoding.X962, PublicFormat.UncompressedPoint)
        self.public = own.public_key().public_bytes(*point)[1:]


class V1:
    """AES-256 with SHA-256 and group 19. Any other offer is ignored."""

    def __init__(self, spi):
        self.spis = spi + os.urandom(8)
        self.stage, self.talks = "start", {}

    def header(self, kind, exchange, flags, number, body):
        return self.spis + struct.pack("!BBBBII", kind, 16, exchange, flags, number, 28 + len(body)) + body

    def crypt(self, number, data, encrypt):
        iv = self.talks.get(number)
        if iv is None:
            iv = hashlib.sha256(self.iv + struct.pack("!I", number)).digest()[:16]
        cipher = Cipher(algorithms.AES(self.key), modes.CBC(iv))
        work = cipher.encryptor() if encrypt else cipher.decryptor()
        done = work.update(data)
        self.talks[number] = (done if encrypt else data)[-16:]
        return done

    def seal(self, exchange, number, found, extra=b""):
        proof = prf(self.a, struct.pack("!I", number), extra, chain(found))
        return self.sealed(exchange, number, [(8, proof), *found])

    def sealed(self, exchange, number, found):
        body = chain(found)
        body += b"\0" * (-len(body) % 16)
        return self.header(found[0][0], exchange, 1, number, self.crypt(number, body, True))

    def question(self, kind, attributes):
        self.number = int.from_bytes(os.urandom(4), "big")
        return self.seal(6, self.number, [(14, struct.pack("!BBH", kind, 0, 7) + attributes)])

    def take(self, message):
        kind, _, exchange, flags, number, length = struct.unpack("!BBBBII", message[16:28])
        body = message[28:length]
        if flags & 1:
            body = self.crypt(number, body, False)
        found = payloads(kind, body)
        if self.stage == "start":
            self.offer = get(found, 1)
            self.stage = "keys"
            # One transform: AES, 256 bits, SHA-256, XAuth with a shared key, group 19.
            picked = b"\x80\1\0\7\x80\x0e\1\0\x80\2\0\4\x80\3\xfd\xe9\x80\4\0\x13"
            picked = struct.pack("!BBHBBH", 0, 0, 8 + len(picked), 1, 1, 0) + picked
            picked = struct.pack("!BBHBBBB", 0, 0, 8 + len(picked), 1, 1, 0, 1) + picked
            return [self.header(1, 2, 0, 0, chain([(1, b"\0\0\0\1" * 2 + picked)]))]
        if self.stage == "keys":
            theirs, nonce = get(found, 4), get(found, 10)
            mine, own = Exchange(theirs), os.urandom(20)
            self.root = prf(KEY, nonce, own)
            self.d = prf(self.root, mine.secret, self.spis, b"\0")
            self.a = prf(self.root, self.d, mine.secret, self.spis, b"\1")
            self.key = prf(self.root, self.a, mine.secret, self.spis, b"\2")
            self.iv = hashlib.sha256(theirs + mine.public).digest()[:16]
            self.talks[0] = self.iv
            self.publics, self.stage = (theirs, mine.public), "proof"
            answer = [(4, mine.public), (10, own), (20, os.urandom(32)), (20, os.urandom(32))]
            return [self.header(4, 2, 0, 0, chain(answer))]
        if self.stage == "proof":
            i, r = self.spis[:8], self.spis[8:]
            proof = prf(self.root, *self.publics, i, r, self.offer, get(found, 5))
            assert proof == get(found, 8)
            own = b"\1\0\0\0" + socket.inet_aton(ADDRESS)
            proof = prf(self.root, *self.publics[::-1], r, i, self.offer, own)
            last = self.sealed(2, 0, [(5, own), (8, proof)])
            self.iv, self.stage = self.talks[0], "password"
            return [last, self.question(1, b"\x40\x88\0\0\x40\x89\0\0\x40\x8a\0\0")]
        proof = prf(self.a, struct.pack("!I", number), chain(found[1:]))
        assert found[0] == (8, proof)
        if exchange == 32:
            return [self.quick(number, found)]
        if exchange != 6:
            return []
        content = get(found, 14)
        if number != self.number:
            # The client asks for an address.
            given = struct.pack("!BBH", 2, 0, 1) + b"\0\1\0\4" + socket.inet_aton("10.97.0.9")
            return [self.seal(6, number, [(14, given)])]
        given, at = {}, 4
        while at < len(content):
            name, size = struct.unpack("!HH", content[at : at + 4])
            given[name] = content[at + 4 : at + 4 + size]
            at += 4 + size
        if self.stage == "password" and given[16521] == JOINED:
            # Asks the same again without a word, three times in all.
            self.tries = getattr(self, "tries", 0) + 1
            fine = given[16522] == PASSWORD.encode() + CODE
            if not fine and self.tries < 3:
                return [self.question(1, b"\x40\x88\0\0\x40\x89\0\0\x40\x8a\0\0")]
            self.stage = "done"
            return [self.question(3, struct.pack("!HH", 16527 | 0x8000, fine))]
        if self.stage == "password" and given[16522] == PASSWORD.encode() and given[16521] == USER:
            self.stage = "code"
            text = b"Please enter token code:"
            return [self.question(1, struct.pack("!HH", 16524, len(text)) + text + b"\x40\x89\0\0\x40\x8a\0\0")]
        if self.stage in ("password", "code"):
            fine = self.stage == "code" and given[16522] == CODE
            self.stage = "done"
            return [self.question(3, struct.pack("!HH", 16527 | 0x8000, fine))]
        return []

    def quick(self, number, found):
        if len(found) == 1:
            return b""
        offer = get(found, 1)
        # The first transform, as it came.
        # It stands after the DOI, the situation, and the proposal with its SPI.
        (size,) = struct.unpack("!H", offer[22:24])
        picked = b"\0" + offer[21 : 20 + size]
        picked = struct.pack("!BBHBBBB", 0, 0, 12 + len(picked), 1, 3, 4, 1) + b"\1\2\3\4" + picked
        answer = [(1, offer[:8] + picked), (10, os.urandom(20))]
        for kind, body in found:
            if kind == 4:
                # Whatever group it is, only the form matters: no packets go through.
                half = Exchange(body) if len(body) == 64 else None
                answer.append((4, half.public if half else body))
            if kind == 5:
                answer.append((5, body))
        return self.seal(32, number, answer, get(found, 10))


class V2:
    """AES-GCM-256 with SHA-256 and group 19. Asks for another group when it gets one."""

    def __init__(self, spi):
        self.spis = spi + os.urandom(8)
        self.stage, self.answers = "identity", {}

    def header(self, kind, exchange, number, length):
        return self.spis + struct.pack("!BBBBII", kind, 32, exchange, 32, number, length)

    def seal(self, exchange, number, found):
        body = chain(found) + b"\0"
        iv, length = os.urandom(8), 28 + 4 + 8 + len(body) + 16
        head = self.header(46, exchange, number, length)
        head += struct.pack("!BBH", found[0][0], 0, length - 28)
        return head + iv + AESGCM(self.er[:32]).encrypt(self.er[32:] + iv, body, head)

    def open(self, message):
        iv, data = message[32:40], message[40:]
        body = AESGCM(self.ei[:32]).decrypt(self.ei[32:] + iv, data, message[:32])
        return payloads(message[28], body)

    def hello(self, message):
        found = payloads(message[16], message[28:])
        group, _ = struct.unpack("!HH", get(found, 34)[:4])
        if group != 19:
            body = chain([(41, b"\0\0" + struct.pack("!HH", 17, 19))])
            zero = message[:8] + b"\0" * 8
            return zero + struct.pack("!BBBBII", 41, 32, 34, 32, 0, 28 + len(body)) + body
        self.extended = (43, VENDOR_CODES) in found
        mine, nonce, own = Exchange(get(found, 34)[4:]), get(found, 40), os.urandom(24)
        picked = b"\3\0\0\x0c\1\0\0\x14\x80\x0e\1\0" + b"\3\0\0\x08\2\0\0\5" + b"\0\0\0\x08\4\0\0\x13"
        picked = struct.pack("!BBHBBBB", 0, 0, 8 + len(picked), 1, 1, 0, 3) + picked
        body = chain([(33, picked), (34, b"\0\x13\0\0" + mine.public), (40, own)])
        self.sent = self.header(33, 34, 0, 28 + len(body)) + body
        seed, last, keys = prf(nonce + own, mine.secret), b"", b""
        for number in range(1, 8):
            last = prf(seed, last, nonce, own, self.spis, bytes([number]))
            keys += last
        self.d, self.ei, self.er = keys[:32], keys[32:68], keys[68:104]
        self.pi, self.pr = keys[104:136], keys[136:168]
        self.got, self.nonces = message, (nonce, own)
        return self.sent

    def proof(self, secret, message, nonce, key, identity):
        return prf(prf(secret, b"Key Pad for IKEv2"), message, nonce, prf(key, identity))

    def ask(self, kind, data, number=None):
        self.id = int.from_bytes(os.urandom(1)) if number is None else number
        return (48, struct.pack("!BBHB", 1, self.id, 5 + len(data), kind) + data)

    def sign_in(self, message):
        """Returns the next EAP message, or nothing when it is over."""
        code, number, _, kind = struct.unpack("!BBHB", message[:5])
        data = message[5:]
        assert code == 2
        if self.stage == "identity" and kind == 1:
            self.name, self.challenge, self.stage = data, os.urandom(16), "password"
            if data == JOINED:
                self.password = PASSWORD + CODE.decode()
            else:
                self.password = PASSWORD if data == USER else token(data)
            body = b"\x10" + self.challenge + b"gate"
            return self.ask(26, struct.pack("!BBH", 1, 9, 4 + len(body)) + body)
        if self.stage == "password" and kind == 26:
            answer, proof, self.shared = mschap(self.name, self.password, self.challenge, data[5:21])
            if answer != data[29:53]:
                return (48, struct.pack("!BBH", 4, number, 4))
            self.stage = "right"
            text = b"S=" + proof.hex().upper().encode() + b" M=ok"
            return self.ask(26, struct.pack("!BBH", 3, 9, 4 + len(text)) + text)
        if self.stage == "right" and data == b"\3":
            if self.name == JOINED:
                self.stage = "over"
                return (48, struct.pack("!BBH", 3, number, 4))
            if not self.extended:
                return (48, struct.pack("!BBH", 4, number, 4))
            self.stage = "again" if self.name == USER else "over"
            if self.stage == "over":
                return (48, struct.pack("!BBH", 3, number, 4))
            self.shared = None
            return (48, struct.pack("!BBHB", 3, number, 5, 6))
        if self.stage == "again" and kind == 26 and data == b"\3":
            self.stage = "name"
            return self.ask(1, b"")
        if self.stage == "name" and kind == 1:
            self.stage = "code"
            return self.ask(6, b"Enter token code")
        if self.stage == "code" and kind == 6:
            self.stage = "over"
            return (48, struct.pack("!BBH", 3 if data == CODE else 4, number, 4))
        raise AssertionError((self.stage, kind, data))

    def take(self, message):
        exchange, number = message[18], struct.unpack("!I", message[20:24])[0]
        if exchange == 34:
            return [self.hello(message)]
        if number in self.answers:
            return [self.answers[number]]
        found = self.open(message)
        own = b"\1\0\0\0" + socket.inet_aton(ADDRESS)
        if exchange != 35:
            answer = [(41, b"\0\0\x40\0")] if exchange == 36 else []
            self.answers[number] = self.seal(exchange, number, answer or [(43, b"bye")])
        elif number == 1:
            self.identity = get(found, 35)
            self.offer = get(found, 33)
            proof = self.proof(KEY, self.sent, self.nonces[0], self.pr, own)
            answer = [(36, own), (39, b"\2\0\0\0" + proof), self.ask(1, b"")]
            self.answers[number] = self.seal(35, number, answer)
        elif found[0][0] == 48:
            self.answers[number] = self.seal(35, number, [self.sign_in(found[0][1])])
        else:
            assert self.stage == "over"
            proof = self.proof(self.shared or self.pi, self.got, self.nonces[1], self.pi, self.identity)
            assert get(found, 39)[4:] == proof
            proof = self.proof(self.shared or self.pr, self.sent, self.nonces[0], self.pr, own)
            address = b"\2\0\0\0" + b"\0\1\0\4" + socket.inet_aton("10.97.0.9")
            picked = b"\3\0\0\x0c\1\0\0\x14\x80\x0e\1\0" + b"\0\0\0\x08\5\0\0\0"
            picked = struct.pack("!BBHBBBB", 0, 0, 12 + len(picked), 1, 3, 4, 2) + b"\1\2\3\4" + picked
            ends = b"\1\0\0\0\7\0\0\x10\0\0\xff\xff"
            to = ends + socket.inet_aton("10.10.0.0") + socket.inet_aton("10.10.0.255")
            own = ends + socket.inet_aton("10.97.0.9") * 2
            answer = [(39, b"\2\0\0\0" + proof), (47, address), (33, picked), (44, own), (45, to)]
            self.answers[number] = self.seal(35, number, answer)
        return [self.answers[number]]


def token(number):
    with open("sso-tokens") as file:
        return dict(line.split() for line in file)[number.decode()]


sockets = []
for port in (500, 4500):
    one = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    one.bind((ADDRESS, port))
    sockets.append(one)
peers, done = {}, {}
while True:
    for one in select.select(sockets, [], [])[0]:
        message, peer = one.recvfrom(65536)
        mark = b"\0" * 4 if one is sockets[1] else b""
        if not message.startswith(mark) or len(message) < 28:
            continue
        message = message[len(mark) :]
        if message not in done:
            spi = message[:8]
            kind = V1 if message[17] == 16 else V2
            try:
                done[message] = peers.setdefault(spi, kind(spi)).take(message)
            except Exception as error:
                print("dropped", repr(error), flush=True)
                continue
        for answer in done[message]:
            if answer:
                one.sendto(mark + answer, peer)
