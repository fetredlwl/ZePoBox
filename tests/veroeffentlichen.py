"""Wache über den Bau: Kein Job mit Schreibrecht läuft, bevor die digitale Testbox bestanden ist.

Aufruf im Projektordner: python3 tests/veroeffentlichen.py
"""

import sys

import yaml

with open(".github/workflows/build.yml", encoding="utf-8") as f:
    bau = yaml.safe_load(f)
jobs = bau["jobs"]


def wartet_auf(name, ziel):
    vorher = jobs[name].get("needs", [])
    vorher = [vorher] if isinstance(vorher, str) else vorher
    return ziel in vorher or any(wartet_auf(v, ziel) for v in vorher)


fehler = []
for name, job in jobs.items():
    # (ohne eigene Angabe gelten die Rechte vom Anfang der Datei, ohne beide die Vorgabe von GitHub: vielleicht alle)
    rechte = job.get("permissions", bau.get("permissions", "write-all"))
    schreibt = rechte == "write-all" or (isinstance(rechte, dict) and "write" in rechte.values())
    if schreibt and not wartet_auf(name, "testbox"):
        fehler.append(f"{name} schreibt, ohne auf die Testbox zu warten")
    # (always() und Verwandte liefen auch nach einer roten Testbox)
    if schreibt and any(w in str(job.get("if", "")) for w in ("always()", "failure()", "cancelled()")):
        fehler.append(f"{name} läuft auch, wenn vorher etwas rot war")
print("\n".join(fehler) or "Jede Veröffentlichung wartet auf die digitale Testbox")
sys.exit(bool(fehler))
