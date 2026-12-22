#!/usr/bin/env bash
# Browser-Test der Eltern-Seite: startet eine Box ohne Display mit erfundenen Daten und prüft sie mit eltern.mjs.
# Aufruf im Projektordner: tests/e2e/lauf.sh PROGRAMM [PORT]   (Playwright liegt in tests/e2e/node_modules)
set -euo pipefail
PROGRAMM=$1
PORT=${2:-8099}
E=$(mktemp -d)
# (unter Windows braucht das Programm einen Windows-Pfad)
command -v cygpath > /dev/null && E=$(cygpath -m "$E")
mkdir -p "$E/daten"
cp fixtures/media.json "$E/media.json"
cp fixtures/wuensche.json "$E/daten/wuensche.json"
# (erfundenes Konto: „Meine Playlists“)
echo '{"refresh_token":"erfunden","name":"Erfunden","premium":true}' > "$E/daten/spotify-konto.json"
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
trap 'kill $BOX 2> /dev/null || true; wait $BOX 2> /dev/null || true; rm -rf "$E"' EXIT
for _ in $(seq 30); do
  if grep -q '#login=' "$E/box.log" && curl -sf -o /dev/null "http://localhost:$PORT/"; then break; fi
  sleep 1
done
LOGIN=$(grep -o '#login=[0-9a-f]\{64\}' "$E/box.log" | head -1)
LOGIN="$LOGIN" BASE="http://localhost:$PORT" node tests/e2e/eltern.mjs || { tail -n 40 "$E/box.log"; exit 1; }
