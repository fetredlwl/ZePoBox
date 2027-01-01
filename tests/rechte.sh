#!/usr/bin/env bash
# Prüft: Die Ton-Einstellung liegt in /etc, die alte Stelle wird weggeräumt.
# Aufruf im Projektordner: bash tests/rechte.sh
set -euo pipefail
W=$(mktemp -d)
trap 'rm -rf "${W}"' EXIT
FEHLER=0
pruefe() { if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FEHLER: $1: „$2“ statt „$3“"; FEHLER=1; fi; }

einrichten() { # Ordner der Attrappe
	sed -n '/^# Bluetooth-Kopfhörer auch ohne/,/^# BlueZ einstellen/p' packaging/install.sh |
		sed "s#/var/lib/zepobox#$1/daten#g; s#/etc/wireplumber#$1/etc#g; s#-o zepobox -g zepobox##" > "$1/abschnitt.sh"
	grep -q 'WP_CONF=' "$1/abschnitt.sh" || { echo "FEHLER: Abschnitt in install.sh nicht gefunden"; exit 1; }
	(
		set -euo pipefail
		ORT=$1 # (in den Attrappen ist $1 ihr eigenes erstes Argument)
		chown() { echo "$*" >> "${ORT}.chown"; }
		setpriv() { while [[ "$1" == --* ]]; do shift; done; echo "$*" >> "${W}/als_zepobox"; "$@"; }
		warnung() { :; }; systemctl() { :; }
		ABBILD=0
		. "$1/abschnitt.sh"
	)
}
alt=daten/.config/wireplumber/wireplumber.conf.d/80-zepobox-bluetooth.conf
neu=etc/wireplumber.conf.d/80-zepobox-bluetooth.conf

# 1. Fall A an der alten Stelle
A="${W}/datei"; mkdir -p "${A}/$(dirname "${alt}")"; echo vorher > "${A}/system"; ln -s "${A}/system" "${A}/${alt}"
einrichten "${A}"
pruefe "Fall A: außerhalb bleibt alles gleich" "$(cat "${A}/system")" vorher
pruefe "die alte Stelle ist weggeräumt" "$([ -e "${A}/${alt}" ] || [ -L "${A}/${alt}" ] && echo da || echo weg)" weg
pruefe "gelöscht wird als Benutzer zepobox" "$(grep -c "^rm .*${A}/${alt}" "${W}/als_zepobox")" 1
pruefe "die Einstellungen liegen jetzt in /etc" "$(grep -c 'state.restore-props = false' "${A}/${neu}" 2> /dev/null || echo 0)" 1
pruefe "Besitz bleibt, wie er ist" "$(cat "${W}"/*.chown 2> /dev/null | grep -c daten || true)" 0

# 2. Fall B an der alten Stelle
B="${W}/ordner"; mkdir -p "${B}/daten/.config" "${B}/fremd/wireplumber.conf.d"
echo vorher > "${B}/fremd/wireplumber.conf.d/anderes.conf"; ln -s "${B}/fremd" "${B}/daten/.config/wireplumber"
einrichten "${B}"
pruefe "Fall B: außerhalb kommt nichts dazu" "$(ls "${B}/fremd/wireplumber.conf.d")" anderes.conf

# 3. Ein zweites Mal ist alles gleich
cp "${A}/${neu}" "${W}/davor"
einrichten "${A}"
pruefe "zweites Mal: gleich" "$(cmp -s "${A}/${neu}" "${W}/davor" && echo gleich)" gleich

# Und sonst im ganzen Skript
pruefe "Besitz im ganzen Skript" "$(grep -cE '^[[:space:]]*chown [^-].*(/var/lib/zepobox|WP_)' packaging/install.sh || true)" 0
[ "${FEHLER}" = 0 ] && echo "Alles in Ordnung" || exit 1
