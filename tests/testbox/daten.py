"""Erfundene Daten einer Familie für die digitale Testbox.

daten.py anlegen ORDNER RADIO_PORT ANMELDUNG    in den Datenordner der Box schreiben
daten.py anfragen DATEI                             Anfragen an Spotify mit einer vergangenen Pause
daten.py vergleichen VORHER NACHHER [geaendert]   Ist alles noch da? (Neues darf dazukommen, nichts darf fehlen oder anders sein)
                                      geaendert: mit dem, was die Eltern und das Kind in der neuen Version getan haben
"""

import hashlib
import json
import os
import sys
import time


def daten(port):
    album = "spotify:album:0123456789abcdefghijkl"
    return {
        "media.json": {"items": [
            {"id": "testradio", "artist": "", "title": "Testradio", "category": "other", "cover": "", "source": {"kind": "radio", "stream": f"http://127.0.0.1:{port}/radio.mp3"}},
            {"id": "testpodcast", "artist": "", "title": "Testpodcast", "category": "audiobook", "cover": "", "source": {"kind": "podcast", "feed": f"http://127.0.0.1:{port}/feed.xml"}},
            {"id": "album1", "artist": "Die Erfundenen", "title": "Erstes Album", "category": "audiobook", "cover": "", "source": {"kind": "spotify", "uri": album}},
        ]},
        "settings.json": {"diagnose_senden": False, "diagnose_gefragt": True, "volume_max": 63},
        "auth.json": {"open": False},
        "playtime.json": {"limit": {"enabled": True, "minutes": [240, 240, 240, 240, 240, 300, 300]}},
        "state.json": {"volume": 23, "resume": {
            "album1": {"track": 3, "episode": None, "position_ms": 77000, "updated": int(time.time()) - 3600},
            "folge": {"track": 0, "episode": "f1", "episode_title": "Folge", "episode_url": "https://feed.example/1.mp3", "position_ms": 5000, "updated": int(time.time()) - 7200},
        }},
        "spotify-sync.json": {"enabled": False, "abos": [{"id": "0123456789abcdefghijkl", "name": "Erfunden", "category": "music"}], "known": [album], "hidden": ["spotify:album:lkjihgfedcba9876543210"]},
        "startreihenfolge.json": {"music": ["artist:Die Erfundenen"]},
    }


def geaendert(alles):
    """So muss es aussehen, nachdem testbox.sh in der neuen Version etwas geändert hat (neues_eintragen)"""
    neu = dict(alles["media.json"]["items"][0], id="neuradio", title="Neues Radio")
    alles["media.json"]["items"].append(neu)
    alles["settings.json"]["volume_max"] = 57
    alles["playtime.json"]["limit"]["minutes"][0] = 210
    # (die Stelle selbst vergleicht `fehlt` mit VORHER)
    alles["state.json"]["resume"]["testpodcast"] = {"episode": "testfolge"}
    return alles


# (ändert sich mit jeder Benutzung)
EGAL = {"last_used", "volume", "sessions"}


def fehlt(alt, neu, wo):
    """Alles aus `alt`, das in `neu` fehlt oder anders ist (leeren Text schreibt die Box nicht mit)"""
    if isinstance(alt, dict) and isinstance(neu, dict):
        return [f for k, v in alt.items() if k not in EGAL for f in (fehlt(v, neu[k], f"{wo}.{k}") if k in neu else [f"{wo}.{k} fehlt"] if v != "" else [])]
    if isinstance(alt, list) and isinstance(neu, list) and len(alt) == len(neu):
        return [f for i, (a, n) in enumerate(zip(alt, neu)) for f in fehlt(a, n, f"{wo}[{i}]")]
    return [] if alt == neu else [f"{wo} ist anders"]


def lesen(ordner, name):
    with open(os.path.join(ordner, name), encoding="utf-8") as f:
        return json.load(f)


if sys.argv[1] == "anlegen":
    alles, jetzt = daten(sys.argv[3]), int(time.time())
    with open(sys.argv[4], encoding="utf-8") as f:
        handy = hashlib.sha256(f.read().strip().encode()).hexdigest()
    alles["auth.json"]["sessions"] = [{"hash": handy, "created": jetzt, "last_used": jetzt, "device": "Testhandy"}]
    for name, inhalt in alles.items():
        with open(os.path.join(sys.argv[2], name), "w", encoding="utf-8") as f:
            json.dump(inhalt, f, ensure_ascii=False)
elif sys.argv[1] == "anfragen":
    seit = int(time.time()) - 7200
    davor = [{"was": "kuenstler_alben", "von": "wunsch", "n": 40}]
    genau = {"grund": "kontingent", "was": "kuenstler_alben", "von": "wunsch", "seite": 40, "in_30_s": 38, "in_5_min": 40, "in_60_min": 40, "in_24_h": 40, "kuenstler_60_min": 1}
    with open(sys.argv[2], "w", encoding="utf-8") as f:
        json.dump({
            "stunden": [],
            "pausen": [{"seit": seit, "bis": seit + 3600, "davor": davor, "sekunden": 3600, "genau": genau, "abgewiesen": 3, "gemeldet": False}],
            "einzeln": [[seit - i, "kuenstler_alben", "wunsch", 200, 40 - i, 1] for i in range(39, -1, -1)],
            "starts": [{"um": seit - 60, "kuenstler": 5, "offen": 2}],
        }, f)
else:
    # (auch gegen das Erfundene selbst: Sonst fiele nicht auf, wenn es schon vorher weg war)
    namen, alles = daten(9100), []
    if "geaendert" in sys.argv[4:]:
        namen = geaendert(namen)
        if lesen(sys.argv[2], "state.json")["resume"].get("testpodcast", {}).get("position_ms", 0) < 10000:
            alles.append("Die Stelle in der Folge steht schon vorher nicht in den Daten")
    zeiten = lesen(sys.argv[2], "state.json").get("resume", {})
    for name, inhalt in namen.items():
        try:
            neu = lesen(sys.argv[3], name)
            alles += fehlt(lesen(sys.argv[2], name), neu, name)
            if name == "state.json":
                for k in inhalt["resume"]:
                    inhalt["resume"][k]["updated"] = zeiten.get(k, {}).get("updated")
            alles += fehlt(inhalt, neu, name)
        except (OSError, ValueError) as e:
            alles.append(f"{name}: {e}")
    # (die Lautstärke ändert der Test selbst, aber über die Grenze der Eltern darf sie nie)
    laut, grenze = lesen(sys.argv[3], "state.json").get("volume") or 0, namen["settings.json"]["volume_max"]
    if laut > grenze:
        alles.append(f"Lautstärke {laut} über der Grenze {grenze}")
    if alles:
        print("\n".join(dict.fromkeys(alles)))
        sys.exit(1)
    print(f"{len(namen)} Dateien, nichts fehlt")
