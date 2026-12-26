"""Testradio der digitalen Testbox: ein Ton mit 440 Hz, erfunden und endlos.

radio.py ton                    20 Sekunden Ton als rohe 16-Bit-Zahlen (mono, 44100 Hz) ausgeben
radio.py senden DATEI.mp3 PORT  die Datei endlos senden, etwa so schnell wie sie spielt; dazu ein Podcast (/feed.xml) mit einer
                                Folge von fünf Minuten. /abreissen trennt alle, /aus und /an: Sender tot und wieder da
"""

import http.server
import json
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
FOLGE = 16000 * 300
FEED = """<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>Testpodcast</title><item><title>Testfolge</title>
<guid>testfolge</guid><pubDate>Mon, 21 Dec 2026 08:00:00 +0000</pubDate><enclosure url="http://127.0.0.1:%s/folge.mp3" length="%d" type="audio/mpeg"/></item></channel></rss>"""
welt = {"runde": 0, "aus": False, "radio": 0, "folge": 0}


class Sender(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.path = self.path.split("?")[0]
        if self.path == "/abreissen":
            welt["runde"] += 1
        elif self.path in ("/aus", "/an"):
            welt["aus"] = self.path == "/aus"
        elif self.path == "/feed.xml":
            return self.antwort((FEED % (sys.argv[3], FOLGE)).encode(), "application/rss+xml")
        elif self.path in ("/radio.mp3", "/folge.mp3"):
            return self.ton(self.path[1:-4])
        self.antwort(json.dumps(welt).encode(), "application/json")

    def antwort(self, inhalt, art):
        self.send_response(200)
        self.send_header("Content-Type", art)
        self.send_header("Content-Length", str(len(inhalt)))
        self.end_headers()
        self.wfile.write(inhalt)

    def ton(self, was):
        welt[was] += 1
        if welt["aus"]:
            return self.send_error(503)
        ab = 0
        if was == "folge":
            bereich = self.headers.get("Range", "")
            ab = min(FOLGE, int(bereich.removeprefix("bytes=").split("-")[0])) if bereich else 0
            self.send_response(206 if bereich else 200)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(FOLGE - ab))
            if bereich:
                self.send_header("Content-Range", f"bytes {ab}-{FOLGE - 1}/{FOLGE}")
        else:
            self.send_response(200)
            self.send_header("icy-name", "Testradio")
        self.send_header("Content-Type", "audio/mpeg")
        self.end_headers()
        runde, beginn, stelle = welt["runde"], time.monotonic(), ab
        try:
            while runde == welt["runde"] and (was == "radio" or stelle < FOLGE):
                self.wfile.write((DATEN[stelle % len(DATEN) :] + DATEN)[:STUECK])
                stelle += STUECK
                # (zwei Sekunden Vorsprung wie echte Sender. Eine Folge ist eine Datei und kommt schneller: Zum Weiterhören liest
                # der Abspieler sie vom Anfang bis zur gemerkten Stelle)
                time.sleep(max(0, (stelle - ab) / 16000 - (2 if was == "radio" else 30) - (time.monotonic() - beginn)))
        except OSError:
            pass
        self.close_connection = True

    def log_message(self, *_):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[3])), Sender).serve_forever()
