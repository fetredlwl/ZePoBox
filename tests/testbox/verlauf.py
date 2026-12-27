"""Wie laut war eine Aufnahme (WAV, 16 Bit, zwei Spuren) Stück für Stück? Ausgabe: „erster Ton nach … s, lautestes Stück …“.

Für den ersten Ton nach dem Einschalten: Ein kurzer lauter Anfang ginge im Durchschnitt unter. Ein Stück ist 50 ms lang.
"""

import array
import math
import os
import sys

STUECK = 48000 // 20
datei = sys.argv[1]
roh = open(datei, "rb").read() if os.path.exists(datei) else b""
stelle = roh.find(b"data")
roh = roh[stelle + 8 :] if stelle >= 0 else b""
links = array.array("h", roh[: len(roh) // 4 * 4])[::2]
pegel = [math.sqrt(sum(x * x for x in links[i : i + STUECK]) / STUECK) for i in range(0, len(links) - STUECK + 1, STUECK)]
da = [i for i, p in enumerate(pegel) if p >= 5]
if len(da) < 20:
    print(f"kein Ton ({len(pegel) / 20:.1f} s aufgenommen)")
    sys.exit()
print(f"erster Ton nach {da[0] / 20:.1f} s, lautestes Stück {max(pegel):.0f}, am Ende {sorted(pegel[-20:])[10]:.0f}")
