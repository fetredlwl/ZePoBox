"""Ersatz für GitHub in der digitalen Testbox: liefert für jede Adresse dasselbe Paket, über https.

github.py PAKET ZERTIFIKAT SCHLUESSEL PORT
"""

import http.server
import ssl
import sys

PAKET = open(sys.argv[1], "rb").read()


class Ablage(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Length", str(len(PAKET)))
        self.end_headers()
        self.wfile.write(PAKET)


server = http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[4])), Ablage)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(sys.argv[2], sys.argv[3])
server.socket = ctx.wrap_socket(server.socket, server_side=True)
server.serve_forever()
