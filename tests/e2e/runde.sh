#!/usr/bin/env bash
# Eine ganze Runde des Poweruser-Tests ohne Box: Programm mit --features poweruser, ohne Display, Ersatz-Abspieler,
# erfundene Daten. Prüft vor allem den Test selbst (trifft der Finger, stimmen die Erwartungen?).
# Aufruf im Projektordner: tests/e2e/runde.sh PROGRAMM [PORT]
set -euo pipefail
PROGRAMM=$1
PORT=${2:-8199}
E=$(mktemp -d)
command -v cygpath > /dev/null && E=$(cygpath -m "$E")
mkdir -p "$E/daten"
: > "$E/daten/poweruser"
cat > "$E/config.toml" <<ENDE
simulate = true
data_dir = "$E/daten"
cache_dir = "$E/cache"
runtime_dir = "$E/run"
[spotify]
auto_update = false
[power]
kind = "simulated"
[web]
port = $PORT
https_port = $((PORT + 1000))
ENDE
ZEPOBOX_POWERUSER=1 "$PROGRAMM" --ohne-display "$E/config.toml" > "$E/box.log" 2>&1 &
BOX=$!
trap 'kill $BOX 2> /dev/null || true; wait $BOX 2> /dev/null || true; rm -rf "$E"' EXIT
for _ in $(seq 420); do
  grep -q 'Poweruser: Runde 1 fertig' "$E/box.log" && break
  kill -0 $BOX 2> /dev/null || break
  sleep 1
done
grep 'Poweruser' "$E/box.log" || true
if ! grep -q 'Poweruser: Runde 1 fertig: [0-9]* ok, 0 Fehler, 0 wackelig' "$E/box.log"; then
  grep -v 'Poweruser' "$E/box.log" | tail -n 25
  exit 1
fi
