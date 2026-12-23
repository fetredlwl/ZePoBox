#!/bin/bash
# Poweruser-Modus: Die Box testet sich selbst (nur für den Entwickler, docs/poweruser-konzept.md).
# Läuft als Dienst zepobox-poweruser.service (root). Protokoll: journalctl -u zepobox-poweruser
#
#   poweruser.sh        nachsehen, was zu tun ist:
#                         neue Freigabe da       -> einschalten
#                         an, Freigabe gilt      -> neuestes Testpaket holen
#                         an, gilt nicht mehr    -> zurück
#   poweruser.sh aus    zurück zum Stand vor dem Einschalten (ruft auch das normale Update auf, update.sh)
#
# Der Stand davor wird nicht kopiert, sondern weggeschlossen: Der Datenordner der Box zieht als Ganzes nach
# /var/lib/zepobox-vorher um (nur für root lesbar). Das Testprogramm kann ihn weder lesen noch ändern und fängt mit
# erfundenen Daten an. Zurück heißt: Testdaten weg, Ordner wieder an seinen Platz, Programm und Dienste wie davor.
#
# Jeder Schritt darf vom Stromausfall unterbrochen werden: Der Zeitgeber ist vorher schon an und bringt es nach dem
# nächsten Start zu Ende.

set -euo pipefail

W="${ZEPOBOX_WURZEL:-}"     # (nur für den Test: tests/poweruser.sh)
ZIEL="${W}/opt/zepobox"
DATEN="${W}/var/lib/zepobox"
CACHE="${W}/var/cache/zepobox"
VORHER="${W}/var/lib/zepobox-vorher"
AKTIV="${W}/etc/zepobox/poweruser.json"
FREIGABE="${DATEN}/poweruser-freigabe.json"
BOOT="${W}/boot/firmware"
[ -d "${BOOT}" ] || BOOT="${W}/boot"
BOOT_DATEIEN="config.txt cmdline.txt zepobox-anzeige.txt"
TESTPAKET="https://github.com/fetredlwl/ZePoBox/releases/download/poweruser/zepobox-poweruser-aarch64.tar.gz"

# Was der Testlauf von der Box braucht (Zugang zu Spotify, Anmeldung am Handy, Anschlüsse). Bewusst nicht dabei:
# Bibliothek, Name, Verlauf, Spielzeit, Wünsche, Spotify-Konto (Name, Playlists), Home Assistant, Cover, Startbilder
MITNEHMEN=".config soloist soloist-data soloist.key spotify-suche.json auth.json wlan-eingebaut-aus led-pin"

gilt() { "${ZIEL}/zepobox" --entwickler-pruefen "$@" >/dev/null 2>&1; }

anhalten() {
	systemctl stop zepobox.service || true
	# (PipeWire der Box hält Dateien im Datenordner offen; es startet mit der ZePoBox wieder)
	systemctl stop "user@$(id -u zepobox).service" || true
}

# ------------------------------------------------------------------------------------------------ einschalten

system_sichern() {
	# Programm, Dienste, Rechte und Boot-Einstellungen, wie sie jetzt sind (klein, ohne Daten der Familie)
	[ -f "${VORHER}/system.tar" ] && return 0
	local f liste=()
	for f in opt/zepobox etc/zepobox etc/polkit-1/rules.d/50-zepobox.rules etc/dbus-1/system.d/zepobox-wps.conf \
		etc/udev/rules.d/90-zepobox-backlight.rules etc/modules-load.d/zepobox-mupihat.conf; do
		[ ! -e "${W}/${f}" ] || liste+=("${f}")
	done
	while IFS= read -r f; do liste+=("${f#"${W}/"}"); done < <(find "${W}/etc/systemd/system" -maxdepth 1 -name 'zepobox*' -type f)
	mkdir -p "${VORHER}/boot"
	for f in ${BOOT_DATEIEN}; do
		[ ! -f "${BOOT}/${f}" ] || cp "${BOOT}/${f}" "${VORHER}/boot/${f}"
	done
	tar -cpf "${VORHER}/system.tar.neu" -C "${W}/" "${liste[@]}"
	tar -tf "${VORHER}/system.tar.neu" >/dev/null
	sync
	mv "${VORHER}/system.tar.neu" "${VORHER}/system.tar"
}

daten_wegschliessen() {
	[ ! -d "${VORHER}/daten" ] || return 0
	rm -f "${FREIGABE}"
	mv "${DATEN}" "${VORHER}/daten"
	sync
}

