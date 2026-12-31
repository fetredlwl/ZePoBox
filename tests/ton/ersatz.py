#!/usr/bin/env python3
"""Ersatz für Soloist mit wirklichem Ton: nimmt dieselben Befehle über WebSocket an und spielt je Lied einen eigenen Ton.

Erfunden ist alles daran. Was er vom echten übernimmt: Er stellt die Lautstärke an seinem Stream bei PipeWire (Rückmeldung
28.12.2026: Der Regler in der Spotify-App brachte auch die Podcasts zurück). Angenommen, nicht belegt: Jedes Lied bekommt einen
neuen Stream, einen Augenblick nach der Meldung „neues Lied“, und ein neuer Stream beginnt so laut, wie PipeWire ihn anlegt.

Dateien im Datenordner: „haengt“: Er überhört skip_next. „taub“: Er überhört set_volume über 0. „schweigt“: Er beantwortet get_state
nicht, die Box weiß also nicht, ob er mischt. „trennt“: Nach dem nächsten Start einer Liste reißt die Verbindung ab.
„handy“: Ein anderes Gerät übernimmt gleich nach dem Start der Liste.

Lange Listen: Eine Adresse, die auf „Lang“ und eine Zahl endet, hat so viele Lieder. Wie der echte nennt er davon höchstens 20
vorige (Rückmeldung 30.12.2026: Die Box blieb deshalb bei „Lied 21“; angenommen, nicht belegt) und 80 kommende, ungefragt je 10.
Ohne ZEPOBOX_TON_TOENE spielt er still; die Datei „laut“ sagt dann, ob er zu hören wäre (src/sim.rs).
"""

import base64
import ctypes
import hashlib
import json
import os
import queue
import random
import re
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
toene = os.environ.get("ZEPOBOX_TON_TOENE")
VORIGE, KOMMENDE, UNGEFRAGT = 20, 80, 10
NAME = "spotify-ersatz"
sperre = threading.RLock()
z = {"bei": 0, "spielt": False, "laut": int(arg["--initial-volume"]), "uri": None, "seit": 0.0, "stelle": 0, "stream": None, "nr": 0, "folge": list(range(LIEDER)), "mischt": False}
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


def lied(platz):
    n = z["folge"][platz]
    if len(z["folge"]) == LIEDER:
        name, mehr = f"Lied {n}", {}
    else:
        name, mehr = f"Stück {n + 1}", {"uri": f"spotify:track:erfunden{n + 1}"}
    return {"source": "context", "item": {**mehr, "decorations": {"identity": {"name": name}, "playback": {"duration_ms": 300_000}}}}


def schlange(vorige, kommende):
    bei, alle = z["bei"], len(z["folge"])
    senden({"type": "queue_changed", "previous": [lied(n) for n in range(bei - 1, max(-1, bei - 1 - vorige), -1)],
            "upcoming": [lied(n) for n in range(bei + 1, min(alle, bei + 1 + kommende))]})


def laden(uri):
    """So viele Lieder hat die Liste; bei „Zufall“ gleich gemischt"""
    lang = re.search(r"Lang(\d+)$", uri)
    z["uri"], z["folge"] = uri, list(range(int(lang[1]) if lang else LIEDER))
    if z["mischt"]:
        random.shuffle(z["folge"])


def mischen(an):
    """Das laufende Lied spielt weiter. Danach kommt der Rest gemischt, oder es geht in der Reihenfolge der Liste weiter"""
    if an == z["mischt"]:
        return
    z["mischt"], jetzt = an, z["folge"][z["bei"]]
    rest = [n for n in range(len(z["folge"])) if n != jetzt]
    if an:
        random.shuffle(rest)
        z["folge"], z["bei"] = [jetzt] + rest, 0
    else:
        z["folge"], z["bei"] = sorted(rest + [jetzt]), jetzt
    if z["uri"]:
        schlange(UNGEFRAGT, UNGEFRAGT)


def stelle():
    return z["stelle"] + (int((time.time() - z["seit"]) * 1000) if z["spielt"] else 0)


