#!/usr/bin/env bash
# was-ist-neu.sh MARKE [DATEI]: der Abschnitt aus docs/was-ist-neu.md für den Text der Veröffentlichung auf GitHub.
# Er kommt dort HINTER Kennung und „Stand: …“ (src/kanal.rs trennt ihn an der Überschrift ab).
# Fehlt der Abschnitt, endet es mit 1 und sagt, was fehlt. Die Form prüft `cargo test` (src/kanal.rs).
set -euo pipefail
marke=${1:?Welche Marke? Zum Beispiel dev-0.0.26}
datei=${2:-$(dirname "$0")/../docs/was-ist-neu.md}
punkte=$(awk -v kopf="## ${marke}" '{ sub(/\r$/, "") } /^## / { an = ($0 == kopf); next } an && /^- /' "$datei")
if [ -z "$punkte" ]; then
  echo "In docs/was-ist-neu.md fehlt der Abschnitt „## ${marke}“ mit 1 bis 5 Punkten für Eltern." >&2
  exit 1
fi
printf '\n\n## Was ist neu?\n\n%s\n' "$punkte"
