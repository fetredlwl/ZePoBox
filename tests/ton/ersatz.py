#!/usr/bin/env python3
"""Ersatz für Soloist mit wirklichem Ton: nimmt dieselben Befehle über WebSocket an und spielt je Lied einen eigenen Ton.

Erfunden ist alles daran. Was er vom echten übernimmt: Er stellt die Lautstärke an seinem Stream bei PipeWire (Rückmeldung
28.12.2026: Der Regler in der Spotify-App brachte auch die Podcasts zurück). Angenommen, nicht belegt: Jedes Lied bekommt einen
neuen Stream, einen Augenblick nach der Meldung „neues Lied“, und ein neuer Stream beginnt so laut, wie PipeWire ihn anlegt.

Dateien im Datenordner: „haengt“: Er überhört skip_next. „taub“: Er überhört set_volume über 0. „schweigt“: Er beantwortet get_state
nicht, die Box weiß also nicht, ob er mischt. „trennt“: Nach dem nächsten Start einer Liste reißt die Verbindung ab.
„handy“: Ein anderes Gerät übernimmt gleich nach dem Start der Liste.
"""

import base64
import ctypes
import hashlib
import json
import os
import queue
import signal
import socket
import struct
import subprocess
import sys
import threading
import time

LIEDER = 12
arg = dict(zip(sys.argv[1::2], sys.argv[2::2]))
ordner = arg["--data-dir"]
toene = os.environ["ZEPOBOX_TON_TOENE"]
NAME = "spotify-ersatz"
sperre = threading.RLock()
z = {"bei": 0, "spielt": False, "laut": int(arg["--initial-volume"]), "uri": None, "seit": 0.0, "stream": None, "nr": 0}
verbindung = None
faellig = queue.Queue()


def mit_mir_enden():
    """Der Ton kommt beim echten Soloist aus demselben Programm: Stirbt es, ist er weg (prctl, PR_SET_PDEATHSIG)"""
    ctypes.CDLL(None).prctl(1, signal.SIGKILL)


def gibt(datei):
    return os.path.exists(os.path.join(ordner, datei))


def einmal(datei):
    try:
        os.remove(os.path.join(ordner, datei))
        return True
    except FileNotFoundError:
        return False


def senden(v):
    daten = json.dumps(v).encode()
    kopf = b"\x81" + (bytes([len(daten)]) if len(daten) < 126 else b"\x7e" + struct.pack(">H", len(daten)))
    with sperre:
        try:
            verbindung.sendall(kopf + daten)
        except OSError:
            pass


def lied(n):
    return {"source": "context", "item": {"decorations": {"identity": {"name": f"Lied {n}"}, "playback": {"duration_ms": 300_000}}}}


def stand():
    ms = int((time.time() - z["seit"]) * 1000) if z["spielt"] else 0
    senden({"type": "playback_state", "status": "playing" if z["spielt"] else "paused", "volume": z["laut"], "options": {"shuffle": False},
            "item": lied(z["bei"])["item"] if z["uri"] else None, "position": {"position_ms": ms, "timestamp_ms": int(time.time() * 1000), "speed": float(z["spielt"])}})


def verstummen():
    z["nr"] += 1
    if z["stream"]:
        z["stream"].kill()
        z["stream"].wait()
        z["stream"] = None


def erklingen():
    """Der neue Stream kommt etwas später als die Meldung"""
    verstummen()
    faellig.put((time.time() + 0.4, z["nr"], os.path.join(toene, f"lied{z['bei']}.wav")))


def spieler():
    """Ein einziger Faden für alle Streams: prctl beendet sie, wenn der Faden endet, der sie gestartet hat"""
    while True:
        wann, nr, datei = faellig.get()
        time.sleep(max(0.0, wann - time.time()))
        with sperre:
            if nr == z["nr"] and z["spielt"]:
                z["stream"] = subprocess.Popen(["pw-play", "--media-role", "Music", "-P", '{ node.name = "%s" }' % NAME, datei], preexec_fn=mit_mir_enden)


