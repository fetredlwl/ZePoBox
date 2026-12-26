"""Erfundene Daten einer Familie für die digitale Testbox.

daten.py anlegen ORDNER RADIO_PORT ANMELDUNG    in den Datenordner der Box schreiben
daten.py gross ORDNER RADIO_PORT                 150 Einträge mit Bildern dazu, nur für den Vergleich des Arbeitsspeichers
daten.py spotify ORDNER ZWISCHENSPEICHER            was sich die neue Version von Spotify merkt, erfunden
daten.py spotify-da neu|alt|wieder ORDNER SUCHE SPOTIFY    Hat die laufende Version es gelesen? (Antworten von /api/suche und /api/spotify)
daten.py vergleichen VORHER NACHHER [geaendert]   Ist alles noch da? (Neues darf dazukommen, nichts darf fehlen oder anders sein)
                                      geaendert: mit dem, was die Eltern und das Kind in der neuen Version getan haben
"""

import hashlib
import json
import os
import struct
import sys
import time
import zlib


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


def bild(nr, seite=300):
    """Ein buntes PNG, jedes anders (so groß wie die Bilder, die sich die Box merkt)"""
    zeilen = b"".join(b"\0" + bytes(w for x in range(seite) for w in ((x * nr) % 256, (y + nr * 7) % 256, (x ^ y) % 256)) for y in range(seite))
    stueck = lambda art, d: struct.pack(">I", len(d)) + art + d + struct.pack(">I", zlib.crc32(art + d))
    return b"\x89PNG\r\n\x1a\n" + stueck(b"IHDR", struct.pack(">IIBBBBB", seite, seite, 8, 2, 0, 0, 0)) + stueck(b"IDAT", zlib.compress(zeilen, 6)) + stueck(b"IEND", b"")


def gross(ordner, port):
    os.makedirs(os.path.join(ordner, "cover"), exist_ok=True)
    medien = lesen(ordner, "media.json")
    for i in range(1, 151):
        with open(os.path.join(ordner, "cover", f"{i:016x}.png"), "wb") as f:
            f.write(bild(i))
        quelle = {"kind": "radio", "stream": f"http://127.0.0.1:{port}/radio.mp3?{i}"} if i % 10 == 0 else {"kind": "podcast", "feed": f"http://127.0.0.1:{port}/feed.xml?{i}"} if i % 10 == 5 else {"kind": "spotify", "uri": f"spotify:album:{i:022d}"}
        medien["items"].append({"id": f"gross{i}", "artist": f"Erfundene Gruppe {i % 25}", "title": f"Folge {i}", "category": ("audiobook", "music", "other")[i % 3], "cover": f"eigen:{i:016x}.png", "source": quelle})
    with open(os.path.join(ordner, "media.json"), "w", encoding="utf-8") as f:
        json.dump(medien, f, ensure_ascii=False)


# Was die Box sich von Spotify merkt, wie die neue Version es schreibt. Ohne Schlüssel fragt die Testbox dort nie an, deshalb erfunden
KUENSTLER, ALBUM, LISTE = "0000000000000000000001", "0000000000000000000002", "0000000000000000000003"


