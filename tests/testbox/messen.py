"""Ist in der Aufnahme (WAV, 16 Bit) der Testton mit 440 Hz zu hören? Ausgabe: „ton …“, „still …“ oder „anderes …“.

Eine leere oder zu kurze Aufnahme ist nicht „still“: Dann hat die Messung nicht geklappt.
"""

import array
import math
import os
import sys

RATE = 48000
datei = sys.argv[1]
roh = open(datei, "rb").read() if os.path.exists(datei) else b""
# (der Kopf stimmt nicht, wenn die Aufnahme abgebrochen wird: die Zahlen beginnen nach „data“ und der Länge)
stelle = roh.find(b"data")
roh = roh[stelle + 8 :] if stelle >= 0 else b""
links = array.array("h", roh[: len(roh) // 4 * 4])[::2]
if len(links) < RATE:
    print(f"anderes (nichts gemessen, nur {len(links)} Werte)")
    sys.exit()
laut = math.sqrt(sum(x * x for x in links) / len(links))
if laut < 5:
    print(f"still (Pegel {laut:.1f})")
    sys.exit()
# Anteil des Tons an allem, was ankommt (Goertzel, über die letzte Sekunde)
teil = links[-RATE:]
k = 2 * math.cos(2 * math.pi * 440 / RATE)
a = b = 0.0
for x in teil:
    a, b = x + k * a - b, a
anteil = 2 * (a * a + b * b - k * a * b) / (len(teil) * max(1, sum(x * x for x in teil)))
print(f"{'ton' if anteil > 0.5 else 'anderes'} (Pegel {laut:.0f}, 440 Hz: {anteil * 100:.0f} %)")
