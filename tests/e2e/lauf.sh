#!/usr/bin/env bash
# Browser-Tests der Eltern-App: startet für jedes Prüfskript eine frische Box ohne Display mit erfundenen Daten.
#   eltern.mjs   jede Seite, die wichtigsten Abläufe, Schutz der Schnittstellen
#   befunde.mjs  behobene Fehler (jeder soll nur einmal vorkommen)
#   gast.mjs     „Nur sichere Verbindung“ an und aus: Eltern bleiben angemeldet
#   usability.mjs  Punkte aus dem Usability-Report (Eltern-App)
#   system.mjs   Sicherheits-Updates des Betriebssystems: Karte „Updates“ und Hinweis auf der Startseite
# Aufruf im Projektordner: tests/e2e/lauf.sh PROGRAMM [PORT]   (Playwright liegt in tests/e2e/node_modules)
set -euo pipefail
PROGRAMM=$1
PORT=${2:-8099}
BOX=""
E=""
aufraeumen() {
  if [ -n "$BOX" ]; then kill "$BOX" 2> /dev/null || true; wait "$BOX" 2> /dev/null || true; fi
  if [ -n "$E" ]; then rm -rf "$E"; fi
  BOX="" E=""
}
trap aufraeumen EXIT

pruefen() {
  E=$(mktemp -d)
  # (unter Windows braucht das Programm einen Windows-Pfad)
  command -v cygpath > /dev/null && E=$(cygpath -m "$E")
  mkdir -p "$E/daten"
  cp fixtures/media.json "$E/media.json"
  cp fixtures/wuensche.json "$E/daten/wuensche.json"
  # (erfundenes Konto: „Meine Playlists“)
  echo '{"refresh_token":"erfunden","name":"Erfunden"}' > "$E/daten/spotify-konto.json"
  cat > "$E/config.toml" <<ENDE
simulate = true
data_dir = "$E/daten"
cache_dir = "$E/cache"
runtime_dir = "$E/run"
media_file = "$E/media.json"
[spotify]
auto_update = false
[power]
kind = "simulated"
[web]
port = $PORT
https_port = $((PORT + 1000))
ENDE
  "$PROGRAMM" --ohne-display "$E/config.toml" > "$E/box.log" 2>&1 &
  BOX=$!
  for _ in $(seq 30); do
    if grep -q '#login=' "$E/box.log" && curl -sf -o /dev/null "http://localhost:$PORT/"; then break; fi
    sleep 1
  done
  LOGIN=$(grep -o '#login=[0-9a-f]\{64\}' "$E/box.log" | head -1)
  LOGIN="$LOGIN" BASE="http://localhost:$PORT" node "tests/e2e/$1" || { tail -n 40 "$E/box.log"; exit 1; }
  aufraeumen
}

# (NUR=befunde.mjs: nur dieses Skript)
for skript in ${NUR:-eltern.mjs befunde.mjs gast.mjs usability.mjs system.mjs}; do
  pruefen "$skript"
done
