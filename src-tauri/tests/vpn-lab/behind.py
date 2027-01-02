"""The server behind each simulated gateway: says which office it is, and moves data both ways."""

import hashlib
import socketserver
import sys

OFFICE = sys.argv[2].encode()


class Handler(socketserver.StreamRequestHandler):
    def handle(self):
        order = self.rfile.readline().split()
        if order[0] == b"who":
            self.wfile.write(OFFICE + b"\n")
        elif order[0] == b"down":
            self.wfile.write(b"x" * int(order[1]))
        elif order[0] == b"up":
            digest, left = hashlib.sha256(), int(order[1])
            while left:
                data = self.rfile.read(min(left, 65536))
                digest.update(data)
                left -= len(data)
            self.wfile.write(digest.hexdigest().encode() + b"\n")


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


Server((sys.argv[1], 7000), Handler).serve_forever()