testdaten_anlegen() {
	# (fertig ist der Ordner erst mit dieser Datei; nach einem Stromausfall noch einmal von vorn)
	[ ! -f "${DATEN}/poweruser" ] || return 0
	local f
	rm -rf "${DATEN}"
	install -d -o zepobox -g zepobox -m 0755 "${DATEN}"
	for f in ${MITNEHMEN}; do
		[ ! -e "${VORHER}/daten/${f}" ] || cp -a "${VORHER}/daten/${f}" "${DATEN}/${f}"
	done
	# Nur Lampe und Taster liest das Testprogramm daraus und löscht die Datei dann (src/poweruser/mod.rs)
	[ ! -f "${VORHER}/daten/settings.json" ] || cp -a "${VORHER}/daten/settings.json" "${DATEN}/settings-vorher.json"
	if [ -d "${CACHE}" ] && [ ! -d "${VORHER}/cache" ]; then mv "${CACHE}" "${VORHER}/cache"; fi
	install -d -o zepobox -g zepobox -m 0755 "${CACHE}"
	install -o zepobox -g zepobox -m 0644 /dev/null "${DATEN}/poweruser"
	sync
}

einschalten() {
	local arbeit frei
	arbeit=$(mktemp -d)
	# (eigene Kopie prüfen: Der Datenordner gehört der Box, dort könnte sich die Datei noch ändern)
	head -c 2000 "${FREIGABE}" > "${arbeit}/freigabe.json"
	rm -f "${FREIGABE}"
	if ! gilt "${arbeit}/freigabe.json" --neu; then
		rm -rf "${arbeit}"
		echo "Keine gültige Freigabe: Es bleibt alles, wie es ist." >&2
		exit 1
	fi
	frei=$(df --output=avail -m "${W}/var/lib" | tail -n 1 | tr -dc '0-9')
	if [ "${frei:-0}" -lt 500 ]; then
		rm -rf "${arbeit}"
		echo "Zu wenig Platz auf der SD-Karte (${frei:-0} MB frei, nötig sind 500 MB)." >&2
		exit 1
	fi
	# Erst nachsehen, ob es ein Testpaket gibt: vorher ändert sich nichts
	if ! curl -fsSL -r 0-0 -o /dev/null --retry 3 --max-time 60 "${TESTPAKET}"; then
		rm -rf "${arbeit}"
		echo "Das Testpaket ist nicht erreichbar: Es bleibt alles, wie es ist." >&2
		exit 1
	fi
	echo "Poweruser-Modus: einschalten"
	install -d -m 0700 "${VORHER}"
	system_sichern
	# Ab hier bringt der Zeitgeber alles zu Ende, auch nach einem Stromausfall
	install -m 0644 "${arbeit}/freigabe.json" "${AKTIV}"
	rm -rf "${arbeit}"
	systemctl enable --now zepobox-poweruser.timer
	anhalten
	daten_wegschliessen
	testdaten_anlegen
	if ! ERZWINGEN=1 bash "$0" paket; then
		echo "Das Testpaket läuft nicht: zurück" >&2
		ausschalten
		exit 1
	fi
	echo "Poweruser-Modus ist an"
}

# Testpaket einspielen, mit den Funktionen des normalen Updates (laden, prüfen, notfalls das vorige Programm zurück)
paket() {
	# shellcheck source=update.sh
	. "${ZIEL}/update.sh"
	PAKET_URL="${TESTPAKET}"
	aktualisieren
}

# ------------------------------------------------------------------------------------------------ zurück

# Jede Datei erst daneben legen, dann umbenennen: So steht nach einem Stromausfall nie eine halbe da, und dieses
# Skript hier läuft weiter, während es ersetzt wird
system_zuruecklegen() {
	local f alt="${VORHER}/system"
	rm -rf "${alt}"
	mkdir "${alt}"
	tar -xpf "${VORHER}/system.tar" -C "${alt}"
	while IFS= read -r f; do
		f="${f#"${alt}/"}"
		cmp -s "${alt}/${f}" "${W}/${f}" && continue
		mkdir -p "$(dirname "${W}/${f}")"
		cp -a "${alt}/${f}" "${W}/${f}.zurueck"
		mv -f "${W}/${f}.zurueck" "${W}/${f}"
	done < <(find "${alt}" -type f)
	# Was erst mit dem Testpaket kam, verschwindet wieder
	while IFS= read -r f; do
		[ ! -e "${alt}/${f#"${W}/"}" ] || continue
		case "${f}" in */systemd/system/*) systemctl disable --now "${f##*/}" 2>/dev/null || true ;; esac
		rm -f "${f}"
	done < <(find "${ZIEL}" -type f; find "${W}/etc/systemd/system" -maxdepth 1 -name 'zepobox*' -type f)
}

