"""Was sagt die eigene Diagnose der Box zu dem, was der Test mit ihr gemacht hat?

diagnose.py ORDNER MERKE [NAME=ANZAHL …]   prüft die Zeilen seit dem vorigen Aufruf (MERKE merkt sich, wie viele das waren)

Ohne Angabe darf nichts davon vorkommen; mit Angabe muss es genau so oft da sein, mit NAME<=ANZAHL höchstens so oft. Nichts verlässt die Testbox.
UI_STEHT (ab 10 Sekunden) zählt, auch wenn das Fenster hier unsichtbar ist. Der kurze UI_HAENGT (ab 3 Sekunden) steht nur in der
Ausgabe: Ein geteilter Rechner darf einmal stocken.
"""

import collections
import json
import os
import sys
import time

# Ereignisse, die für sich schon zählen
EREIGNISSE = {"PANIK", "OOM_KILL", "KERN_STEHT", "UI_STEHT", "LAUTSTAERKE_UNLESBAR"}
ERNST = EREIGNISSE | {"PANIK", "OOM_KILL", "STOPP_UNERWARTET", "START_OHNE_TON", "MPV_ABSTURZ", "UNSAUBER_BEENDET", "UPDATE_FEHLER", "SD_FEHLER", "KERN_HAENGT"}
ordner, merke = sys.argv[1:3]
erwartet = {n: int(z) for n, z in (a.split("=") for a in sys.argv[3:] if "<=" not in a)}
hoechstens = {n: int(z) for n, z in (a.split("<=") for a in sys.argv[3:] if "<=" in a)}


def zeilen():
    # (ein Tag je Datei, tag-0 ist heute: Auch über Mitternacht bleibt die Reihenfolge gleich)
    alle = []
    for n in reversed(range(7)):
        try:
            with open(os.path.join(ordner, f"tag-{n}.jsonl"), encoding="utf-8") as f:
                alle += f.read().split("\n")[:-1]
        except FileNotFoundError:
            pass
    return alle


def gefunden(neu):
    # (PANIK ist Ereignis und Befund zugleich: Es zählt der Befund)
    alle = [json.loads(z) for z in neu]
    b = collections.Counter(z["b"] for z in alle if z["art"] == "befund")
    e = collections.Counter(z["e"] for z in alle if z["art"] == "ereignis" and z["e"] in EREIGNISSE)
    return b | e


try:
    with open(merke, encoding="utf-8") as f:
        ab = int(f.read())
except FileNotFoundError:
    ab = 0
ende = time.time() + (120 if erwartet else 0)
while True:
    alle = zeilen()
    ist = gefunden(alle[ab:])
    ernst = {n: z for n, z in ist.items() if (n in ERNST or n in erwartet) and z > hoechstens.get(n, 0)}
    if ernst == erwartet or time.time() > ende:
        break
    time.sleep(2)
with open(merke, "w", encoding="utf-8") as f:
    f.write(str(len(alle)))
if not alle:
    sys.exit("Die Box hat gar keine Diagnose geschrieben")
if len(alle) <= ab:
    sys.exit("Seit der vorigen Prüfung keine einzige Zeile: So ist nichts geprüft")
for n in hoechstens:
    if 0 < ist[n] <= hoechstens[n]:
        print(f"Bekannt und hier erlaubt: {n} {ist[n]}-mal.", end=" ")
print(f"{len(alle) - ab} Zeilen, Befunde: {dict(ist) or 'keine'}")
if ernst != erwartet:
    sys.exit(f"erwartet war {erwartet or 'nichts davon'}")
