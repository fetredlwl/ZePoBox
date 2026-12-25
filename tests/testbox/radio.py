"""Testradio der digitalen Testbox: ein Ton mit 440 Hz, erfunden und endlos.

radio.py ton                    20 Sekunden Ton als rohe 16-Bit-Zahlen (mono, 44100 Hz) ausgeben
radio.py senden DATEI.mp3 PORT  die Datei endlos senden, etwa so schnell wie sie spielt
"""

import http.server
import math
import struct
import sys
import time

if sys.argv[1] == "ton":
    for i in range(0, 44100 * 20, 4410):
        sys.stdout.buffer.write(b"".join(struct.pack("<h", int(16000 * math.sin(2 * math.pi * 440 * n / 44100))) for n in range(i, i + 4410)))
    sys.exit()

DATEN = open(sys.argv[2], "rb").read()
STUECK = 4000  # 128 kbit/s: eine Viertelsekunde


class Sender(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        if self.path != "/radio.mp3":
            self.end_headers()
            return
        self.send_header("Content-Type", "audio/mpeg")
        self.send_header("icy-name", "Testradio")
        self.end_headers()
        beginn, stelle = time.monotonic(), 0
        try:
            while True:
                self.wfile.write(DATEN[stelle % len(DATEN) :][:STUECK])
                stelle += STUECK
                # (zwei Sekunden Vorsprung, wie echte Sender)
                time.sleep(max(0, stelle / 16000 - 2 - (time.monotonic() - beginn)))
        except OSError:
            pass

    def log_message(self, *_):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[3])), Sender).serve_forever()
