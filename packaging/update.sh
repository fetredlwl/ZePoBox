#!/bin/bash
# ZePoBox aktualisieren: neuestes Paket holen und mit dessen install.sh einspielen.
# Läuft als Dienst zepobox-update.service (root); gestartet über die Eltern-Seite oder von Hand:
#   sudo systemctl start zepobox-update.service      (Protokoll: journalctl -u zepobox-update)
#
# Die Einstellungen der ersten Installation (Display, MupiHAT) stehen in /etc/zepobox/install.conf
# und gelten weiter. Kacheln, Spotify-Schlüssel und Einstellungen der Eltern bleiben, wie sie sind.

set -euo pipefail

REPO="fetredlwl/ZePoBox"
PAKET_URL="https://github.com/${REPO}/releases/download/dev/zepobox-aarch64.tar.gz"

ARBEIT=$(mktemp -d)
trap 'rm -rf "${ARBEIT}"' EXIT

echo "Lade ${PAKET_URL}"
curl -fL --retry 3 --max-time 600 -o "${ARBEIT}/paket.tar.gz" "${PAKET_URL}"
mkdir "${ARBEIT}/inhalt"
# (ganzes Paket auspacken: die Namen darin beginnen mit „./“)
tar -xzf "${ARBEIT}/paket.tar.gz" -C "${ARBEIT}/inhalt"

NEU=$(tr -dc '0-9a-f' < "${ARBEIT}/inhalt/VERSION" | head -c 40)
ALT=$(tr -dc '0-9a-f' < /opt/zepobox/VERSION 2>/dev/null | head -c 40 || true)
if [ -n "${NEU}" ] && [ "${NEU}" = "${ALT}" ]; then
	echo "Schon auf dem neuesten Stand (${ALT})"
	exit 0
fi
echo "Update ${ALT:-?} -> ${NEU}"
bash "${ARBEIT}/inhalt/install.sh" --update --paket "${ARBEIT}/paket.tar.gz"
