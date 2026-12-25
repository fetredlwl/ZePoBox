#!/usr/bin/env bash
# Digitale Testbox: Debian Trixie mit eigenem systemd in systemd-nspawn, auf einem ARM-Rechner mit Linux.
#
#   sudo bash tests/testbox/testbox.sh einrichten
#   sudo bash tests/testbox/testbox.sh pruefen PAKET.tar.gz
#   sudo bash tests/testbox/testbox.sh gegenprobe PAKET.tar.gz
#   sudo bash tests/testbox/testbox.sh protokoll
#
# Anders als auf der Box: kein Display (der Dienst läuft mit --ohne-display), kein WLAN, kein Bluetooth, kein Spotify,
# und die Boot-Dateien sind Attrappen (geprüft wird, was install.sh hineinschreibt, nicht die Wirkung).
# Alle Daten sind erfunden. Radio kommt von diesem Rechner, der Ton geht in einen stummen Ausgang und wird dort gemessen.
set -euo pipefail

NAME=testbox
WURZEL=/var/lib/machines/${NAME}
HIER=$(cd "$(dirname "$0")" && pwd)
ARBEIT=/tmp/testbox
SEITE=http://localhost
RADIO=9100

sage() { echo "== $*"; }
schlecht() { echo "::error::$*"; exit 1; }
# Mehrere Zeilen als Hinweis am Lauf (die Protokolle selbst sieht nur, wer angemeldet ist)
hinweis() { local t; t=$(tail -c 3500); t=${t//%/%25}; t=${t//$'\r'/}; echo "::notice title=$1::${t//$'\n'/%0A}"; }
# Befehl in der Testbox ausführen
drin() { systemd-run --machine="${NAME}" --wait --pipe --quiet --collect "$@"; }

warten_auf() { # Sekunden Befehl …
	local ende=$((SECONDS + $1)); shift
	until "$@" > /dev/null 2>&1; do
		[ "${SECONDS}" -lt "${ende}" ] || return 1
		sleep 1
	done
}

hochgefahren() { drin /bin/sh -c '[ -e /run/dbus/system_bus_socket ] && case "$(systemctl is-system-running)" in running | degraded) ;; *) exit 1 ;; esac'; }

einrichten() {
	sage "Debian Trixie holen"
	export DEBIAN_FRONTEND=noninteractive
	apt-get update -q > /dev/null
	apt-get install -y -q --no-install-recommends systemd-container lame > /dev/null
	mkdir -p "${WURZEL}" "${ARBEIT}"
	local c
	c=$(docker create debian:trixie)
	docker export "${c}" | tar -x -C "${WURZEL}"
	docker rm "${c}" > /dev/null
	rm -f "${WURZEL}/usr/sbin/policy-rc.d" "${WURZEL}/.dockerenv"
	cp /etc/resolv.conf "${WURZEL}/etc/resolv.conf"
	systemd-nspawn --quiet --directory="${WURZEL}" --pipe /bin/sh -c 'export DEBIAN_FRONTEND=noninteractive
		apt-get update -q > /dev/null && apt-get install -y -q --no-install-recommends systemd systemd-sysv dbus libpam-systemd udev procps kmod > /dev/null'
	echo zepobox > "${WURZEL}/etc/hostname"
	# Attrappen: So sehen die Boot-Dateien auf einer frischen Karte aus
	mkdir -p "${WURZEL}/boot/firmware"
	printf 'dtparam=audio=on\ncamera_auto_detect=1\ndisplay_auto_detect=1\nauto_initramfs=1\ndtoverlay=vc4-kms-v3d\nmax_framebuffers=2\narm_64bit=1\n' > "${WURZEL}/boot/firmware/config.txt"
	echo 'console=serial0,115200 console=tty1 root=PARTUUID=00000000-02 rootfstype=ext4 fsck.repair=yes rootwait' > "${WURZEL}/boot/firmware/cmdline.txt"
	# Ohne Display starten (das Paket bleibt, wie es ist)
	mkdir -p "${WURZEL}/etc/systemd/system/zepobox.service.d"
	printf '[Service]\nExecStart=\nExecStart=/opt/zepobox/zepobox --ohne-display /etc/zepobox/config.toml\n' > "${WURZEL}/etc/systemd/system/zepobox.service.d/testbox.conf"
	# Kein Spotify: Der Abspieler dafür bräuchte ein echtes Konto
	mkdir -p "${WURZEL}/etc/zepobox"
	sed 's/^auto_update = true/auto_update = false/' "${HIER}/../../packaging/config.example.toml" > "${WURZEL}/etc/zepobox/config.toml"
	sage "Testbox einschalten"
	systemd-run --unit=testbox-an --quiet systemd-nspawn --quiet --boot --machine="${NAME}" --directory="${WURZEL}" --console=read-only --resolv-conf=off
	warten_auf 60 hochgefahren || schlecht "Die Testbox fährt nicht hoch"
}

daten() {
	# Stummer Ausgang mit festem Namen
	local k="${WURZEL}/var/lib/zepobox/.config/pipewire/pipewire.conf.d"
	mkdir -p "${k}"
	cat > "${k}/testton.conf" <<-'ENDE'
		context.objects = [
		  { factory = adapter
		    args = {
		      factory.name = support.null-audio-sink
		      node.name = "testton"
		      node.description = "Stummer Ausgang"
		      media.class = Audio/Sink
		      audio.position = [ FL FR ]
		      monitor.channel-volumes = false
		      monitor.passthrough = true
		    }
		  }
		]
	ENDE
	echo '{"items":[{"id":"testradio","artist":"","title":"Testradio","category":"other","cover":"","source":{"kind":"radio","stream":"http://127.0.0.1:'"${RADIO}"'/radio.mp3"}}]}' > "${WURZEL}/var/lib/zepobox/media.json"
	# Ohne Anmeldung bedienbar, und kein Fehlerbericht verlässt die Testbox
	echo '{"open":true}' > "${WURZEL}/var/lib/zepobox/auth.json"
	echo '{"diagnose_senden":false,"diagnose_gefragt":true}' > "${WURZEL}/var/lib/zepobox/settings.json"
	drin chown -R zepobox:zepobox /var/lib/zepobox
}

installieren() { # Paket
	mkdir -p "${WURZEL}/root/neu"
	cp "$1" "${WURZEL}/root/neu/paket.tar.gz"
	tar -xzf "$1" -C "${WURZEL}/root/neu"
	drin /bin/bash /root/neu/install.sh --display ws-43 --mupihat --paket /root/neu/paket.tar.gz
}

neu_starten() {
	local vorher
	vorher=$(drin cat /proc/sys/kernel/random/boot_id; drin systemctl show -p UserspaceTimestampMonotonic --value)
	machinectl reboot "${NAME}"
	sleep 5
	warten_auf 90 hochgefahren || schlecht "Die Testbox fährt nach dem Neustart nicht hoch"
	[ "${vorher}" != "$(drin cat /proc/sys/kernel/random/boot_id; drin systemctl show -p UserspaceTimestampMonotonic --value)" ] || schlecht "Die Testbox hat nicht neu gestartet"
}

# Der Dienst läuft, bleibt oben, und die Eltern-App antwortet
gesund() {
	warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || { echo "Die Eltern-App antwortet nicht"; return 1; }
	sleep 20
	drin systemctl is-active zepobox.service > /dev/null || { echo "Der Dienst läuft nicht"; return 1; }
	[ "$(drin systemctl show -p NRestarts --value zepobox.service)" = 0 ] || { echo "Der Dienst ist neu gestartet"; return 1; }
}

CSRF=""
hol() { curl -sf -b "${ARBEIT}/kekse" -c "${ARBEIT}/kekse" -H "X-CSRF: ${CSRF}" -H 'Content-Type: application/json' "$@"; }
feld() { python3 -c 'import json,sys; print(json.load(sys.stdin).get(sys.argv[1], ""))' "$1"; }
zustand() { [ "$(hol "${SEITE}/api/state" | feld state)" = "$1" ]; }

# Was am stummen Ausgang ankommt: „ton“ oder „still“
messen() {
	rm -f "${WURZEL}/var/lib/zepobox/messung.wav"
	drin --uid=zepobox --setenv=XDG_RUNTIME_DIR="/run/user/$(drin id -u zepobox)" timeout --signal=INT 4 \
		pw-record --target=testton -P '{ stream.capture.sink = true }' --rate=48000 --channels=2 --format=s16 /var/lib/zepobox/messung.wav || true
	python3 "${HIER}/messen.py" "${WURZEL}/var/lib/zepobox/messung.wav"
}
erwarte() { # ton|still wann
	local ist
	ist=$(messen)
	echo "$2: ${ist}" | tee -a "${ARBEIT}/gemessen.txt"
	[ "${ist%% *}" = "$1" ] || schlecht "$2: am Ausgang ist „${ist}“, erwartet war „$1“"
}

radio() {
	python3 "${HIER}/radio.py" ton | lame --quiet -b 128 -r -s 44.1 --bitwidth 16 --signed --little-endian -m m - "${ARBEIT}/ton.mp3"
	systemctl stop testbox-radio.service 2> /dev/null || true
	systemd-run --unit=testbox-radio --quiet python3 "${HIER}/radio.py" senden "${ARBEIT}/ton.mp3" "${RADIO}"
	warten_auf 10 curl -s -o /dev/null --max-time 1 --range 0-10 "http://127.0.0.1:${RADIO}/da" || schlecht "Das Testradio sendet nicht"
	rm -f "${ARBEIT}/kekse"
	CSRF=$(hol "${SEITE}/api/session" | feld csrf)
	[ -n "${CSRF}" ] || schlecht "Keine Sitzung in der Eltern-App"
	hol -o /dev/null -d '{"action":"volume","value":60}' "${SEITE}/api/control"
	erwarte still "Vor dem Start"
	hol -d '{"action":"play","id":"testradio"}' "${SEITE}/api/control" > /dev/null || schlecht "Radio startet nicht"
	warten_auf 40 zustand playing || schlecht "Radio spielt nicht: $(hol "${SEITE}/api/state")"
	sleep 2
	erwarte ton "Radio läuft"
	hol -o /dev/null -d '{"action":"toggle"}' "${SEITE}/api/control"
	sleep 3
	erwarte still "Pause"
	hol -o /dev/null -d '{"action":"toggle"}' "${SEITE}/api/control"
	warten_auf 30 zustand playing || schlecht "Radio spielt nach der Pause nicht weiter"
	sleep 2
	erwarte ton "Weiter"
	hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
	sleep 2
	erwarte still "Stopp"
}

case "${1:-}" in
	einrichten) einrichten ;;
	pruefen)
		sage "Installieren"
		installieren "$2"
		daten
		grep -q '^dtoverlay=vc4-kms-dsi-waveshare-800x480$' "${WURZEL}/boot/firmware/config.txt" || schlecht "config.txt: Display fehlt"
		grep -q 'console=tty3' "${WURZEL}/boot/firmware/cmdline.txt" || schlecht "cmdline.txt: Konsole fehlt"
		sage "Neu starten"
		neu_starten
		gesund || schlecht "Nach der Installation nicht gesund"
		echo "Der Dienst läuft, die Eltern-App antwortet"
		sage "Radio"
		radio
		gesund || schlecht "Nach dem Radio nicht gesund"
		sage "Alles in Ordnung"
		{ grep -h . "${ARBEIT}/gemessen.txt"; drin systemctl --failed --no-pager --plain --no-legend; drin journalctl -b -u zepobox -p warning --no-pager -o cat | sort | uniq -c | sort -rn | head -25; } | hinweis "Gemessen, gescheiterte Dienste, Warnungen"
		;;
	gegenprobe)
		# Ein Programm, das gleich wieder endet: Die Prüfung muss es merken
		rm -rf "${ARBEIT}/kaputt" && mkdir -p "${ARBEIT}/kaputt"
		tar -xzf "$2" -C "${ARBEIT}/kaputt"
		printf '#!/bin/sh\nexit 1\n' > "${ARBEIT}/kaputt/zepobox"
		tar -czf "${ARBEIT}/kaputt.tar.gz" -C "${ARBEIT}/kaputt" .
		cp "${WURZEL}/boot/firmware/config.txt" "${ARBEIT}/config.vorher"
		installieren "${ARBEIT}/kaputt.tar.gz" | tee "${ARBEIT}/zweite.txt"
		if grep -q 'bitte neu starten' "${ARBEIT}/zweite.txt"; then
			{ grep -A2 'Boot-Einstellungen\|Lampe' "${ARBEIT}/zweite.txt"; diff "${ARBEIT}/config.vorher" "${WURZEL}/boot/firmware/config.txt"; } | hinweis "Zweite Installation will einen Neustart" || true
			neu_starten
		fi
		if gesund; then schlecht "Das kaputte Paket ist nicht aufgefallen"; fi
		sage "Das kaputte Paket ist aufgefallen"
		;;
	protokoll)
		drin journalctl -b --no-pager -n 300 | tee "${ARBEIT}/protokoll.txt" || true
		grep -v 'systemd\[1\]' "${ARBEIT}/protokoll.txt" | cut -c1-200 | hinweis "Protokoll der Testbox" || true
		drin systemctl --failed --no-pager || true
		;;
	*) sed -n '2,8p' "$0"; exit 2 ;;
esac
