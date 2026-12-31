#!/usr/bin/env bash
# Eine ganze Runde des Poweruser-Tests ohne Box: Programm mit --features poweruser, ohne Display, Ersatz-Abspieler,
# erfundene Daten. Prüft vor allem den Test selbst (trifft der Finger, stimmen die Erwartungen?).
# Aufruf im Projektordner: tests/e2e/runde.sh PROGRAMM [PORT]
# Danach die Gegenprobe: Dieselben Tests müssen Fehler finden, die es auf einer echten Box gab (src/sim.rs, `fehler`).
# Alles läuft in Teilen gleichzeitig, jeder mit eigener Box.
set -euo pipefail
PROGRAMM=$1
PORT=${2:-8199}
E=$(mktemp -d)
command -v cygpath > /dev/null && E=$(cygpath -m "$E")
trap 'kill $(jobs -p) 2> /dev/null || true; wait 2> /dev/null || true; rm -rf "$E"' EXIT

# teil NAME PORT FEHLER TESTS ERWARTET
teil() {
  local d="$E/$1" box
  mkdir -p "$d/daten"
  : > "$d/daten/poweruser"
  # (erfundener Zugang: Am PC antwortet eine erfundene Gegenstelle statt Spotify)
  echo '{"client_id":"00000000000000000000000000000000","client_secret":"00000000000000000000000000000000"}' > "$d/daten/spotify-suche.json"
  cat > "$d/config.toml" <<ENDE
simulate = true
data_dir = "$d/daten"
cache_dir = "$d/cache"
runtime_dir = "$d/run"
[spotify]
auto_update = false
[power]
kind = "simulated"
[web]
port = $2
https_port = $(($2 + 1000))
ENDE
  # (lange Playlists laufen durch src/soloist.rs, mit einem nachgemachten Soloist)
  if [ "$4" = titel_lang ]; then
    printf '#!/bin/sh\nexec python3 %q "$@"\n' "$PWD/tests/ton/ersatz.py" > "$d/ersatz"
    chmod 755 "$d/ersatz"
    echo erfunden > "$d/soloist.key"
    export ZEPOBOX_SIM_SOLOIST="$d/ersatz"
  fi
  ZEPOBOX_POWERUSER=1 ZEPOBOX_SIM_FEHLER=$3 ZEPOBOX_NUR=$4 "$PROGRAMM" --ohne-display "$d/config.toml" > "$d/box.log" 2>&1 &
  box=$!
  for _ in $(seq "${6:-420}"); do
    grep -q 'Poweruser: Runde 1 fertig' "$d/box.log" && break
    kill -0 $box 2> /dev/null || break
    sleep 1
  done
  kill $box 2> /dev/null || true
  wait $box 2> /dev/null || true
  if grep -q "Poweruser: $5" "$d/box.log"; then
    echo ok > "$d/ergebnis"
  fi
}

# Die Namen der Tests einer Runde stehen im Programm; sie werden reihum auf drei Teile verteilt
NAMEN=$(sed -n '/^pub const ALLE/,/^];/p' src/poweruser/pruefungen.rs | sed -n 's/^ *Test::\([A-Za-z]*\),.*/\1/p' | sed 's/\([a-z]\)\([A-Z]\)/\1_\2/g' | tr '[:upper:]' '[:lower:]')
LANGE='titel_liste|titel_reihenfolge|titel_lang|vorspulen|aufwachen|kuenstler_alben'
KURZE=$(grep -vxE "$LANGE" <<< "$NAMEN")
GUT='Runde 1 fertig: [0-9]* ok, 0 Fehler, 0 wackelig'
teil runde1 "$PORT" '' "$(awk 'NR % 2' <<< "$KURZE" | paste -sd,)" "$GUT" &
teil runde2 $((PORT + 1)) '' "$(awk 'NR % 2 == 0' <<< "$KURZE" | paste -sd,)" "$GUT" &
teil runde3 $((PORT + 2)) '' titel_liste,titel_reihenfolge "$GUT" &
teil runde4 $((PORT + 3)) '' vorspulen,aufwachen "$GUT" &
teil runde5 $((PORT + 9)) '' kuenstler_alben "$GUT" &
# (unter Windows lässt sich das nachgemachte Programm nicht starten)
command -v cygpath > /dev/null || teil runde6 $((PORT + 11)) '' titel_lang "$GUT" 1000 &
teil fehler_vorspulen $((PORT + 4)) vorspulen vorspulen 'Vorspulen Fehler' &
teil fehler_langsam $((PORT + 5)) langsam titel_liste 'TitelListe Fehler' &
teil fehler_titel $((PORT + 6)) falscher_titel titel_liste 'TitelListe Fehler' &
teil fehler_reihenfolge $((PORT + 7)) reihenfolge titel_reihenfolge 'TitelReihenfolge Fehler' &
teil fehler_schlaf $((PORT + 8)) schlaf aufwachen 'Aufwachen Fehler' &
teil fehler_singles $((PORT + 10)) ohne_singles kuenstler_alben 'KuenstlerAlben Fehler' &
wait

SCHLECHT=0
for d in "$E"/*/; do
  t=$(basename "$d")
  if [ -f "$d/ergebnis" ]; then echo "== $t: wie erwartet"; else echo "== $t: FALSCH"; SCHLECHT=1; fi
  grep -a 'Poweruser: [A-Z]' "$d/box.log" | sed 's/^.*Poweruser: /   /' || true
  [ -f "$d/ergebnis" ] || grep -av 'Poweruser' "$d/box.log" | tail -n 25
done
exit $SCHLECHT
