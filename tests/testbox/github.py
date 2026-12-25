"""Ersatz für GitHub in der digitalen Testbox: liefert für jede Adresse dasselbe Paket, über https.

github.py PAKET ZERTIFIKAT SCHLUESSEL PORT [VORIGES_PAKET NAME KENNUNG]
Mit einem vorigen Paket liefert er es unter seinem Namen, dazu die Liste aller Versionen wie api.github.com.
"""

import datetime
import http.server
import json
import ssl
import sys

PAKET = open(sys.argv[1], "rb").read()
VORIGES, NAME, KENNUNG = (open(sys.argv[5], "rb").read(), *sys.argv[6:8]) if len(sys.argv) > 5 else (b"", "", "")


def version(name, kennung, stand):
    text = f"Automatisch gebaut aus {kennung}. Stand: {stand}"
    return {"tag_name": name, "prerelease": True, "draft": False, "target_commitish": "main", "body": text, "assets": [{"name": "zepobox-aarch64.tar.gz", "updated_at": stand}]}


JETZT = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
# (NAME lief auf der Box davor. Dazwischen erschien eine, die sie nie hatte: Die darf „Zurück“ nicht anbieten)
LISTE = [
    version("dev", "9999999", JETZT),
    version("dev-9.9.8", "9999999", JETZT),
    version("dev-0.0.98", "9898989", "2026-12-03T08:00:00Z"),
    version(NAME, KENNUNG, "2026-12-02T08:00:00Z"),
    version("dev-0.0.1", "0101010", "2026-12-01T08:00:00Z"),
]


class Ablage(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/repos/"):
            inhalt = json.dumps(LISTE).encode()
        else:
            inhalt = VORIGES if NAME and f"/{NAME}/" in self.path else PAKET
        self.send_response(200)
        self.send_header("Content-Length", str(len(inhalt)))
        self.end_headers()
        self.wfile.write(inhalt)


server = http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[4])), Ablage)
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(sys.argv[2], sys.argv[3])
server.socket = ctx.wrap_socket(server.socket, server_side=True)
server.serve_forever()
