#!/bin/bash
# Betriebssystem der ZePoBox aktualisieren (Pakete von Raspberry Pi OS), wie „Betriebssystem aktualisieren“ der MuPiBox.
# Läuft als Dienst zepobox-system-update.service (root); gestartet über die Eltern-Seite oder von Hand:
#   sudo systemctl start zepobox-system-update.service      (Protokoll: journalctl -u zepobox-system-update)
#
# Es wird nichts entfernt und nie auf eine neue Ausgabe von Raspberry Pi OS gewechselt (upgrade, nicht full-upgrade).

set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
export LC_ALL=C.UTF-8

# (läuft gerade ein ZePoBox-Update, warten; geänderte Einstellungsdateien bleiben, wie sie sind)
OPTIONEN=(-q -o DPkg::Lock::Timeout=600 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold)

FREI=$(df --output=avail -m / | tail -n 1 | tr -dc '0-9')
if [ "${FREI:-0}" -lt 700 ]; then
	echo "Zu wenig Platz auf der SD-Karte (${FREI:-0} MB frei, nötig sind 700 MB)."
	exit 1
fi

# Falls beim letzten Mal der Strom weg war: angefangene Pakete zu Ende einrichten
dpkg --configure -a

echo "Paketlisten holen"
apt-get "${OPTIONEN[@]}" update
echo "Pakete aktualisieren"
apt-get "${OPTIONEN[@]}" -y upgrade
apt-get clean
echo "Fertig. Bitte die Box einmal neu starten."