def stand():
    ms = stelle()
    senden({"type": "playback_state", "status": "playing" if z["spielt"] else "paused", "volume": z["laut"], "options": {"shuffle": z["mischt"]},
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
    if toene is None:
        return
    faellig.put((time.time() + 0.4, z["nr"], os.path.join(toene, f"lied{z['bei']}.wav")))


def spieler():
    """Ein einziger Faden für alle Streams: prctl beendet sie, wenn der Faden endet, der sie gestartet hat"""
    while True:
        wann, nr, datei = faellig.get()
        time.sleep(max(0.0, wann - time.time()))
        with sperre:
            if nr == z["nr"] and z["spielt"]:
                z["stream"] = subprocess.Popen(["pw-play", "--media-role", "Music", "-P", '{ node.name = "%s" }' % NAME, datei], preexec_fn=mit_mir_enden)


def stelle_melden():
    """Lange Listen: Am PC zählt die Box die Stelle nicht selbst weiter (src/app.rs, position_now)"""
    while True:
        time.sleep(1)
        with sperre:
            if verbindung and z["spielt"] and len(z["folge"]) != LIEDER:
                senden({"type": "position_sync", "position": {"position_ms": stelle(), "timestamp_ms": int(time.time() * 1000), "speed": 1.0}})


def waere_laut():
    datei = os.path.join(ordner, "laut")
    if z["spielt"] and z["laut"] > 0:
        open(datei, "w").close()
    elif os.path.exists(datei):
        os.remove(datei)


def am_stream():
    """Die Lautstärke am eigenen Stream stellen (gibt es gerade keinen, geht es ins Leere)"""
    if not z["stream"]:
        return
    for o in json.loads(subprocess.run(["pw-dump"], capture_output=True).stdout or b"[]"):
        if ((o.get("info") or {}).get("props") or {}).get("node.name") == NAME:
            subprocess.run(["wpctl", "set-volume", str(o["id"]), str(z["laut"] / 100)])


def neues_lied(n):
    z["bei"], z["seit"], z["stelle"] = n, time.time(), 0
    senden({"type": "track_changed", "item": lied(n)["item"]})
    if len(z["folge"]) != LIEDER:
        # (ein weiter Sprung braucht auch hier seine Zeit)
        time.sleep(0.05)
        schlange(UNGEFRAGT, UNGEFRAGT)
    if z["spielt"]:
        erklingen()


def befehl(v):
    was = v.get("command")
    if was == "play" and "uri" in v:
        laden(v["uri"])
        z["spielt"] = True
        neues_lied(0)
        stand()
        if einmal("trennt"):
            raise EOFError
        if einmal("handy"):
            z["spielt"] = False
            verstummen()
            senden({"type": "device_changed", "is_active": False})
    elif was in ("play", "pause"):
        z["stelle"], z["seit"] = stelle(), time.time()
        z["spielt"] = was == "play"
        erklingen() if z["spielt"] else verstummen()
        senden({"type": "playback_changed", "status": "playing" if z["spielt"] else "paused"})
        if len(z["folge"]) != LIEDER:
            stand()
    elif was == "skip_next" and z["bei"] + 1 < len(z["folge"]) and not gibt("haengt"):
        neues_lied(z["bei"] + 1)
    elif was == "skip_prev" and z["bei"] > 0:
        neues_lied(z["bei"] - 1)
    elif was == "seek":
        z["stelle"], z["seit"] = v["position_ms"], time.time()
        if len(z["folge"]) != LIEDER:
            stand()
    elif was == "set_shuffle":
        mischen(v["enabled"])
    elif was == "set_volume" and not (v["volume"] > 0 and gibt("taub")):
        z["laut"] = v["volume"]
        am_stream()
        senden({"type": "volume_changed", "volume": z["laut"]})
    elif was == "get_state" and not gibt("schweigt"):
        stand()
    elif was == "get_queue":
        schlange(VORIGE, KOMMENDE)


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
                if toene is None:
                    waere_laut()


def mit_der_box_enden(box):
    """Am PC räumt sonst niemand auf (die Tonszenen beenden ihn selbst und brauchen ihn dafür noch)"""
    while os.getppid() == box:
        time.sleep(1)
    os._exit(0)


if toene is None:
    threading.Thread(target=mit_der_box_enden, args=(os.getppid(),), daemon=True).start()
threading.Thread(target=spieler, daemon=True).start()
threading.Thread(target=stelle_melden, daemon=True).start()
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
