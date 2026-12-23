#!/bin/bash
# ZePoBox aktualisieren: neuestes Paket holen, prüfen und mit dessen install.sh einspielen.
# Läuft als Dienst zepobox-update.service (root); gestartet über die Eltern-Seite oder von Hand:
#   sudo systemctl start zepobox-update.service      (Protokoll: journalctl -u zepobox-update)
#
# Startet die neue Version nicht, kommt das vorige Programm von selbst zurück (dann steht ihre Kennung in
# /opt/zepobox/VERSION.fehlerhaft, die Eltern-Seite sagt es). Wie es ausging, steht in /opt/zepobox/update-ergebnis
# (ein Wort, für die Diagnose).
#
# Die Einstellungen der ersten Installation (Display, MupiHAT) stehen in /etc/zepobox/install.conf
# und gelten weiter. Kacheln, Spotify-Schlüssel und Einstellungen der Eltern bleiben, wie sie sind.
#
# Ist die Box im Poweruser-Modus (nur für den Entwickler, docs/poweruser-konzept.md), führt das Update zurück zu dem
# Stand, den sie davor hatte (poweruser.sh aus). poweruser.sh benutzt auch die Funktionen dieser Datei.

set -euo pipefail

REPO="fetredlwl/ZePoBox"
PAKET_URL="https://github.com/${REPO}/releases/download/dev/zepobox-aarch64.tar.gz"
W="${ZEPOBOX_WURZEL:-}"     # (nur für den Test: tests/poweruser.sh)
ZIEL="${W}/opt/zepobox"

ergebnis() { echo "$1" > "${ZIEL}/update-ergebnis"; }

# Holen und auspacken. Mehrere Anläufe: Genau während GitHub ein Paket austauscht, fehlt es einen Augenblick
holen() {
	local n
	for n in 1 2 3 4; do
		[ "${n}" = 1 ] || sleep 20
		rm -rf "${ARBEIT:?}/inhalt"
		mkdir "${ARBEIT}/inhalt"
		echo "Lade ${PAKET_URL} (Anlauf ${n})"
		curl -fsSL --retry 3 --max-time 600 -o "${ARBEIT}/paket.tar.gz" "${PAKET_URL}" || continue
		# (die Prüfsumme in gzip findet eine unvollständige oder beschädigte Datei)
		gzip -t "${ARBEIT}/paket.tar.gz" || continue
		# (ganzes Paket auspacken: die Namen darin beginnen mit „./“)
		tar -xzf "${ARBEIT}/paket.tar.gz" -C "${ARBEIT}/inhalt" || continue
		[ -s "${ARBEIT}/inhalt/zepobox" ] && [ -s "${ARBEIT}/inhalt/install.sh" ] && [ -s "${ARBEIT}/inhalt/VERSION" ] && return 0
	done
	return 1
}

# Läuft die Box? Zwei Minuten Zeit zum Hochkommen, dann muss sie 20 Sekunden ohne Neustart durchhalten
laeuft() {
	local n vorher jetzt
	for n in $(seq 24); do
		sleep 5
		curl -s -o /dev/null --max-time 3 http://127.0.0.1/ || continue
		vorher=$(systemctl show zepobox.service -p NRestarts --value)
		sleep 20
		jetzt=$(systemctl show zepobox.service -p NRestarts --value)
		if [ "${vorher}" = "${jetzt}" ] && systemctl is-active -q zepobox.service && curl -s -o /dev/null --max-time 3 http://127.0.0.1/; then
			return 0
		fi
	done
	return 1
}

main() {
	if [ -e "${W}/etc/zepobox/poweruser.json" ] || [ -d "${W}/var/lib/zepobox-vorher" ]; then
		exec /bin/bash "${ZIEL}/poweruser.sh" aus
	fi
	aktualisieren
}

# Paket von PAKET_URL einspielen. ERZWINGEN=1: auch wenn die Kennung schon stimmt (Wechsel des Pakets)
aktualisieren() {
	ARBEIT=$(mktemp -d)
	trap 'rm -rf "${ARBEIT}"' EXIT

	if ! holen; then
		ergebnis laden
		echo "Das Paket ließ sich nicht laden. Es bleibt alles, wie es ist." >&2
		exit 1
	fi
	NEU=$(tr -dc '0-9a-f' < "${ARBEIT}/inhalt/VERSION" | head -c 40)
	ALT=$(tr -dc '0-9a-f' < "${ZIEL}/VERSION" 2>/dev/null | head -c 40 || true)
	if [ "${ERZWINGEN:-0}" = 0 ] && [ -n "${NEU}" ] && [ "${NEU}" = "${ALT}" ]; then
		echo "Schon auf dem neuesten Stand (${ALT})"
		exit 0
	fi

	echo "Update ${ALT:-?} -> ${NEU}"
	cp -p "${ZIEL}/zepobox" "${ZIEL}/zepobox.vorher"
	cp -p "${ZIEL}/VERSION" "${ZIEL}/VERSION.vorher" 2>/dev/null || echo unbekannt > "${ZIEL}/VERSION.vorher"
	if ! bash "${ARBEIT}/inhalt/install.sh" --update --paket "${ARBEIT}/paket.tar.gz"; then
		ergebnis einspielen
		zurueck
		exit 1
	fi
	# (neue Boot-Einstellungen: Die Box startet gerade ganz neu, prüfen geht dann nicht)
	if systemctl list-jobs 2>/dev/null | grep -q reboot.target || [ "$(systemctl is-system-running 2>/dev/null)" = stopping ]; then
		ergebnis ok
		exit 0
	fi
	if laeuft; then
		rm -f "${ZIEL}/VERSION.fehlerhaft"
		ergebnis ok
		echo "Version ${NEU} läuft"
	else
		ergebnis zurueck
		echo "${NEU}" > "${ZIEL}/VERSION.fehlerhaft"
		echo "Version ${NEU} läuft nicht: zurück zu ${ALT:-?}" >&2
		zurueck
		exit 1
	fi
}

# Das vorige Programm wieder einsetzen
zurueck() {
	cp -p "${ZIEL}/zepobox.vorher" "${ZIEL}/zepobox.neu"
	mv -f "${ZIEL}/zepobox.neu" "${ZIEL}/zepobox"
	cp -p "${ZIEL}/VERSION.vorher" "${ZIEL}/VERSION"
	systemctl restart zepobox.service || true
}

# (alles in Funktionen: install.sh tauscht diese Datei aus, während sie läuft)
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
	main "$@"
	exit 0
fi
