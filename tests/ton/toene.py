#!/usr/bin/env python3
"""Töne schreiben und am Ausgang wiedererkennen.

toene.py schreiben ORDNER     lied0.wav … lied11.wav, podcast.roh und ansage.roh (16 Bit, eine Spur, 48000 Hz)
toene.py hoeren DATEI.wav     Was war zu hören? „podcast:1430 lied3:900“ (Name und Pegel) oder „nichts“. Zählt nur, was mindestens
                              0,6 s klang. „kaputt“: Es wurde nichts aufgenommen, das ist nicht dasselbe wie Stille
"""

import array
import math
import os
import sys
import wave

RATE = 48000
TON = {"podcast": 440, "ansage": 1000, **{f"lied{n}": 2000 + 200 * n for n in range(12)}}


def werte(hz, sekunden):
    # (jeder Ton geht in einer Sekunde genau auf)
    eine = array.array("h", (int(16000 * math.sin(2 * math.pi * hz * i / RATE)) for i in range(RATE)))
    return eine.tobytes() * sekunden


def schreiben(ordner):
    for name, hz in TON.items():
        if name.startswith("lied"):
            with wave.open(os.path.join(ordner, f"{name}.wav"), "wb") as w:
                w.setnchannels(1)
                w.setsampwidth(2)
                w.setframerate(RATE)
                w.writeframes(werte(hz, 120))
        else:
            with open(os.path.join(ordner, f"{name}.roh"), "wb") as f:
                f.write(werte(hz, 20 if name == "podcast" else 5))


def hoeren(datei):
    roh = open(datei, "rb").read() if os.path.exists(datei) else b""
    stelle = roh.find(b"data")
    roh = roh[stelle + 8 :] if stelle >= 0 else b""
    links = array.array("h", roh[: len(roh) // 4 * 4])[::2]
    if len(links) < RATE:
        return "kaputt"
    block, gehoert = RATE // 5, {}
    for ab in range(0, len(links) - block, block):
        teil = links[ab : ab + block]
        alles = sum(x * x for x in teil)
        if math.sqrt(alles / block) < 3:
            continue
        for name, hz in TON.items():
            k, a, b = 2 * math.cos(2 * math.pi * hz / RATE), 0.0, 0.0
            for x in teil:
                a, b = x + k * a - b, a
            energie = 2 * (a * a + b * b - k * a * b) / block
            if energie > 0.3 * alles:
                gehoert.setdefault(name, []).append(math.sqrt(energie / block))
    return " ".join(f"{n}:{max(p):.0f}" for n, p in gehoert.items() if len(p) >= 3) or "nichts"


if sys.argv[1] == "schreiben":
    schreiben(sys.argv[2])
else:
    print(hoeren(sys.argv[2]))