def spotify_schreiben(ordner, zwischen):
    jetzt = int(time.time())
    alles, suche = jetzt + 6 * 3600, jetzt + 24 * 3600
    davor = [{"was": "kuenstler_alben", "von": "wunsch", "n": 40}]
    genau = {"grund": "kontingent", "was": "kuenstler_alben", "von": "wunsch", "seite": 40, "in_30_s": 38, "in_5_min": 40, "in_60_min": 40, "in_24_h": 40, "kuenstler_60_min": 1}
    pause = {"davor": davor, "sekunden": 3600, "genau": genau, "nur": None, "abgewiesen": 3, "gemeldet": True}
    alben = [{"id": ALBUM, "name": "Erfundenes Album", "cover": "", "release": "2026-12-01", "tracks": 12}, {"id": KUENSTLER, "name": "Erfundene Single", "cover": "", "release": "2026-11-01", "single": True, "tracks": 1}]
    kuenstler = {"id": "p_1", "art": "artist", "key": KUENSTLER, "name": "Die Erfundenen", "artist": "", "cover": "", "added": jetzt, "albums": alben, "albums_at": jetzt, "singles": True, "mehr": True, "own": False}
    dateien = {
        # (alles ruht noch sechs Stunden, die Suche noch einen Tag)
        os.path.join(ordner, "spotify-sperre.json"): {"until": alles, "bereiche": {"suche": suche, "kuenstler_alben": 0, "playlists": 0, "rest": 0}},
        os.path.join(ordner, "spotify-anfragen.json"): {
            "stunden": [{"ab": jetzt - jetzt % 3600, "zahl": davor}],
            "pausen": [
                {"seit": jetzt - 7200, "bis": jetzt - 3600, **pause, "nur": "kuenstler_alben"},
                {"seit": jetzt - 60, "bis": alles, **pause},
                {"seit": jetzt - 30, "bis": suche, **pause, "nur": "suche"},
            ],
            "einzeln": [[jetzt - 100 - i, "kuenstler_alben", "wunsch", 200, 40 - i, 1] for i in range(39, -1, -1)],
            "starts": [{"um": jetzt - 600, "kuenstler": 5, "offen": 2, "listen": 1}],
            "halb_bis": jetzt + 7 * 86400,
            "geblaettert": [jetzt - i for i in range(20)],
        },
        os.path.join(ordner, "suche-vorrat.json"): [kuenstler, {**kuenstler, "id": "p_2", "key": LISTE, "name": "Die Ungelesenen", "albums_at": 0, "singles": False, "mehr": False, "albums": None}],
        # (eine lange Playlist, von der noch Seiten fehlen)
        os.path.join(zwischen, "titel", f"teil-{LISTE}.json"): {"stand": "erfunden", "eintraege": [{"is_local": False, "item": {"name": f"Lied {n}", "is_playable": True}} for n in range(1, 101)]},
        # (und ein Künstler mit vielen Alben: zwei neu gelesen, eins noch aus dem Anlauf davor)
        os.path.join(zwischen, "kuenstler", f"{KUENSTLER}.teil.json"): {"alben": alben, "vorher": [{**alben[0], "id": LISTE, "name": "Älteres Album"}], "offset": 2, "gesamt": 90, "name": "Die Erfundenen", "begonnen": jetzt - 3600},
    }
    # (None schreibt die Box nicht mit)
    del dateien[os.path.join(ordner, "suche-vorrat.json")][1]["albums"]
    for name, inhalt in dateien.items():
        os.makedirs(os.path.dirname(name), exist_ok=True)
        with open(name, "w", encoding="utf-8") as f:
            json.dump(inhalt, f)


def spotify_da(version, ordner, suche, spotify):
    """Hat die laufende Version alles davon gelesen? Es zählt, was sie selbst antwortet"""
    fehler = []
    suche, spotify = json.loads(suche), json.loads(spotify)
    vorrat = [(p["name"], p["albums"]) for p in suche["pool"]]
    if vorrat != [("Die Erfundenen", 2), ("Die Ungelesenen", None)]:
        fehler.append(f"Vorrat der Suche: {vorrat}")
    pausen = {p["was"]: p["bis"] for p in spotify["pausen"]} if "pausen" in spotify else None
    if version != "alt" and pausen is None:
        fehler.append("Die neue Version kennt keine Pausen je Bereich")
    sperre = lesen(ordner, "spotify-sperre.json")
    # (ältere kennen nur das Ende der ganzen Pause)
    ende = sperre["until"] if pausen is None else sperre["bereiche"]["suche"]
    if spotify["blocked_until"] != ende or ende < time.time() + 3600:
        fehler.append(f"Pause bis {spotify['blocked_until']} statt {ende}")
    anfragen = spotify["anfragen"]
    # (bis dev-0.0.18 stand nur die jüngste Pause da, die neue Datei nennt sie anders)
    if "pause" not in anfragen:
        nur = [p.get("nur") for p in anfragen["pausen"]]
        voll, ohne = ["suche", None, "kuenstler_alben"], [None] * 3
        # (wieder: Dazwischen schrieb die alte Version die Datei, was sie nicht kennt, fehlt dann. Die Pausen selbst bleiben)
        # (alt: ab dev-0.0.20 kennt auch die vorige Version Pausen je Bereich und nennt sie, dann muss alles da sein)
        if nur not in {"neu": [voll], "alt": [ohne if pausen is None else voll], "wieder": [voll, ohne]}[version]:
            fehler.append(f"Pausen: {anfragen['pausen']}")
    if sum(a["n"] for a in anfragen["tag"]) != 40:
        fehler.append(f"Anfragen heute: {anfragen['tag']}")
    fehler += [f"{n}: als unlesbar beiseite gelegt" for n in sorted(os.listdir(ordner)) if n.endswith("-unlesbar.json")]
    if fehler:
        sys.exit("\n".join(fehler))
    print("Vorrat, Pausen und Anfragen gelesen")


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
elif sys.argv[1] == "gross":
    gross(sys.argv[2], sys.argv[3])
elif sys.argv[1] == "spotify":
    spotify_schreiben(sys.argv[2], sys.argv[3])
elif sys.argv[1] == "spotify-da":
    spotify_da(*sys.argv[2:6])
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