def am_stream():
    """Die Lautstärke am eigenen Stream stellen (gibt es gerade keinen, geht es ins Leere)"""
    if not z["stream"]:
        return
    for o in json.loads(subprocess.run(["pw-dump"], capture_output=True).stdout or b"[]"):
        if ((o.get("info") or {}).get("props") or {}).get("node.name") == NAME:
            subprocess.run(["wpctl", "set-volume", str(o["id"]), str(z["laut"] / 100)])


def neues_lied(n):
    z["bei"], z["seit"] = n, time.time()
    senden({"type": "track_changed", "item": lied(n)["item"]})
    if z["spielt"]:
        erklingen()


def befehl(v):
    was = v.get("command")
    if was == "play" and "uri" in v:
        z["uri"], z["spielt"] = v["uri"], True
        neues_lied(0)
        stand()
        if einmal("trennt"):
            raise EOFError
        if einmal("handy"):
            z["spielt"] = False
            verstummen()
            senden({"type": "device_changed", "is_active": False})
    elif was in ("play", "pause"):
        z["spielt"] = was == "play"
        erklingen() if z["spielt"] else verstummen()
        senden({"type": "playback_changed", "status": "playing" if z["spielt"] else "paused"})
    elif was == "skip_next" and z["bei"] + 1 < LIEDER and not gibt("haengt"):
        neues_lied(z["bei"] + 1)
    elif was == "skip_prev" and z["bei"] > 0:
        neues_lied(z["bei"] - 1)
    elif was == "set_volume" and not (v["volume"] > 0 and gibt("taub")):
        z["laut"] = v["volume"]
        am_stream()
        senden({"type": "volume_changed", "volume": z["laut"]})
    elif was == "get_state" and not gibt("schweigt"):
        stand()
    elif was == "get_queue":
        senden({"type": "queue_changed", "previous": [lied(n) for n in range(z["bei"] - 1, -1, -1)], "upcoming": [lied(n) for n in range(z["bei"] + 1, LIEDER)]})


def genau(s, n):
    b = b""
    while len(b) < n:
        teil = s.recv(n - len(b))
        if not teil:
            raise EOFError
        b += teil
    return b


def sitzung(s):
    global verbindung
    kopf = b""
    while b"\r\n\r\n" not in kopf:
        kopf += genau(s, 1)
    schluessel = next(l.split(b":", 1)[1].strip() for l in kopf.split(b"\r\n") if l.lower().startswith(b"sec-websocket-key"))
    antwort = base64.b64encode(hashlib.sha1(schluessel + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11").digest())
    s.sendall(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: " + antwort + b"\r\n\r\n")
    verbindung = s
    senden({"type": "auth_state", "logged_in": True, "is_active": False, "device_name": "Test"})
    while True:
        art, laenge = genau(s, 2)
        laenge &= 127
        if laenge == 126:
            laenge = struct.unpack(">H", genau(s, 2))[0]
        maske = genau(s, 4)
        daten = bytes(b ^ maske[i % 4] for i, b in enumerate(genau(s, laenge)))
        if art & 15 == 8:
            return
        if art & 15 == 9:
            with sperre:
                s.sendall(bytes([0x8A, len(daten)]) + daten)
        elif art & 15 == 1:
            with sperre:
                befehl(json.loads(daten))


threading.Thread(target=spieler, daemon=True).start()
horcher = socket.create_server(("127.0.0.1", 0))
for name, inhalt in (("ws.addr", "127.0.0.1"), ("ws.port", str(horcher.getsockname()[1]))):
    with open(os.path.join(ordner, name), "w", encoding="ascii") as f:
        f.write(inhalt)
while True:
    s, _ = horcher.accept()
    try:
        sitzung(s)
    except (EOFError, OSError):
        pass
    s.close()