ausschalten() {
	local f neustart=0
	if [ ! -f "${VORHER}/system.tar" ]; then
		# (nichts gesichert heißt: auch noch nichts verändert. Liegen trotzdem Daten dort, wird nie etwas gelöscht)
		if [ -d "${VORHER}/daten" ]; then
			echo "Die Sicherung des Programms fehlt, die Daten liegen in ${VORHER}/daten. Es wird nichts gelöscht." >&2
			exit 1
		fi
		rm -f "${AKTIV}"
		rm -rf "${VORHER}"
		systemctl disable --now zepobox-poweruser.timer 2>/dev/null || true
		echo "Der Poweruser-Modus war nicht an"
		return 0
	fi
	echo "Poweruser-Modus: zurück zum Stand davor"
	anhalten
	touch "${VORHER}/zurueck"
	if [ -d "${VORHER}/daten" ]; then
		# Die letzten Testergebnisse noch senden (Fehlernummern und Zahlen, keine Inhalte)
		mkdir -p "${VORHER}/berichte"
		cp "${DATEN}"/diagnose/ausgang/*.jsonl "${VORHER}/berichte/" 2>/dev/null || true
		[ ! -s "${DATEN}/diagnose/tag-0.jsonl" ] || cp "${DATEN}/diagnose/tag-0.jsonl" "${VORHER}/berichte/poweruser-ende.jsonl"
		rm -rf "${DATEN}"
		mv "${VORHER}/daten" "${DATEN}"
	fi
	if [ -d "${VORHER}/cache" ]; then
		rm -rf "${CACHE}"
		mv "${VORHER}/cache" "${CACHE}"
	fi
	if [ -d "${VORHER}/berichte" ] && [ -n "$(ls "${VORHER}/berichte")" ]; then
		install -d -o zepobox -g zepobox -m 0755 "${DATEN}/diagnose" "${DATEN}/diagnose/ausgang"
		install -o zepobox -g zepobox -m 0644 "${VORHER}"/berichte/*.jsonl "${DATEN}/diagnose/ausgang/"
	fi
	system_zuruecklegen
	for f in ${BOOT_DATEIEN}; do
		[ -f "${VORHER}/boot/${f}" ] || continue
		cmp -s "${VORHER}/boot/${f}" "${BOOT}/${f}" && continue
		cp "${VORHER}/boot/${f}" "${BOOT}/${f}"
		neustart=1
	done
	rm -f "${AKTIV}"
	sync
	systemctl daemon-reload
	rm -rf "${VORHER}"
	systemctl disable zepobox-poweruser.timer 2>/dev/null || true
	echo "Die Box ist wieder wie vor dem Poweruser-Modus"
	if [ "${neustart}" = 1 ]; then
		echo "Die Boot-Einstellungen haben sich geändert: Die Box startet neu."
		systemctl --no-block reboot
		return 0
	fi
	systemctl start zepobox.service
	systemctl stop zepobox-poweruser.timer 2>/dev/null || true
}

# ------------------------------------------------------------------------------------------------

nachsehen() {
	if [ -e "${VORHER}/zurueck" ]; then
		# (beim Zurückgehen war der Strom weg)
		ausschalten
	elif [ -e "${AKTIV}" ] || [ -d "${VORHER}" ]; then
		if ! gilt "${AKTIV}"; then
			echo "Die Freigabe gilt nicht mehr (abgelaufen oder ein anderes Gerät)"
			ausschalten
			return 0
		fi
		# (beim Einschalten war der Strom weg: zu Ende bringen, dann ist das Testpaket auch noch nicht da)
		if [ ! -d "${VORHER}/daten" ] || [ ! -f "${DATEN}/poweruser" ]; then
			system_sichern
			anhalten
			daten_wegschliessen
			testdaten_anlegen
			export ERZWINGEN=1
		fi
		[ -f "${ZIEL}/POWERUSER" ] || export ERZWINGEN=1
		bash "$0" paket || systemctl start zepobox.service
	elif [ -f "${FREIGABE}" ]; then
		einschalten
	else
		echo "Nichts zu tun"
	fi
}

# (alles in Funktionen: Das Skript wird ausgetauscht, während es läuft)
main() {
	case "${1:-}" in
		"" | aus)
			# (nie zweimal gleichzeitig: Zeitgeber, Eltern-Seite und normales Update)
			exec 9> "${W}/run/zepobox-poweruser.lock"
			flock 9
			if [ "${1:-}" = aus ]; then ausschalten; else nachsehen; fi
			;;
		paket) paket ;;
		*) echo "Aufruf: poweruser.sh [aus]" >&2; exit 2 ;;
	esac
}
main "$@"
exit 0
