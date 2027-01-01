#!/usr/bin/env bash
# Digitale Testbox: Debian Trixie mit eigenem systemd in systemd-nspawn, auf einem ARM-Rechner mit Linux.
#
#   sudo bash tests/testbox/testbox.sh einrichten
#   sudo bash tests/testbox/testbox.sh pruefen PAKET.tar.gz
#   sudo bash tests/testbox/testbox.sh update PAKET.tar.gz        (nach „pruefen“ mit der bisherigen Version)
#   sudo bash tests/testbox/testbox.sh erstes PAKET.tar.gz NAME  (vor „update“: ein kaputtes erstes Update, kein Neustart der Box)
#   sudo bash tests/testbox/testbox.sh rueckweg NEU.tar.gz BISHER.tar.gz NAME    (gleich nach „update“, mit Browser)
#   sudo bash tests/testbox/testbox.sh dauer
#   sudo bash tests/testbox/testbox.sh sender
#   sudo bash tests/testbox/testbox.sh kaltstart
#   sudo bash tests/testbox/testbox.sh abspieler                 (mpv startet erst zum Abspielen und endet nach zehn Minuten Ruhe)
#   sudo bash tests/testbox/testbox.sh absturz
#   sudo bash tests/testbox/testbox.sh schutz PAKET.tar.gz       (Lautstärke-Grenze, Tageslimit, Ruhezeit)
#   sudo bash tests/testbox/testbox.sh pakete PAKET.tar.gz       (ein Update erneuert keine Programme des Systems)
#   sudo bash tests/testbox/testbox.sh speicher BISHER.tar.gz NEU.tar.gz NAME    (zuletzt; Vergleich, wird nie rot)
#   sudo bash tests/testbox/testbox.sh system PAKET.tar.gz       (zuletzt: Sicherheits-Updates gegen ein eigenes Paketarchiv)
#   sudo bash tests/testbox/testbox.sh gegenprobe PAKET.tar.gz
#   sudo bash tests/testbox/testbox.sh uebersprungen        (am Ende: welche Prüfungen ausfielen, und wie viele)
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
# Befehl in der Testbox ausführen (genau so, wie er dasteht: sonst setzt systemd für ${Version} selbst etwas ein, nämlich nichts)
drin() { systemd-run --machine="${NAME}" --expand-environment=no --wait --pipe --quiet --collect "$@"; }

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
		apt-get update -q > /dev/null && apt-get install -y -q --no-install-recommends systemd systemd-sysv dbus libpam-systemd udev procps kmod python3 > /dev/null'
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
	# Erfundene Familie mit einem angemeldeten Handy, jedes Mal neu ausgedacht. Kein Fehlerbericht verlässt die Testbox
	python3 -c 'import secrets; print(secrets.token_hex(32))' > "${ARBEIT}/anmeldung"
	python3 "${HIER}/daten.py" anlegen "${WURZEL}/var/lib/zepobox" "${RADIO}" "${ARBEIT}/anmeldung"
	drin chown -R zepobox:zepobox /var/lib/zepobox
}

installieren() { # Paket
	mkdir -p "${WURZEL}/root/neu"
	cp "$1" "${WURZEL}/root/neu/paket.tar.gz"
	tar -xzf "$1" -C "${WURZEL}/root/neu"
	drin /bin/bash /root/neu/install.sh --display ws-43 --mupihat --paket /root/neu/paket.tar.gz
}

# Ein Paket, dessen Programm gleich wieder endet
kaputt() { # Paket
	rm -rf "${ARBEIT}/kaputt" && mkdir -p "${ARBEIT}/kaputt"
	tar -xzf "$1" -C "${ARBEIT}/kaputt"
	printf '#!/bin/sh\nexit 1\n' > "${ARBEIT}/kaputt/zepobox"
}

neu_starten() {
	local vorher
	vorher=$(drin cat /proc/sys/kernel/random/boot_id; drin systemctl show -p UserspaceTimestampMonotonic --value)
	machinectl reboot "${NAME}"
	sleep 5
	warten_auf 90 hochgefahren || schlecht "Die Testbox fährt nach dem Neustart nicht hoch"
	[ -n "${vorher}" ] || schlecht "Der Zeitpunkt des Starts ist nicht zu lesen"
	[ "${vorher}" != "$(drin cat /proc/sys/kernel/random/boot_id; drin systemctl show -p UserspaceTimestampMonotonic --value)" ] || schlecht "Die Testbox hat nicht neu gestartet"
}

# Das Programm mitten im Spielen mit einem Fehler enden lassen
# (nur eine Zahl gilt als Antwort: „nichts“ wäre sonst etwas anderes als vorher, also ein Neustart)
zahl() { local z; z=$(drin systemctl show -p "$1" --value zepobox.service); [[ "${z}" =~ ^[0-9]+$ ]] && echo "${z}"; }
hauptprogramm() { zahl MainPID; }
startzeit() { zahl ExecMainStartTimestampMonotonic; }
spielen() {
	sitzung
	hol -d '{"action":"play","id":"testradio"}' "${SEITE}/api/control" > /dev/null || schlecht "Radio startet nicht"
	warten_auf 40 zustand playing || schlecht "Radio spielt nicht"
}
# (SIGABRT wie bei einem Abbruch. Ein SIGSEGV von außen fängt die Laufzeit von Rust beim ersten Mal ab)
abstuerzen() {
	local pid
	pid=$(hauptprogramm)
	drin kill -ABRT "${pid}"
	warten_auf 10 beendet "${pid}" || schlecht "Das Programm (${pid}) endet nicht"
}
beendet() { local p; p=$(hauptprogramm) && [ "${p}" != "$1" ]; }
neu_da() { local p s; p=$(hauptprogramm) && s=$(startzeit) && [ "${p}" != 0 ] && [ "${s}" != "$1" ] && curl -sf -o /dev/null "${SEITE}/"; }

# Steht MUSTER in der Ausgabe von BEFEHL? (erst ganz lesen, dann suchen: grep -q hört beim ersten Treffer auf, der Befehl davor
# scheitert dann am Schreiben, und mit pipefail gälte der Fund als keiner)
steht_in() { # BEFEHL MUSTER
	local alles
	alles=$("$1")
	# (in einem leeren Protokoll steht nie etwas: Das beweist nicht, dass etwas ausblieb)
	[ -n "${alles}" ] || schlecht "Das Protokoll ist leer ($1)"
	grep -q "$2" <<< "${alles}"
}

# Der Testsender: abreissen, aus, an, oder ein Wert daraus (radio, folge: so oft verbunden)
sender() { curl -sf --max-time 5 "http://127.0.0.1:${RADIO}/$1"; }
verbunden() { sender da | feld "$1"; }
mehr_als() { [ "$(verbunden "$1")" -gt "$2" ]; }
gemeldet() { steht_in protokoll_seit_start ' Mpv: '; }
stelle() { hol "${SEITE}/api/state" | feld position_ms; }

# Was das Programm seit seinem letzten Start geschrieben hat
protokoll_seit_start() { drin journalctl "_SYSTEMD_INVOCATION_ID=$(drin systemctl show -p InvocationID --value zepobox.service)" --no-pager -o cat; }

# Fehler und Warnungen der Box, die hier niemand erwartet. Bekannt: keine Tasten, Port 443 gehört dem Rechner, sein Bildspeicher
# ist tabu, und das absichtlich kaputte Update steht in der Diagnose
unbekanntes() {
	local alles
	alles=$(drin journalctl -b -u zepobox --no-pager -o cat)
	grep -q 'Eltern-App auf Port' <<< "${alles}" || { echo "Das Protokoll der Box ist nicht zu lesen"; return; }
	grep -E ' (WARN|ERROR) |panicked' <<< "${alles}" | sed 's/^\[[^ ]* *//' |
		grep -vE 'gpiomon: |HTTPS: Port 443 geht nicht|bilder\] Bildspeicher: Permission denied|Diagnose: UpdateFehler' | sort | uniq -c | sort -rn
}

# Die eigene Diagnose der Box: Meldet sie, was der Test angerichtet hat, und sonst nichts?
diagnose() { # wann [NAME=ANZAHL …]
	local wann=$1; shift
	python3 "${HIER}/diagnose.py" "${WURZEL}/var/lib/zepobox/diagnose" "${ARBEIT}/diagnose-gelesen" "$@" > "${ARBEIT}/diagnose.txt" 2>&1 ||
		schlecht "Diagnose, ${wann}: $(tr '\n' ' ' < "${ARBEIT}/diagnose.txt")"
	echo "Diagnose, ${wann}: $(cat "${ARBEIT}/diagnose.txt")" | tee -a "${ARBEIT}/gemessen.txt"
}

# Der Dienst läuft, bleibt oben, und die Eltern-App antwortet
gesund() {
	warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || { echo "Die Eltern-App antwortet nicht"; return 1; }
	sleep 20
	drin systemctl is-active zepobox.service > /dev/null || { echo "Der Dienst läuft nicht"; return 1; }
	[ "$(drin systemctl show -p NRestarts --value zepobox.service)" = 0 ] || { echo "Der Dienst ist neu gestartet"; return 1; }
}

# Das Update holt sein Paket wie auf der Box von „GitHub“: Hier antwortet dieser Rechner mit dem Paket, das geprüft wird
github_hier() { # Paket [Paket der vorigen Version, Name, Kennung]
	mkdir -p "${ARBEIT}/github"
	cp "$1" "${ARBEIT}/github/zepobox-aarch64.tar.gz"
	[ -f "${ARBEIT}/github.pem" ] || openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=github.com -addext subjectAltName=DNS:github.com,DNS:api.github.com \
		-keyout "${ARBEIT}/github.schluessel" -out "${ARBEIT}/github.pem" 2> /dev/null
	cp "${ARBEIT}/github.pem" "${WURZEL}/root/github.pem"
	printf 'connect-to = "github.com:443:127.0.0.1:9443"\ncacert = "/root/github.pem"\n' > "${WURZEL}/root/.curlrc"
	systemctl stop testbox-github.service 2> /dev/null || true
	systemd-run --unit=testbox-github --quiet python3 "${HIER}/github.py" "${ARBEIT}/github/zepobox-aarch64.tar.gz" "${ARBEIT}/github.pem" "${ARBEIT}/github.schluessel" 9443 "${@:2}"
}
# Kennung eines Pakets
kennung() { local k; k=$(tar -xzOf "$1" ./VERSION | tr -d '[:space:]'); [[ "${k}" =~ ^[0-9a-f]{7,40}$ ]] || schlecht "Im Paket $1 steht keine Kennung"; echo "${k}"; }
wort() { cat "${WURZEL}/opt/zepobox/$1" 2> /dev/null || true; }
# (VERSION allein reicht nicht: Während des Updates steht dort schon die neue Kennung)
fertig_mit_update() { # Kennung im Paket
	hochgefahren || return 1
	case "$(drin systemctl show zepobox-update.service -p ActiveState --value)" in inactive | failed) ;; *) return 1 ;; esac
	[ -n "$(wort update-ergebnis)" ] || [ "$(wort VERSION)" = "$1" ]
}
update_protokoll() { drin journalctl -u zepobox-update --no-pager -o cat | tail -n 40 | cut -c1-200; }
# Nur das letzte Update, ganz
dieses_update() { drin journalctl -u zepobox-update --since "@${UPDATE_BEGINN}" --no-pager -o cat; }
# Wie in der Eltern-App: Version wählen, warten, bis der Dienst fertig ist (und die Box vielleicht neu gestartet hat)
aktualisieren() { # Paket Name
	github_hier "$1"
	sitzung
	rm -f "${WURZEL}/opt/zepobox/update-ergebnis"
	UPDATE_BEGINN=$(date +%s)
	hol -o /dev/null -d '{"channel":"tag","name":"'"$2"'"}' "${SEITE}/api/update" || schlecht "Die Eltern-App startet das Update nicht"
	abwarten "$1" "$2"
}
abwarten() { # Paket Name
	local soll
	soll=$(kennung "$1") || { echo "${soll}"; exit 1; }
	# (ein Paket, das nie „gesund“ meldet, hält update.sh fünf Minuten auf)
	warten_auf 540 fertig_mit_update "${soll}" || {
		{ drin systemctl list-jobs --no-pager; drin systemctl status zepobox-update --no-pager -n 0; update_protokoll; } | hinweis "Protokoll des Updates" || true
		schlecht "Das Update wird nicht fertig (Ergebnis: $(wort update-ergebnis), Kennung: $(wort VERSION))"
	}
	sleep 5
	warten_auf 90 hochgefahren || schlecht "Nach dem Update fährt die Testbox nicht hoch"
	if [ -z "$(wort update-ergebnis)" ]; then
		echo "::warning::Update auf $2: eingespielt, aber das Ergebnis fehlt (die Box hat neu gestartet, bevor update.sh es aufschrieb)"
		update_protokoll | tail -n 12 | hinweis "Protokoll des Updates" || true
		echo ok > "${WURZEL}/opt/zepobox/update-ergebnis"
	fi
	echo "Update auf $2: $(wort update-ergebnis), Kennung $(wort VERSION)" | tee -a "${ARBEIT}/gemessen.txt"
}
behalten() { # wann [geaendert]
	python3 "${HIER}/daten.py" vergleichen "${ARBEIT}/vorher" "${WURZEL}/var/lib/zepobox" "${@:2}" > "${ARBEIT}/vergleich.txt" || { cat "${ARBEIT}/vergleich.txt"; schlecht "$1: Daten verloren – $(tr '\n' ' ' < "${ARBEIT}/vergleich.txt")"; }
	echo "$1: $(cat "${ARBEIT}/vergleich.txt")" | tee -a "${ARBEIT}/gemessen.txt"
}

CSRF=""
sitzung() {
	CSRF=$(hol "${SEITE}/api/session" | feld csrf)
	[ -n "${CSRF}" ] || schlecht "Keine Sitzung in der Eltern-App"
	[ "$(hol "${SEITE}/api/session" | feld loggedIn)" = True ] || schlecht "Nicht angemeldet in der Eltern-App"
}
hol() { curl -sf -H "Cookie: zepobox=$(cat "${ARBEIT}/anmeldung")" -H "X-CSRF: ${CSRF}" -H 'Content-Type: application/json' "$@"; }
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
	python3 "${HIER}/radio.py" ton | lame --quiet -t -b 128 -r -s 44.1 --bitwidth 16 --signed --little-endian -m m - "${ARBEIT}/ton.mp3"
	systemctl stop testbox-radio.service 2> /dev/null || true
	systemd-run --unit=testbox-radio --quiet python3 "${HIER}/radio.py" senden "${ARBEIT}/ton.mp3" "${RADIO}"
	warten_auf 10 curl -s -o /dev/null --max-time 1 --range 0-10 "http://127.0.0.1:${RADIO}/da" || schlecht "Das Testradio sendet nicht"
	sitzung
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

# Nach dem Start: WirePlumber läuft (sonst wäre die Box stumm), kennt die leise Vorgabe für neue Ausgänge, und die Box hat ihre
# Lautstärke am Ausgang zurückgelesen („Some“: Es war wirklich einer da). Das Wort „bestätigt“ genügt nicht: Am 27.12.2026 stand
# dahinter 100 statt 30 %. Verglichen wird deshalb die Zahl, und der Ausgang wird noch einmal ohne die Box gelesen
als_box() { drin --uid=zepobox --setenv=XDG_RUNTIME_DIR="/run/user/$(drin id -u zepobox)" "$@"; }
laut_bestaetigt() { steht_in protokoll_seit_start 'Lautstärke am Ausgang nach [0-9]* ms bestätigt: Some'; }
leise_vorgabe() { grep -qE '^ *Value: 0\.003375([^0-9]|$)' <<< "$(als_box wpctl settings device.routes.default-sink-volume)"; }
steht_auf() { als_box wpctl get-volume @DEFAULT_AUDIO_SINK@ | sed -nE 's/^Volume: ([0-9]+)\.([0-9]{2}).*/\1\2/p' | sed 's/^0*\(.\)/\1/'; }
leiser_start() { # wann
	local zeile ist soll jetzt
	drin systemctl --user -M zepobox@ is-active wireplumber.service > /dev/null || schlecht "$1: WirePlumber läuft nicht, die Box wäre stumm"
	leise_vorgabe || schlecht "$1: WirePlumber kennt die leise Vorgabe für neue Ausgänge nicht"
	warten_auf 70 laut_bestaetigt || schlecht "$1: Die Box hat die Lautstärke am Ausgang nicht bestätigt"
	zeile=$(protokoll_seit_start | grep -o 'Lautstärke am Ausgang nach.*' | tail -1)
	jetzt=$(steht_auf)
	echo "$1: ${zeile}, jetzt ${jetzt} %" | tee -a "${ARBEIT}/gemessen.txt"
	ist=$(sed -nE 's/.*Some\(([0-9]+)\).*/\1/p' <<< "${zeile}")
	soll=$(sed -nE 's/.*eingestellt ([0-9]+) %.*/\1/p' <<< "${zeile}")
	[ -n "${ist}" ] && [ -n "${soll}" ] && [ -n "${jetzt}" ] || schlecht "$1: Die Lautstärke ist nicht zu lesen"
	[ "${ist}" -le $((soll + 1)) ] || schlecht "$1: Zu laut bestätigt, ${ist} statt ${soll} %"
	[ "${jetzt}" -le $((soll + 1)) ] || schlecht "$1: Der Ausgang steht auf ${jetzt} statt ${soll} %"
	# (die Box stellt kurz 0: Dort darf er nicht stehen bleiben)
	[ "${ist}" -ge $((soll - 1)) ] && [ "${jetzt}" -ge $((soll - 1)) ] || schlecht "$1: Zu leise, bestätigt ${ist}, jetzt ${jetzt} statt ${soll} %"
	# (so lange wartet ein Kind auf den ersten Ton. Hier ist keine Tonkarte, das kostet zwei Sekunden mehr)
	[ "$(sed -nE 's/.* nach ([0-9]+) ms .*/\1/p' <<< "${zeile}")" -le 6000 ] || schlecht "$1: Der erste Ton käme zu spät"
	protokoll_seit_start | grep -oE 'Ausgang (vorgefunden|nach dem Stellen|bei früherem Start).*' | tail -4 | tee -a "${ARBEIT}/gemessen.txt"
	! steht_in protokoll_seit_start 'Ausgang vorgefunden.*nicht zu lesen' || schlecht "$1: Der Ausgang lässt sich nicht lesen (pw-dump)"
	! steht_in protokoll_seit_start 'Ausgang wecken: ' || schlecht "$1: Die Stille zum Wecken läuft nicht (pw-play)"
}
# Legt die neue Version die Ton-Einstellung nach /etc, dann muss WirePlumber sie wirklich von dort lesen: Die alte Datei
# beim Benutzer ist weg, und die leise Vorgabe (0,003375 statt 0,064 ab Werk) kennt WirePlumber trotzdem, also nur aus /etc
# Eine Prüfung, die hier nicht gilt, fällt nie still weg: eine Zeile je Fall, am Ende des Jobs gezählt
uebersprungen() { # was warum
	echo "ÜBERSPRUNGEN: $1, weil $2" | tee -a "${ARBEIT}/uebersprungen.txt"
}
# Kennt dieses update.sh den Merker „unbestätigt“? (Ältere lassen den liegen, den das neue install.sh setzt)
kennt_merker() { grep -q '^# MELDET-GESUND' "$1"; }
# (skript: das install.sh der Version, die jetzt läuft. Unter root/neu liegt nur das der Installation)
aus_etc() { # wann [skript der neuen Version: dann ist die Prüfung Pflicht]
	local datei=wireplumber/wireplumber.conf.d/80-zepobox-bluetooth.conf
	grep -q '/etc/wireplumber' "${2:-${WURZEL}/root/neu/install.sh}" || {
		[ -z "${2:-}" ] || schlecht "$1: Die neue Version legt die Ton-Einstellung nicht nach /etc"
		uebersprungen "$1: Ton-Einstellung aus /etc" "die installierte Version sie noch nicht dorthin legt"
		return 0
	}
	[ -f "${WURZEL}/etc/${datei}" ] || schlecht "$1: /etc/${datei} fehlt"
	[ ! -e "${WURZEL}/var/lib/zepobox/.config/${datei}" ] || schlecht "$1: Die alte Datei beim Benutzer ist noch da, sie hätte Vorrang"
	leise_vorgabe || schlecht "$1: WirePlumber liest /etc/${datei} nicht"
	echo "$1: WirePlumber liest die Ton-Einstellung aus /etc" | tee -a "${ARBEIT}/gemessen.txt"
}
frueher() { steht_in protokoll_seit_start "Ausgang bei früherem Start: .*$1"; }
# Der erste Ton nach dem Einschalten, sofort angetippt: Er kommt, und kein Stück davon ist lauter als eingestellt
erster_ton() {
	local ist soll laut hoechstens
	neu_starten
	warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Nach dem Neustart antwortet die Eltern-App nicht"
	sitzung
	rm -f "${WURZEL}/var/lib/zepobox/messung.wav"
	als_box timeout --signal=INT 20 pw-record --target=testton -P '{ stream.capture.sink = true }' --rate=48000 --channels=2 --format=s16 /var/lib/zepobox/messung.wav &
	local aufnahme=$!
	hol -d '{"action":"play","id":"testradio"}' "${SEITE}/api/control" > /dev/null || schlecht "Radio startet nicht"
	wait "${aufnahme}" || true
	ist=$(python3 "${HIER}/verlauf.py" "${WURZEL}/var/lib/zepobox/messung.wav")
	soll=$(protokoll_seit_start | sed -nE 's/.*Lautstärke am Ausgang nach .* eingestellt ([0-9]+) %.*/\1/p' | tail -1)
	echo "Gleich nach dem Einschalten angetippt: ${ist}, eingestellt ${soll} %" | tee -a "${ARBEIT}/schutz.txt"
	protokoll_seit_start | grep -oE 'Ausgang beim ersten Ton.*' | tee -a "${ARBEIT}/schutz.txt" || true
	laut=$(sed -nE 's/.*lautestes Stück ([0-9]+),.*/\1/p' <<< "${ist}")
	[ -n "${laut}" ] && [ -n "${soll}" ] || schlecht "Nach dem Einschalten kommt kein Ton: ${ist}"
	# (voller Ton: rund 7600; PipeWire rechnet 30 % als 0,3 hoch 3)
	hoechstens=$((7600 * soll * soll * soll / 1000000 * 13 / 10))
	[ "${laut}" -le "${hoechstens}" ] || schlecht "Der erste Ton ist zu laut: ${laut}, höchstens ${hoechstens}"
	hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
}

# Bis dev-0.0.21 merkte sich WirePlumber die Lautstärke der Abspieler: Stand einer auf 0, blieb alles stumm, auch nach dem Neustart
# (Rückmeldung 28.12.2026). Hier entsteht die 0 wie damals auf der Box, mitten im Spielen
WP_GEMERKT=var/lib/zepobox/.local/state/wireplumber/stream-properties
gemerkte_null() { grep -qE '^Output/Audio:.*"channelVolumes":\[0\.000000' "${WURZEL}/${WP_GEMERKT}" 2> /dev/null; }
abspieler_stroeme() {
	als_box pw-dump | python3 -c 'import json, sys
for o in json.load(sys.stdin):
    if ((o.get("info") or {}).get("props") or {}).get("media.class") == "Stream/Output/Audio":
        print(o["id"])'
}
stumm_merken() {
	local nr
	# (ab hier misst der stumme Ausgang so laut, wie es am Lautsprecher wäre)
	sed -i 's/monitor.channel-volumes = false/monitor.channel-volumes = true/' "${WURZEL}/var/lib/zepobox/.config/pipewire/pipewire.conf.d/testton.conf"
	# (nach einem Rückweg bleibt die Reparatur eingerichtet und nichts wird gemerkt: hierfür wie eine Box davor,
	# das Update richtet sie wieder ein)
	# (je nach Version liegt die Datei in /etc oder noch beim Benutzer)
	local f
	for f in "${WURZEL}"{/etc,/var/lib/zepobox/.config}/wireplumber/wireplumber.conf.d/80-zepobox-bluetooth.conf; do
		[ ! -f "${f}" ] || sed -i 's/state.restore-props = false/state.restore-props = true/' "${f}"
	done
	neu_starten
	gesund || schlecht "Vor dem Stummstellen nicht gesund"
	spielen
	for nr in $(abspieler_stroeme); do als_box wpctl set-volume "${nr}" 0; done
	warten_auf 20 gemerkte_null || schlecht "Die Lautstärke 0 wird nicht gemerkt, der Fall ist nicht nachgestellt"
	hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
	# Gegenprobe, solange die installierte Version den Fehler hat: Jetzt muss es still sein
	if ! grep -q 'state.restore-props' "${WURZEL}/root/neu/install.sh"; then
		sleep 2
		spielen
		sleep 2
		erwarte still "Gegenprobe, gemerkte 0 mit der bisherigen Version"
		hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
	else
		uebersprungen "Gegenprobe zur gemerkten 0 (mit der bisherigen Version still)" "die bisherige Version den Fehler nicht mehr hat"
	fi
}
# Gleich danach, ohne selbst etwas zu stellen: Es ist zu hören, und nicht lauter als eingestellt
nicht_zu_laut() { # wann
	local soll ist pegel erlaubt
	soll=$(protokoll_seit_start | sed -nE 's/.*Lautstärke am Ausgang nach .* eingestellt ([0-9]+) %.*/\1/p' | tail -1)
	[ -n "${soll}" ] || schlecht "$1: Die eingestellte Lautstärke ist nicht zu lesen"
	spielen
	sleep 2
	ist=$(messen)
	echo "$1: ${ist}, eingestellt ${soll} %, am Ausgang $(steht_auf) %" | tee -a "${ARBEIT}/gemessen.txt"
	pegel=$(sed -n 's/^ton (Pegel \([0-9]*\),.*/\1/p' <<< "${ist}")
	[ -n "${pegel}" ] || schlecht "$1: Die Box ist stumm: ${ist}"
	# (voller Ton: rund 7600; PipeWire rechnet 30 % als 0,3 hoch 3)
	erlaubt=$((7600 * soll * soll * soll / 1000000))
	[ "${pegel}" -le $((erlaubt * 12 / 10 + 5)) ] || schlecht "$1: Zu laut, ${pegel} statt ${erlaubt}"
	hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
}

# Schutz der Kinder: Was die Eltern eingestellt haben, muss wirken, nicht nur in der Datei stehen
lauter_als_erlaubt() { # wann: 100 verlangt, am Ausgang höchstens die Grenze
	local ist pegel
	hol -o /dev/null -d '{"action":"volume","value":100}' "${SEITE}/api/control"
	sleep 2
	ist=$(messen)
	pegel=$(sed -n 's/^ton (Pegel \([0-9]*\),.*/\1/p' <<< "${ist}")
	echo "$1, 100 verlangt: ${ist}, höchstens ${HOECHSTENS}" | tee -a "${ARBEIT}/schutz.txt"
	[ -n "${pegel}" ] || schlecht "$1: Am Ausgang ist kein Ton: ${ist}"
	[ "${pegel}" -gt "${HOECHSTENS}" ]
}
sperren() { # limit|ruhe
	sitzung
	case "$1" in
		limit) hol -o /dev/null -X PUT -d '{"limit":{"enabled":true,"minutes":[0,0,0,0,0,0,0]}}' "${SEITE}/api/playtime" ;;
		ruhe) hol -o /dev/null -X PUT -d "$(python3 -c 'import json; print(json.dumps({"quiet": {"enabled": True, "schedule": [[{"from": "00:00", "to": "23:59"}]] * 7}}))')" "${SEITE}/api/playtime" ;;
	esac || schlecht "Die Regel „$1“ lässt sich nicht einstellen"
	sleep 2
}
freigeben() {
	sitzung
	hol -o /dev/null -X PUT -d '{"limit":{"enabled":true,"minutes":[240,240,240,240,240,300,300]},"quiet":{"enabled":false}}' "${SEITE}/api/playtime" || schlecht "Die Regeln lassen sich nicht zurückstellen"
	sleep 2
}
gesperrt() { # wann
	local code
	sitzung
	code=$(hol -o /dev/null -w '%{http_code}' -d '{"action":"play","id":"testradio"}' "${SEITE}/api/control" || true)
	sleep 5
	echo "$1: Radio angetippt, Antwort ${code}, $(messen)" | tee -a "${ARBEIT}/schutz.txt"
	[ "${code}" = 409 ] || schlecht "$1: Das Radio wird nicht abgelehnt (Antwort ${code})"
	erwarte still "$1"
}
# Dasselbe Paket mit anderer Kennung (sonst wäre das Update nicht zu erkennen)
umbenannt() { # Paket Kennung Ziel
	rm -rf "${ARBEIT}/anders" && mkdir -p "${ARBEIT}/anders"
	tar -xzf "$1" -C "${ARBEIT}/anders"
	echo "$2" > "${ARBEIT}/anders/VERSION"
	tar -czf "$3" -C "${ARBEIT}/anders" .
}

folge_spielen() {
	sitzung
	hol "${SEITE}/api/episodes?id=testpodcast" > /dev/null || schlecht "Die Folgen des Podcasts fehlen"
	hol -o /dev/null -d '{"id":"testpodcast","episode":"testfolge","action":"play"}' "${SEITE}/api/episodes" || schlecht "Die Folge startet nicht"
	warten_auf 40 zustand playing || schlecht "Die Folge spielt nicht: $(hol "${SEITE}/api/state")"
}
# Die Familie benutzt die Box: ein neues Radio, andere Grenzen, eine angefangene Folge (muss zu daten.py „geaendert“ passen)
neues_eintragen() {
	sitzung
	hol "${SEITE}/api/media" | python3 -c 'import json, sys; m = json.load(sys.stdin); n = json.loads(json.dumps(m["items"][0])); n.update(id="neuradio", title="Neues Radio"); m["items"].append(n); json.dump(m, sys.stdout)' > "${ARBEIT}/bibliothek.json"
	hol -o /dev/null -X PUT -d "@${ARBEIT}/bibliothek.json" "${SEITE}/api/media" || schlecht "Das neue Radio lässt sich nicht eintragen"
	hol -o /dev/null -X PUT -d '{"volume_max":57}' "${SEITE}/api/settings" || schlecht "Die Grenze lässt sich nicht einstellen"
	hol -o /dev/null -X PUT -d '{"limit":{"enabled":true,"minutes":[210,240,240,240,240,300,300]}}' "${SEITE}/api/playtime" || schlecht "Das Limit lässt sich nicht einstellen"
	folge_spielen
	sleep 15
	hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
	sleep 2
	# (sauber beenden: So schreibt sie auf, was noch im Speicher steht)
	drin systemctl restart zepobox.service
	gesund || schlecht "Nach den Änderungen nicht gesund"
}
# Liest die laufende Version, was sich die neue von Spotify gemerkt hat?
spotify_da() { # neu|alt|wieder wann
	local da
	sitzung
	da=$(python3 "${HIER}/daten.py" spotify-da "$1" "${WURZEL}/var/lib/zepobox" "$(hol "${SEITE}/api/suche")" "$(hol "${SEITE}/api/spotify")" 2>&1) || schlecht "$2, Daten von Spotify: ${da}"
	echo "$2: ${da}" | tee -a "${ARBEIT}/gemessen.txt"
}
# Die Box schreibt mit, was auf die Startseite kommt und verschwindet. Hat niemand etwas geändert, darf sie auch nichts melden,
# und ihre eigene Auswertung muss jede Zeile verstehen, auch die der vorigen Version
erste_aufnahme() { [ "$(cat "${WURZEL}"/var/lib/zepobox/diagnose/tag-*.jsonl | grep -c '"erste_aufnahme"')" = 1 ]; }
startseite_ruhig() { # wann
	local b="${WURZEL}/root/startseite.md"
	warten_auf 90 erste_aufnahme || schlecht "$1: Die Box hat die Startseite nicht genau einmal zum ersten Mal aufgenommen"
	rm -f "${b}"
	drin /opt/zepobox/zepobox --diagnose-auswerten /var/lib/zepobox/diagnose --ausgabe /root/startseite.md > /dev/null
	grep -q ', 0 verworfen' "${b}" || schlecht "$1: Die Auswertung versteht Zeilen der Diagnose nicht: $(grep verworfen "${b}")"
	! grep -q 'BEFUND: Startseite' "${b}" || schlecht "$1: Fehlalarm zur Startseite: $(grep -A5 'BEFUND: Startseite' "${b}" | tr '\n' ' ')"
	echo "$1: Startseite aufgenommen, kein Fehlalarm" | tee -a "${ARBEIT}/gemessen.txt"
}
# (ohne die Kennung der Version: Jede Version trägt beim Start ihre eigene ein, gleich bleiben muss alles andere)
startseite_stand() { python3 -c 'import json, sys
s = json.load(open(sys.argv[1]))
s.pop("version", None)
assert s["da"]
print(json.dumps(s, sort_keys=True))' "${1:-${WURZEL}/var/lib/zepobox/startseite-stand.json}"; }
startseite_kennung() { python3 -c 'import json, sys; print(json.load(open(sys.argv[1])).get("version"))' "${WURZEL}/var/lib/zepobox/startseite-stand.json"; }
# Spotify-Sperre: Das Update darf sie nicht vergessen, sonst fragt die Box zu früh und Spotify sperrt länger
sperre_gilt() { # Ende wann
	local bis
	sitzung
	bis=$(hol "${SEITE}/api/spotify" | feld blocked_until)
	[ "${bis}" = "$1" ] || schlecht "$2: Spotify gesperrt bis „${bis}“ statt bis $1"
	echo "$2: Die Spotify-Sperre gilt weiter, bis zur selben Sekunde" | tee -a "${ARBEIT}/gemessen.txt"
}
# Angefangene Listen im Zwischenspeicher: eine lange Playlist und ein großer Künstler (ohne Schlüssel liest die Box sie hier nicht weiter)
angefangen() { sha256sum "${WURZEL}"/var/cache/zepobox/{titel/teil-*,kuenstler/*.teil}.json || { schlecht "Die angefangenen Listen fehlen" >&2; }; }
merken() { rm -rf "${ARBEIT}/vorher" && cp -r "${WURZEL}/var/lib/zepobox" "${ARBEIT}/vorher"; }

# Arbeitsspeicher: Pss in kB von Programm und Abspieler, „-“ ohne Abspieler
pss() {
	drin /bin/sh -c 'for n in zepobox mpv; do
		summe=-
		for p in $(pgrep -x "$n"); do
			k=$(sed -n "s/^Pss: *\([0-9]*\) kB$/\1/p" "/proc/$p/smaps_rollup")
			[ -n "$k" ] || exit 1
			[ "$summe" != - ] || summe=0
			summe=$((summe + k))
		done
		echo "$summe"
	done'
}
# Eine Version messen: gleiche Daten, gleicher Ablauf, gleiche Pausen. Vier Zahlen: in Ruhe und nach dem Ablauf, je Programm und Abspieler
speicher_von() { # Paket
	drin systemctl stop zepobox.service
	rm -rf "${WURZEL}/var/lib/zepobox" "${WURZEL}/var/cache/zepobox"
	cp -a "${ARBEIT}/speicher/lib" "${WURZEL}/var/lib/zepobox"
	cp -a "${ARBEIT}/speicher/cache" "${WURZEL}/var/cache/zepobox"
	tar -xzOf "$1" ./zepobox > "${WURZEL}/opt/zepobox/zepobox.neu"
	chmod 755 "${WURZEL}/opt/zepobox/zepobox.neu"
	mv -f "${WURZEL}/opt/zepobox/zepobox.neu" "${WURZEL}/opt/zepobox/zepobox"
	drin systemctl start zepobox.service
	warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Die Eltern-App antwortet nicht"
	# (45 s nach dem Start liest sie noch einmal nach)
	sleep 60
	pss
	spielen
	sleep 10
	folge_spielen
	sleep 10
	hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
	for s in / /api/media /api/suche /api/spotify; do hol -o /dev/null "${SEITE}${s}"; done
	sleep 10
	pss
	[ "$(drin systemctl show -p NRestarts --value zepobox.service)" = 0 ] || schlecht "Der Dienst ist neu gestartet"
}
# Ab so viel mehr eine Warnung. Vorläufig: Wie stark die Werte von Lauf zu Lauf schwanken, zeigen erst ein paar Läufe
SPEICHER_MEHR=5120
speicher_tabelle() { # Name der bisherigen, acht Zahlen in kB: bisherige, neue
	awk -v name="$1" -v grenze="${SPEICHER_MEHR}" -v zahlen="${*:2}" 'BEGIN {
		if (split(zahlen, z, " ") != 8) exit 1
		split("ZePoBox, in Ruhe|mpv, in Ruhe|ZePoBox, nach dem Ablauf|mpv, nach dem Ablauf", was, "|")
		printf "MB (Pss) | %s | neu | Unterschied\n", name
		for (i = 1; i <= 4; i++) {
			a = z[i]; n = z[i + 4]
			# (das Programm selbst läuft immer)
			if (i % 2 && (a !~ /^[1-9]/ || n !~ /^[1-9]/)) exit 1
			# (aus „-“ wird beim Rechnen 0)
			printf "%s | %s | %s | %+.1f%s\n", was[i], a == "-" ? "läuft nicht" : sprintf("%.1f", a / 1024), n == "-" ? "läuft nicht" : sprintf("%.1f", n / 1024), (n - a) / 1024, n - a >= grenze ? " MEHR" : ""
		}
	}'
}

# Läuft mpv? („weg“ nur, wenn die Testbox wirklich geantwortet hat)
mpv_ist() { [ "$(drin /bin/sh -c 'if pgrep -x mpv > /dev/null; then echo da; else echo weg; fi')" = "$1" ]; }
# Eingeschaltet, noch nichts gespielt
frisch() {
	neu_starten
	warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Nach dem Einschalten antwortet die Eltern-App nicht"
	sitzung
	mpv_ist weg || schlecht "mpv läuft schon, obwohl noch nichts gespielt hat"
}
# Vom Antippen, bis die Box „spielt“ zeigt, und dann muss auch Ton da sein
als_erstes() { # spielen|folge_spielen wann
	local ab bis
	ab=$(date +%s%N)
	"$1"
	bis=$(date +%s%N)
	sleep 3
	erwarte ton "$2, spielt nach $(((bis - ab) / 1000000)) ms"
	mpv_ist da || schlecht "$2: Es spielt, aber mpv ist nicht zu finden"
}

# Programme des Systems
paketstand() { drin dpkg-query -W -f='${Package} ${Version}\n' pipewire wireplumber libspa-0.2-bluetooth mpv bluez network-manager; }
quellen() { # weg|da
	local d="${WURZEL}/etc/apt"
	if [ "$1" = weg ]; then
		echo 'Acquire::http::Proxy "http://127.0.0.1:9";' > "${d}/apt.conf.d/99weg"
	else
		rm -f "${d}/apt.conf.d/99weg"
	fi
}

# Ein Paket, dessen Eltern-App antwortet, das aber nie „gesund“ meldet: So verhält sich eine Version, deren Kern gleich nach
# dem Start abstürzt (src/absturz.rs lässt die Eltern-App dann laufen). Die Meldung selbst prüfen die Programmtests (src/gesund.rs)
# (die Testbox startet den Dienst mit --ohne-display; andere Aufrufe wie --startbilder sind sofort fertig. python3 aus „einrichten“)
ohne_kern() { # Paket Kennung Ziel
	kaputt "$1"
	printf '#!/bin/sh\ncase "$1" in --ohne-display) ;; --*) exit 0 ;; esac\nexec python3 -m http.server 80 --directory /tmp\n' > "${ARBEIT}/kaputt/zepobox"
	echo "$2" > "${ARBEIT}/kaputt/VERSION"
	tar -czf "$3" -C "${ARBEIT}/kaputt" .
}
unbestaetigt() { [ -f "${WURZEL}/opt/zepobox/unbestaetigt" ]; }
ein_start_gezaehlt() { [ "$(cat "${WURZEL}/opt/zepobox/unbestaetigt" 2> /dev/null)" = 1 ]; }
laeuft_ohne_kern() { [ "$(wort VERSION)" = "$1" ] && drin pgrep -f 'http.server 80' > /dev/null; } # Kennung
bestaetigt() { ! unbestaetigt; }
wieder_da() { [ "$(wort VERSION)" = "$1" ] && ! unbestaetigt; } # Kennung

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
		# (die vorige Version kennt das vielleicht noch nicht; nach dem Update gilt es ohne Wenn)
		if grep -q default-sink-volume "${WURZEL}/root/neu/install.sh"; then leiser_start "Nach der Installation"; else uebersprungen "Nach der Installation: leiser Start" "die installierte Version ihn noch nicht kennt"; fi
		aus_etc "Nach der Installation"
		sage "Radio"
		radio
		sage "Alles in Ordnung"
		{ grep -h . "${ARBEIT}/gemessen.txt"; drin systemctl --failed --no-pager --plain --no-legend; drin journalctl -b -u zepobox -p warning --no-pager -o cat | sort | uniq -c | sort -rn | head -25; } | hinweis "Gemessen, gescheiterte Dienste, Warnungen"
		;;
	update)
		sage "Update auf die neue Version, vorher alles stumm gemerkt"
		stumm_merken
		rm -rf "${ARBEIT}/vorher"
		python3 "${HIER}/daten.py" vergleichen "${WURZEL}/var/lib/zepobox" "${WURZEL}/var/lib/zepobox" > /dev/null || schlecht "Die erfundenen Daten fehlen schon vor dem Update"
		cp -r "${WURZEL}/var/lib/zepobox" "${ARBEIT}/vorher"
		mkdir -p "${ARBEIT}/neu" && tar -xzf "$2" -C "${ARBEIT}/neu"
		cp "${WURZEL}/opt/zepobox/update.sh" "${ARBEIT}/update-davor.sh" # (es führt dieses Update aus)
		aktualisieren "$2" dev-9.9.8
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Das Update ist nicht gelungen: $(wort update-ergebnis)"
		cmp -s "${ARBEIT}/neu/VERSION" "${WURZEL}/opt/zepobox/VERSION" || schlecht "Nach dem Update läuft nicht die neue Version"
		gesund || schlecht "Nach dem Update nicht gesund"
		# Von einer Version, deren update.sh den Merker nicht kennt, bleibt er bis zum nächsten Einschalten liegen; dann muss
		# pruefen.sh ihn wegnehmen, und die neue Version bleibt. Einmalig beim Übergang
		if kennt_merker "${ARBEIT}/update-davor.sh"; then
			uebersprungen "Merker nach dem ersten Update, Neustart" "das laufende update.sh den Merker schon kennt"
		else
			[ "$(wort unbestaetigt)" = 0 ] || schlecht "Nach dem ersten Update steht im Merker „$(wort unbestaetigt)“ statt 0"
			neu_starten
			warten_auf 120 bestaetigt || schlecht "Nach dem Neustart steht der Merker „unbestätigt“ nach 120 s noch da"
			cmp -s "${ARBEIT}/neu/VERSION" "${WURZEL}/opt/zepobox/VERSION" || schlecht "Nach dem Neustart läuft nicht mehr die neue Version"
		fi
		! unbestaetigt || schlecht "Nach einem guten Update steht der Merker „unbestätigt“ noch da"
		drin test -s /run/zepobox/gesund || schlecht "Die neue Version hat nicht „gesund“ gemeldet"
		behalten "Nach dem Update"
		leiser_start "Nach dem Update"
		aus_etc "Nach dem Update" "${ARBEIT}/neu/install.sh"
		! gemerkte_null || schlecht "Nach dem Update steht die gemerkte 0 noch da"
		nicht_zu_laut "Nach dem Update, vorher stumm"
		neu_starten
		gesund || schlecht "Nach Update und Neustart nicht gesund"
		behalten "Nach Update und Neustart"
		leiser_start "Nach Update und Neustart"
		aus_etc "Nach Update und Neustart" "${ARBEIT}/neu/install.sh"
		nicht_zu_laut "Nach Update und Neustart, vorher stumm"
		frueher 'nach dem Stellen: bestätigt' || schlecht "Der vorige Start steht nicht im Protokoll"
		radio
		diagnose "bis hierher"
		startseite_ruhig "Nach Update und Neustart"

		sage "Update auf ein kaputtes Paket: Die vorige Version kommt zurück"
		kaputt "$2"
		echo 0123456789abcdef > "${ARBEIT}/kaputt/VERSION"
		tar -czf "${ARBEIT}/kaputt.tar.gz" -C "${ARBEIT}/kaputt" .
		aktualisieren "${ARBEIT}/kaputt.tar.gz" dev-9.9.9
		[ "$(wort update-ergebnis)" = zurueck ] || schlecht "Kaputtes Update: Ergebnis „$(wort update-ergebnis)“ statt „zurueck“"
		cmp -s "${ARBEIT}/neu/VERSION" "${WURZEL}/opt/zepobox/VERSION" || schlecht "Die vorige Version ist nicht zurück"
		warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Nach dem kaputten Update antwortet die Eltern-App nicht"
		behalten "Nach dem kaputten Update"
		leiser_start "Nach dem kaputten Update"
		frueher 'erster Ton: mpv, gestellt' || schlecht "Der erste Ton des vorigen Starts steht nicht im Protokoll"
		radio
		diagnose "nach dem kaputten Update" UPDATE_FEHLER=1
		startseite_ruhig "Nach dem kaputten Update"

		sage "Kern tot gleich nach dem Start, die Eltern-App antwortet: Die vorige Version kommt zurück"
		ohne_kern "$2" 0123456789abcde1 "${ARBEIT}/ohnekern.tar.gz"
		aktualisieren "${ARBEIT}/ohnekern.tar.gz" dev-9.9.10
		[ "$(wort update-ergebnis)" = zurueck ] || schlecht "Kern tot: Ergebnis „$(wort update-ergebnis)“ statt „zurueck“"
		cmp -s "${ARBEIT}/neu/VERSION" "${WURZEL}/opt/zepobox/VERSION" || schlecht "Kern tot: Die vorige Version ist nicht zurück"
		! unbestaetigt || schlecht "Kern tot: Der Merker steht noch da"
		gesund || schlecht "Kern tot: danach nicht gesund"

		sage "Neustart mitten in der Prüfung, danach zweiter Start: Die vorige Version kommt zurück"
		ohne_kern "$2" 0123456789abcde2 "${ARBEIT}/ohnekern2.tar.gz"
		github_hier "${ARBEIT}/ohnekern2.tar.gz"
		sitzung
		hol -o /dev/null -d '{"channel":"tag","name":"dev-9.9.11"}' "${SEITE}/api/update" || schlecht "Die Eltern-App startet das Update nicht"
		warten_auf 300 laeuft_ohne_kern 0123456789abcde2 || schlecht "Das Paket ohne Kern kommt nicht zum Laufen"
		unbestaetigt || schlecht "Während der Prüfung fehlt der Merker"
		neu_starten
		warten_auf 260 ein_start_gezaehlt || schlecht "Der erste Start ohne „gesund“ wird nicht gezählt"
		[ "$(wort VERSION)" = 0123456789abcde2 ] || schlecht "Schon beim ersten Start zurück"
		neu_starten
		warten_auf 300 wieder_da "$(cat "${ARBEIT}/neu/VERSION")" || schlecht "Beim zweiten Start kommt die vorige Version nicht zurück: $(wort VERSION)"
		gesund || schlecht "Nach dem zweiten Start nicht gesund"
		behalten "Nach dem Rückweg beim Start"
		# (beide Rückwege stehen im Bericht, je einmal; sonst zählte die nächste Prüfung sie mit)
		diagnose "nach den beiden Rückwegen" UPDATE_FEHLER=2
		hinweis "Update" < "${ARBEIT}/gemessen.txt"
		;;
	erstes) # Paket Name der installierten Version
		# Startet die Box beim Update neu, prüft niemand die neue Version: Ein Update darf die Boot-Einstellungen nicht ändern
		sage "Erstes Update nach der Installation, kaputtes Paket: Die vorige Version kommt zurück"
		stumm_merken
		mkdir -p "${ARBEIT}/boot"
		cp "${WURZEL}/boot/firmware/config.txt" "${WURZEL}/boot/firmware/cmdline.txt" "${ARBEIT}/boot/"
		an=$(drin systemctl show -p UserspaceTimestampMonotonic --value)
		alt=$(wort VERSION)
		merken
		cp "${WURZEL}/opt/zepobox/update.sh" "${ARBEIT}/update-davor.sh" # (es führt dieses Update aus)
		kaputt "$2"
		echo 0123456789abcdef > "${ARBEIT}/kaputt/VERSION"
		tar -czf "${ARBEIT}/kaputt.tar.gz" -C "${ARBEIT}/kaputt" .
		aktualisieren "${ARBEIT}/kaputt.tar.gz" dev-9.9.9
		[ -n "${an}" ] && [ "${an}" = "$(drin systemctl show -p UserspaceTimestampMonotonic --value)" ] || schlecht "Das Update startet die Box neu, niemand prüft die neue Version"
		for f in config.txt cmdline.txt; do
			cmp -s "${ARBEIT}/boot/${f}" "${WURZEL}/boot/firmware/${f}" || schlecht "Das Update ändert ${f}: $(diff "${ARBEIT}/boot/${f}" "${WURZEL}/boot/firmware/${f}" | tr '\n' ' ' | cut -c1-300)"
		done
		[ "$(wort update-ergebnis)" = zurueck ] || schlecht "Kaputtes erstes Update: Ergebnis „$(wort update-ergebnis)“ statt „zurueck“"
		[ -n "${alt}" ] && [ "$(wort VERSION)" = "${alt}" ] || schlecht "Kaputtes erstes Update: Es läuft $(wort VERSION) statt ${alt}"
		warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Danach antwortet die Eltern-App nicht"
		echo "Erstes Update: kein Neustart der Box, die vorige Version kam zurück" | tee -a "${ARBEIT}/gemessen.txt"
		behalten "Nach dem kaputten ersten Update"
		leiser_start "Nach dem kaputten ersten Update"
		nicht_zu_laut "Nach dem kaputten ersten Update, vorher stumm"
		radio
		# Hier kehrt noch die alte Version zurück, mit ihrem update.sh. Startet systemd dabei gerade neu, meldet sie einen Absturz,
		# den es nicht gab (siehe „rueckkehr“, seither behoben). Fällt weg, sobald keine Box mehr von diesen drei aus aktualisiert
		case "${3:-}" in
			dev-0.0.16 | dev-0.0.17 | dev-0.0.18) diagnose "nach dem kaputten ersten Update" UPDATE_FEHLER=1 'UNSAUBER_BEENDET<=1' ;;
			*) diagnose "nach dem kaputten ersten Update" UPDATE_FEHLER=1 ;;
		esac
		# Kannte das alte update.sh den Merker nicht, liegt er noch. Beim nächsten Einschalten fällt er gleich, die vorige
		# Version läuft weiter, und die kaputte bleibt vermerkt
		if kennt_merker "${ARBEIT}/update-davor.sh"; then
			uebersprungen "Merker nach dem kaputten ersten Update, Neustart" "das update.sh der bisherigen Version den Merker schon kennt"
		else
			[ "$(wort unbestaetigt)" = 0 ] || schlecht "Nach dem kaputten ersten Update steht im Merker „$(wort unbestaetigt)“ statt 0"
			neu_starten
			warten_auf 120 bestaetigt || schlecht "Nach dem Neustart steht der Merker „unbestätigt“ nach 120 s noch da"
			gesund || schlecht "Nach dem kaputten ersten Update und Neustart nicht gesund"
			[ "$(wort VERSION)" = "${alt}" ] || schlecht "Nach dem Neustart läuft $(wort VERSION) statt ${alt}"
			[ "$(wort VERSION.fehlerhaft)" = 0123456789abcdef ] || schlecht "Als fehlerhaft vermerkt ist „$(wort VERSION.fehlerhaft)“ statt des kaputten Pakets"
			radio
		fi
		! grep -q 'Bekannt und hier erlaubt' "${ARBEIT}/diagnose.txt" || echo "::warning::Nach dem kaputten ersten Update: $(cat "${ARBEIT}/diagnose.txt")"
		;;
	rueckweg)
		alt=$(kennung "$3") || { echo "${alt}"; exit 1; }
		# Wie auf den Boxen der Kinder: erst die bisherige Version, von ihr aus das Update
		sage "Ausgangslage: $4, darauf das Update"
		aktualisieren "$3" "$4"
		[ "$(wort VERSION)" = "${alt}" ] || schlecht "Ausgangslage: Es läuft $(wort VERSION) statt ${alt}"
		# (geschrieben wie von der bisherigen Version, die nur eine Sperre für alles kennt)
		gesperrt_bis=$(($(date +%s) + 6 * 3600))
		drin systemctl stop zepobox.service
		printf '{"until":%s}' "${gesperrt_bis}" > "${WURZEL}/var/lib/zepobox/spotify-sperre.json"
		drin chown zepobox:zepobox /var/lib/zepobox/spotify-sperre.json
		drin systemctl start zepobox.service
		gesund || schlecht "Mit der Spotify-Sperre nicht gesund"
		sperre_gilt "${gesperrt_bis}" "Vor dem Update"
		aktualisieren "$2" dev-9.9.8
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Das Update ist nicht gelungen: $(wort update-ergebnis)"
		[ "$(wort VERSION.vorher)" = "${alt}" ] || schlecht "Die Box merkt sich nicht, was davor lief: $(wort VERSION.vorher)"
		gesund || schlecht "Nach dem Update nicht gesund"
		sperre_gilt "${gesperrt_bis}" "Nach dem Update"
		neu_starten
		gesund || schlecht "Nach Update und Neustart nicht gesund"
		sperre_gilt "${gesperrt_bis}" "Nach Update und Neustart"
		sage "Die neue Version schreibt Daten"
		neues_eintragen
		merken
		behalten "In der neuen Version geändert" geaendert

		sage "Zurück zur vorigen Version, wie Eltern es tun: Liste, Knopf, Rückfrage"
		# Die Liste der Versionen kommt sonst von api.github.com (begrenzt auf 60 Anfragen je Stunde): auch das übernimmt dieser Rechner
		# (mit ganzem Pfad: systemd startet ihn in einem anderen Ordner)
		github_hier "$2" "$(realpath "$3")" "$4" "${alt}"
		warten_auf 10 curl -skf -o /dev/null https://127.0.0.1:9443/repos/ || schlecht "Der Ersatz für GitHub läuft nicht"
		iptables -t nat -A OUTPUT -p tcp -d 127.0.0.2 --dport 443 -j REDIRECT --to-ports 9443
		echo '127.0.0.2 api.github.com' >> "${WURZEL}/etc/hosts"
		cp "${ARBEIT}/github.pem" "${WURZEL}/usr/local/share/ca-certificates/testbox.crt"
		drin update-ca-certificates > /dev/null
		drin systemctl stop zepobox.service
		python3 "${HIER}/daten.py" spotify "${WURZEL}/var/lib/zepobox" "${WURZEL}/var/cache/zepobox"
		drin chown -R zepobox:zepobox /var/lib/zepobox /var/cache/zepobox
		drin systemctl start zepobox.service
		gesund || schlecht "Vor dem Rückweg nicht gesund"
		spotify_da neu "In der neuen Version"
		teile=$(angefangen)
		startseite=$(startseite_stand) || schlecht "Vor dem Rückweg ist der Stand der Startseite nicht zu lesen"
		kennung_vorher=$(startseite_kennung)
		cp "${WURZEL}/var/lib/zepobox/startseite-stand.json" "${ARBEIT}/startseite-vorher.json"
		rm -f "${WURZEL}/opt/zepobox/update-ergebnis"
		(cd "${HIER}/../e2e" && BASE="${SEITE}" ANMELDUNG=$(cat "${ARBEIT}/anmeldung") ZURUECK="$4" node ../testbox/rueckweg.mjs) || schlecht "Eltern kommen über die Update-Seite nicht zurück"
		abwarten "$3" "$4"
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Der Rückweg ist nicht gelungen: $(wort update-ergebnis)"
		[ "$(wort VERSION)" = "${alt}" ] || schlecht "Nach dem Rückweg läuft $(wort VERSION) statt ${alt}"
		gesund || schlecht "Nach dem Rückweg nicht gesund"
		behalten "Nach dem Rückweg zu $4" geaendert
		spotify_da alt "Nach dem Rückweg zu $4"
		# (die vorige Version kennt die neuen Zeilen vielleicht nicht, stolpern darf sie darüber nicht)
		drin /opt/zepobox/zepobox --diagnose-auswerten /var/lib/zepobox/diagnose --ausgabe /root/alt.md > /dev/null || schlecht "Nach dem Rückweg scheitert die Auswertung der Diagnose"
		echo "Auswertung nach dem Rückweg: $(grep verworfen "${WURZEL}/root/alt.md")" | tee -a "${ARBEIT}/gemessen.txt"
		echo "Kennung im Stand der Startseite: vorher ${kennung_vorher}, nachher $(startseite_kennung)" | tee -a "${ARBEIT}/gemessen.txt"
		cp "${WURZEL}/var/lib/zepobox/startseite-stand.json" "${ARBEIT}/startseite-nachher.json"
		[ "${startseite}" = "$(startseite_stand)" ] || schlecht "Nach dem Rückweg ist der Stand der Startseite weg oder anders"
		[ "$(startseite_kennung)" = "${alt}" ] || schlecht "Nach dem Rückweg trägt der Stand der Startseite nicht die Kennung ${alt}"
		# Gegenprobe: Fehlt nur ein Eintrag, muss der Vergleich anschlagen
		python3 -c 'import json, sys
s = json.load(open(sys.argv[1]))
s["da"].pop(next(iter(s["da"])))
json.dump(s, open(sys.argv[2], "w"))' "${ARBEIT}/startseite-nachher.json" "${ARBEIT}/startseite-luecke.json"
		[ "${startseite}" != "$(startseite_stand "${ARBEIT}/startseite-luecke.json")" ] || schlecht "Gegenprobe: Ein fehlender Eintrag der Startseite fällt nicht auf"
		echo "Gegenprobe, ein Eintrag der Startseite entfernt: fällt auf" | tee -a "${ARBEIT}/gemessen.txt"
		radio
		# Der Hörstand steht nicht nur in der Datei, die alte Version macht auch dort weiter
		bis=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["resume"]["testpodcast"]["position_ms"])' "${ARBEIT}/vorher/state.json")
		folge_spielen
		sleep 3
		ab=$(stelle)
		[ "${ab}" -ge $((bis - 6000)) ] && [ "${ab}" -le $((bis + 60000)) ] || schlecht "Nach dem Rückweg beginnt die Folge bei ${ab} ms statt bei ${bis} ms"
		erwarte ton "Folge nach dem Rückweg, weiter ab ${bis} ms (jetzt ${ab} ms)"
		hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
		sleep 2
		drin systemctl restart zepobox.service
		gesund || schlecht "Nach der Folge nicht gesund"
		merken
		sage "Und wieder vor: Die nächsten Prüfungen gelten der neuen Version"
		aktualisieren "$2" dev-9.9.8
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Das Update nach dem Rückweg ist nicht gelungen: $(wort update-ergebnis)"
		gesund || schlecht "Nach dem zweiten Update nicht gesund"
		behalten "Nach Rückweg und neuem Update" geaendert
		spotify_da wieder "Nach Rückweg und neuem Update"
		startseite_ruhig "Nach Rückweg und neuem Update"
		[ "${teile}" = "$(angefangen)" ] || schlecht "Die angefangenen Listen sind nicht mehr da oder verändert"
		hinweis "Rückweg" < "${ARBEIT}/gemessen.txt"
		;;
	dauer)
		sage "Drei Minuten ohne Neustart und ohne unbekannte Meldung"
		warten_auf 200 drin /bin/sh -c '[ $(($(date +%s) - $(date -d "$(systemctl show -p ExecMainStartTimestamp --value zepobox)" +%s))) -ge 180 ]' || schlecht "Die Box läuft keine drei Minuten durch"
		gesund || schlecht "Nach drei Minuten nicht gesund"
		unbekanntes > "${ARBEIT}/unbekannt.txt" || true
		[ ! -s "${ARBEIT}/unbekannt.txt" ] || { hinweis "Unbekannte Meldungen" < "${ARBEIT}/unbekannt.txt"; schlecht "Unbekannte Meldungen im Protokoll der Box"; }
		;;
	sender)
		sitzung
		sage "Radio: Verbindung reißt ab"
		spielen
		n=$(verbunden radio)
		sender abreissen > /dev/null
		warten_auf 30 mehr_als radio "${n}" || schlecht "Nach dem Abriss verbindet das Radio nicht neu"
		warten_auf 30 zustand playing || schlecht "Nach dem Abriss spielt das Radio nicht weiter"
		sleep 2
		erwarte ton "Radio nach dem Abriss"

		sage "Radio: Sender tot"
		sender aus > /dev/null
		sender abreissen > /dev/null
		warten_auf 60 gemeldet || schlecht "Der tote Sender wird nicht gemeldet"
		sleep 1
		! zustand playing || schlecht "Die Box zeigt „spielt“, obwohl der Sender tot ist"
		# (erst sagt sie dem Kind, dass es nicht geht. Das ist auch Ton, aber nicht der des Senders)
		echo "Sender tot, gleich danach: $(messen)" | tee -a "${ARBEIT}/gemessen.txt"
		sleep 12
		erwarte still "Sender tot, nach der Ansage"
		sender an > /dev/null
		spielen
		sleep 2
		erwarte ton "Sender wieder da"

		sage "Folge eines Podcasts"
		folge=$(hol "${SEITE}/api/episodes?id=testpodcast" | python3 -c 'import json,sys; print(json.load(sys.stdin)["episodes"][0]["id"])')
		hol -o /dev/null -d '{"id":"testpodcast","episode":"'"${folge}"'","action":"play"}' "${SEITE}/api/episodes" || schlecht "Die Folge startet nicht"
		warten_auf 40 zustand playing || schlecht "Die Folge spielt nicht: $(hol "${SEITE}/api/state")"
		sleep 12
		erwarte ton "Folge läuft"
		hol -o /dev/null -d '{"action":"toggle"}' "${SEITE}/api/control"
		sleep 3
		erwarte still "Folge, Pause"
		hol -o /dev/null -d '{"action":"toggle"}' "${SEITE}/api/control"
		warten_auf 30 zustand playing || schlecht "Die Folge spielt nach der Pause nicht weiter"
		sleep 2
		erwarte ton "Folge, weiter"
		vor=$(stelle)
		n=$(verbunden folge)
		sender abreissen > /dev/null
		warten_auf 40 mehr_als folge "${n}" || schlecht "Nach dem Abriss verbindet die Folge nicht neu"
		warten_auf 30 zustand playing || schlecht "Nach dem Abriss spielt die Folge nicht weiter"
		sleep 3
		erwarte ton "Folge nach dem Abriss"
		nach=$(stelle)
		[ "${nach}" -ge $((vor - 6000)) ] && [ "${nach}" -le $((vor + 90000)) ] || schlecht "Die Folge hat ihre Stelle verloren: vorher ${vor} ms, danach ${nach} ms"
		echo "Stelle der Folge: vor dem Abriss ${vor} ms, danach ${nach} ms" | tee -a "${ARBEIT}/gemessen.txt"
		hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
		sleep 2
		erwarte still "Folge, Stopp"
		# (sauber beenden: So schreibt sie auf, was noch im Speicher steht)
		drin systemctl restart zepobox.service
		gesund || schlecht "Danach nicht gesund"
		diagnose "nach dem toten Sender" WIEDERGABE_FEHLER=1 STOPP_UNERWARTET=1
		hinweis "Radio und Folge" < "${ARBEIT}/gemessen.txt"
		;;
	kaltstart)
		sage "Langsamer Start: Radio angetippt, bevor mpv bereit ist"
		printf '[Service]\nCPUQuota=15%%\n' > "${WURZEL}/etc/systemd/system/zepobox.service.d/langsam.conf"
		drin systemctl daemon-reload
		drin systemctl restart zepobox.service
		warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Gebremst startet die Eltern-App nicht"
		sitzung
		hol -d '{"action":"play","id":"testradio"}' "${SEITE}/api/control" > /dev/null || schlecht "Radio startet nicht"
		frueh=ja
		! steht_in protokoll_seit_start 'mpv bereit' || frueh=nein
		# (seit mpv erst zum Abspielen startet, ist das jedes Mal so. Ältere Versionen starten es gleich)
		warten_auf 90 zustand playing || schlecht "Zu früh angetippt: Das Radio spielt nie"
		sleep 3
		rm "${WURZEL}/etc/systemd/system/zepobox.service.d/langsam.conf"
		drin systemctl daemon-reload
		sleep 2
		erwarte ton "Radio nach langsamem Start (vor mpv angetippt: ${frueh})"
		[ "${frueh}" = ja ] || uebersprungen "Langsamer Start: angetippt, bevor mpv bereit ist" "mpv schon bereit war"
		drin systemctl restart zepobox.service
		gesund || schlecht "Nach dem langsamen Start nicht gesund"
		diagnose "nach dem langsamen Start"
		grep 'langsame[mn] Start' "${ARBEIT}/gemessen.txt" | hinweis "Langsamer Start"
		;;
	abspieler)
		sage "Nach dem Einschalten läuft kein mpv, der erste Podcast startet es"
		frisch
		als_erstes folge_spielen "Podcast als Erstes nach dem Einschalten"
		sleep 20
		hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
		sleep 3
		sage "Weiterhören nach dem nächsten Einschalten"
		frisch
		bis=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["resume"]["testpodcast"]["position_ms"])' "${WURZEL}/var/lib/zepobox/state.json")
		[ "${bis}" -ge 15000 ] || schlecht "Die Stelle der Folge ist nicht gemerkt (${bis} ms)"
		als_erstes folge_spielen "Weiterhören als Erstes nach dem Einschalten"
		ab=$(stelle)
		[ "${ab}" -ge $((bis - 6000)) ] && [ "${ab}" -le $((bis + 60000)) ] || schlecht "Weiterhören beginnt bei ${ab} ms statt bei ${bis} ms"
		echo "Weiterhören: gemerkt ${bis} ms, jetzt ${ab} ms" | tee -a "${ARBEIT}/gemessen.txt"
		sage "Radio als Erstes nach dem Einschalten"
		frisch
		als_erstes spielen "Radio als Erstes nach dem Einschalten"
		hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
		sage "Zehn Minuten Ruhe: mpv endet, vorher nicht"
		sleep 540
		mpv_ist da || schlecht "mpv endet schon vor zehn Minuten Ruhe"
		warten_auf 150 mpv_ist weg || schlecht "mpv läuft nach zehn Minuten Ruhe weiter"
		steht_in protokoll_seit_start 'mpv beendet, bis wieder etwas zu spielen ist' || schlecht "mpv ist weg, aber nicht mit Absicht beendet"
		erwarte still "Zehn Minuten Ruhe, mpv beendet"
		als_erstes spielen "Radio nach zehn Minuten Ruhe"
		als_erstes folge_spielen "Gleich danach der Podcast"
		hol -o /dev/null -d '{"action":"stop"}' "${SEITE}/api/control"
		sleep 2
		erwarte still "Stopp danach"
		drin systemctl restart zepobox.service
		gesund || schlecht "Danach nicht gesund"
		# (ein mpv, das mit Absicht endet, ist kein Absturz)
		diagnose "mpv nach Bedarf"
		unbekanntes > "${ARBEIT}/unbekannt.txt" || true
		[ ! -s "${ARBEIT}/unbekannt.txt" ] || { hinweis "Unbekannte Meldungen" < "${ARBEIT}/unbekannt.txt"; schlecht "Unbekannte Meldungen im Protokoll der Box"; }
		hinweis "mpv nach Bedarf" < "${ARBEIT}/gemessen.txt"
		;;
	speicher) # Paket der bisherigen Version, neues Paket, Name der bisherigen
		# Nur ein Vergleich: Weder mehr Speicher noch eine Messung, die nicht klappt, halten ein Update auf
		schlecht() { echo "::warning::Arbeitsspeicher: $*"; exit 1; }
		trap '[ $? = 0 ] || uebersprungen "Arbeitsspeicher im Vergleich" "die Messung nicht gelang (wird nie rot)"; exit 0' EXIT
		sage "Arbeitsspeicher: bisherige und neue Version"
		drin systemctl stop zepobox.service
		mkdir -p "${ARBEIT}/speicher"
		cp -a "${WURZEL}/var/lib/zepobox" "${ARBEIT}/speicher/lib"
		cp -a "${WURZEL}/var/cache/zepobox" "${ARBEIT}/speicher/cache"
		python3 "${HIER}/daten.py" gross "${ARBEIT}/speicher/lib" "${RADIO}"
		chown -R --reference="${WURZEL}/var/lib/zepobox" "${ARBEIT}/speicher/lib"
		speicher_von "$2" | tee "${ARBEIT}/speicher/alt.txt"
		speicher_von "$3" | tee "${ARBEIT}/speicher/neu.txt"
		# shellcheck disable=SC2046
		speicher_tabelle "$4" $(cat "${ARBEIT}/speicher/alt.txt" "${ARBEIT}/speicher/neu.txt") > "${ARBEIT}/speicher/tabelle.txt"
		! grep -q 'MEHR$' "${ARBEIT}/speicher/tabelle.txt" || echo "::warning::Arbeitsspeicher: Die neue Version braucht deutlich mehr als $4: $(grep 'MEHR$' "${ARBEIT}/speicher/tabelle.txt" | tr '\n' ';')"
		{
			cat "${ARBEIT}/speicher/tabelle.txt"
			echo "Nur zum Vergleichen: Spotify-Player, Grafik am Display und das Betriebssystem der Box fehlen hier, die Bibliothek ist erfunden (153 Einträge mit Bildern). Was eine Box insgesamt braucht, zeigt das nicht."
		} | hinweis "Arbeitsspeicher"
		;;
	rueckkehr) # Ordner mit update.sh
		# Von einem kaputten Update kehrt die Box selbst zurück. Trifft das mit einem Neustart durch systemd zusammen, darf die
		# Diagnose keinen Absturz melden: Hier startet systemd fast ohne Pause, und der Tausch dauert verschieden lang
		mkdir -p "${WURZEL}/etc/systemd/system/zepobox.service.d"
		printf '[Unit]\nStartLimitIntervalSec=0\n[Service]\nRestartSec=20ms\n' > "${WURZEL}/etc/systemd/system/zepobox.service.d/test.conf"
		sed -n '/^zurueck() {/,/^}/p' "$2/update.sh" > "${WURZEL}/root/zurueck.sh"
		grep -q 'zepobox.vorher' "${WURZEL}/root/zurueck.sh" || schlecht "update.sh: die Rückkehr ist nicht zu finden"
		cat > "${WURZEL}/root/rueckkehr.sh" <<-'ENDE'
			set -euo pipefail
			ZIEL=/opt/zepobox
			source /root/zurueck.sh
			# (nach dem Tausch des Programms vergeht etwas Zeit)
			WARTE=$1
			mv() { command mv "$@"; sleep "${WARTE}"; }
			cp -p "${ZIEL}/zepobox.gut" "${ZIEL}/zepobox.vorher"
			printf '%b' "$2" > "${ZIEL}/zepobox.neu"; chmod 755 "${ZIEL}/zepobox.neu"; command mv -f "${ZIEL}/zepobox.neu" "${ZIEL}/zepobox"
			systemctl restart zepobox.service || true
			sleep 0.3
			rm -f /var/lib/zepobox/diagnose/laeuft
			zurueck
		ENDE
		drin systemctl daemon-reload
		cp -p "${WURZEL}/opt/zepobox/zepobox" "${WURZEL}/opt/zepobox/zepobox.gut"
		# (vor jedem Update merkt sich update.sh die Kennung)
		cp -p "${WURZEL}/opt/zepobox/VERSION" "${WURZEL}/opt/zepobox/VERSION.vorher"
		absturzmeldungen() { { grep -rhoF UNSAUBER_BEENDET "${WURZEL}/var/lib/zepobox/diagnose" || true; } | wc -l; }
		for ms in 000 010 020 030 040 050 060 070 080 090 100 120 140 160 180 200; do
			drin systemctl stop zepobox.service
			vorher=$(absturzmeldungen)
			drin /bin/bash /root/rueckkehr.sh "0.${ms}" '#!/bin/sh\nexit 1\n' >&2 || { echo "Tausch dauert ${ms} ms: die Rückkehr brach ab"; break; }
			sleep 4
			drin systemctl stop zepobox.service
			neu=$(($(absturzmeldungen) - vorher))
			echo "Tausch dauert ${ms} ms: ${neu} Absturzmeldungen"
		done | tee "${ARBEIT}/rueckkehr.txt"
		falsch=$(grep -vc ' 0 Absturzmeldungen$' "${ARBEIT}/rueckkehr.txt" || true)
		[ "$(wc -l < "${ARBEIT}/rueckkehr.txt")" = 16 ] || schlecht "Rückkehr: nicht alles geprüft"
		# Eine Version, die sich nicht beenden lässt, hält die Rückkehr nicht auf
		drin /bin/bash /root/rueckkehr.sh 0 '#!/bin/bash\ntrap "" TERM\nwhile :; do sleep 1; done\n'
		warten_auf 30 curl -sf -o /dev/null "${SEITE}/" || schlecht "Rückkehr: Nach einer hängenden Version läuft die vorige nicht"
		echo "Nach einer Version, die sich nicht beenden lässt: Die vorige läuft (${SECONDS} s)" >> "${ARBEIT}/rueckkehr.txt"
		hinweis "Rückkehr" < "${ARBEIT}/rueckkehr.txt"
		rm -r "${WURZEL}/etc/systemd/system/zepobox.service.d" "${WURZEL}/opt/zepobox/zepobox.gut"
		drin systemctl daemon-reload
		neu_starten
		[ "${falsch}" = 0 ] || schlecht "Nach der Rückkehr von einem kaputten Update meldet die Diagnose einen Absturz, den es nicht gab (${falsch} von 16)"
		;;
	absturz)
		sage "Absturz mitten im Spielen"
		spielen
		alt=$(startzeit)
		mpv=$(drin pgrep -x mpv | tr '\n' ' ')
		[ -n "${mpv}" ] || schlecht "Kein mpv, obwohl das Radio spielt"
		abstuerzen
		warten_auf 40 neu_da "${alt}" || schlecht "Nach dem Absturz startet die Box nicht neu"
		for p in ${mpv}; do
			! drin kill -0 "${p}" 2> /dev/null || schlecht "Der alte Abspieler (${p}) läuft nach dem Absturz weiter"
		done
		sleep 3
		erwarte still "Nach dem Absturz"
		python3 "${HIER}/daten.py" vergleichen "${WURZEL}/var/lib/zepobox" "${WURZEL}/var/lib/zepobox" || schlecht "Nach dem Absturz fehlen Daten"
		spielen
		sleep 2
		erwarte ton "Radio nach dem Absturz"
		echo "Absturz: Neustart durch systemd, alter Abspieler beendet (Soloist läuft hier ohne Schlüssel nicht)" | tee -a "${ARBEIT}/gemessen.txt"

		sage "Gegenprobe: ohne Restart= darf das nicht gelingen"
		printf '[Service]\nRestart=no\n' > "${WURZEL}/etc/systemd/system/zepobox.service.d/ohne-neustart.conf"
		drin systemctl daemon-reload
		alt=$(startzeit)
		abstuerzen
		! warten_auf 25 neu_da "${alt}" || schlecht "Der Absturz-Test fällt ohne Restart= nicht auf"
		rm "${WURZEL}/etc/systemd/system/zepobox.service.d/ohne-neustart.conf"
		drin systemctl daemon-reload
		drin systemctl start zepobox.service
		gesund || schlecht "Nach dem Absturz-Test nicht gesund"
		# (sauber beenden: So schreibt sie auf, was noch im Speicher steht)
		drin systemctl restart zepobox.service
		gesund || schlecht "Nach dem letzten Neustart nicht gesund"
		diagnose "nach zwei Abstürzen" UNSAUBER_BEENDET=2
		drin /opt/zepobox/zepobox --diagnose-auswerten /var/lib/zepobox/diagnose --ausgabe /root/bericht.md
		grep -q ', 0 verworfen' "${WURZEL}/root/bericht.md" || schlecht "Die Auswertung versteht Zeilen der Diagnose nicht: $(grep verworfen "${WURZEL}/root/bericht.md")"
		hinweis "Absturz" < "${ARBEIT}/gemessen.txt"
		;;
	schutz)
		sage "Schutz der Kinder: Lautstärke, Tageslimit, Ruhezeit"
		: > "${ARBEIT}/schutz.txt"
		# (ab hier misst der stumme Ausgang so laut, wie es am Lautsprecher wäre)
		sed -i 's/monitor.channel-volumes = false/monitor.channel-volumes = true/' "${WURZEL}/var/lib/zepobox/.config/pipewire/pipewire.conf.d/testton.conf"
		neu_starten
		gesund || schlecht "Nach dem Neustart nicht gesund"
		# Die Grenze dieser Box: Der volle Ton hat rund 7600 (gemessen), PipeWire rechnet 40 % als 0,4 hoch 3
		HOECHSTENS=$((7600 * 64 / 1000 * 11 / 10))
		sitzung
		hol -o /dev/null -X PUT -d '{"volume_max":40}' "${SEITE}/api/settings" || schlecht "Die Grenze lässt sich nicht einstellen"
		spielen
		! lauter_als_erlaubt "Vorher" || schlecht "Die Lautstärke geht über die Grenze"
		sperren limit
		umbenannt "$2" abcdef1 "${ARBEIT}/anders.tar.gz"
		aktualisieren "${ARBEIT}/anders.tar.gz" dev-9.9.7
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Das Update ist nicht gelungen: $(wort update-ergebnis)"
		gesund || schlecht "Nach dem Update nicht gesund"
		gesperrt "Tageslimit erreicht, nach dem Update"
		freigeben
		spielen
		! lauter_als_erlaubt "Nach dem Update" || schlecht "Nach dem Update geht die Lautstärke über die Grenze"
		erster_ton
		gesund || schlecht "Nach dem ersten Ton nicht gesund"

		sperren ruhe
		kaputt "$2"
		echo 0123456789abcdef > "${ARBEIT}/kaputt/VERSION"
		tar -czf "${ARBEIT}/kaputt.tar.gz" -C "${ARBEIT}/kaputt" .
		aktualisieren "${ARBEIT}/kaputt.tar.gz" dev-9.9.9
		[ "$(wort update-ergebnis)" = zurueck ] || schlecht "Kaputtes Update: Ergebnis „$(wort update-ergebnis)“ statt „zurueck“"
		warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Nach der Rückkehr antwortet die Eltern-App nicht"
		sleep 5
		gesperrt "Ruhezeit, nach der Rückkehr"
		freigeben
		spielen
		! lauter_als_erlaubt "Nach der Rückkehr" || schlecht "Nach der Rückkehr geht die Lautstärke über die Grenze"

		alt=$(startzeit)
		abstuerzen
		warten_auf 40 neu_da "${alt}" || schlecht "Nach dem Absturz startet die Box nicht neu"
		spielen
		! lauter_als_erlaubt "Nach dem Absturz" || schlecht "Nach dem Absturz geht die Lautstärke über die Grenze"
		sperren ruhe
		alt=$(startzeit)
		abstuerzen
		warten_auf 40 neu_da "${alt}" || schlecht "Nach dem Absturz startet die Box nicht neu"
		sleep 5
		gesperrt "Ruhezeit, nach dem Absturz"
		freigeben

		sage "Gegenprobe: Mit höherer Grenze muss die Messung anschlagen"
		sitzung
		hol -o /dev/null -X PUT -d '{"volume_max":80}' "${SEITE}/api/settings"
		spielen
		lauter_als_erlaubt "Gegenprobe, Grenze 80 statt 40" || schlecht "Zu laut fällt nicht auf"
		hinweis "Schutz der Kinder" < "${ARBEIT}/schutz.txt"
		;;
	pakete)
		vor=$(paketstand)
		# (eine leere Liste wäre immer „unverändert“)
		[ "$(grep -cE '^[a-z0-9.-]+ [0-9]' <<< "${vor}")" = 6 ] || schlecht "Die Programme des Systems sind nicht zu lesen: ${vor}"
		echo "${vor}" | hinweis "Programme des Systems (Debian; auf der Box: Raspberry Pi OS)"
		sage "Es fehlt nur die Firmware für WLAN-Sticks, Quellen weg: eine Warnung, das Update gelingt"
		# (Debian hat sie in den üblichen Quellen nicht, sie fehlt hier also von selbst)
		quellen weg
		umbenannt "$2" abcdef1 "${ARBEIT}/anders.tar.gz"
		aktualisieren "${ARBEIT}/anders.tar.gz" dev-9.9.7
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Ohne Firmware für WLAN-Sticks gelingt das Update nicht: $(wort update-ergebnis)"
		steht_in dieses_update 'Firmware für WLAN-Sticks nicht verfügbar' || schlecht "Die Warnung zur Firmware fehlt"
		[ "$(paketstand)" = "${vor}" ] || schlecht "Das Update hat Programme des Systems verändert"

		sage "Nichts fehlt, Quellen weg: Das Update gelingt, die Programme des Systems bleiben"
		for p in firmware-realtek firmware-misc-nonfree firmware-atheros; do
			# (leere Pakete mit diesen Namen)
			mkdir -p "${WURZEL}/root/leer/DEBIAN"
			printf 'Package: %s\nVersion: 1\nArchitecture: all\nMaintainer: Testbox <test@example.org>\nDescription: leer\n' "${p}" > "${WURZEL}/root/leer/DEBIAN/control"
			drin dpkg-deb --build /root/leer /root/leer.deb > /dev/null
			drin dpkg --install /root/leer.deb > /dev/null
		done
		umbenannt "$2" abcdef2 "${ARBEIT}/anders.tar.gz"
		aktualisieren "${ARBEIT}/anders.tar.gz" dev-9.9.6
		[ "$(wort update-ergebnis)" = ok ] || { update_protokoll | hinweis "Protokoll des Updates"; schlecht "Ohne Paketquellen gelingt das Update nicht: $(wort update-ergebnis)"; }
		! steht_in dieses_update 'Firmware für WLAN-Sticks\|Es fehlen' || schlecht "Es fehlt nichts, trotzdem sucht das Update nach Paketen"
		[ "$(paketstand)" = "${vor}" ] || schlecht "Das Update hat Programme des Systems verändert"

		sage "Paketquellen da, eine neuere Fassung liegt bereit: Das Update lässt sie liegen"
		quellen da
		# (ein erfundenes Paket mit alter Nummer stellt „veraltet“ nach: rfkill ist klein und stört niemanden)
		drin /bin/sh -c 'sed -i "/^Package: rfkill$/,/^$/s/^Version: .*/Version: 0.1/" /var/lib/dpkg/status'
		[ "$(drin dpkg-query -W -f='${Version}' rfkill)" = 0.1 ] || schlecht "Das veraltete Paket ließ sich nicht nachstellen"
		umbenannt "$2" abcdef3 "${ARBEIT}/anders.tar.gz"
		aktualisieren "${ARBEIT}/anders.tar.gz" dev-9.9.5
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Das Update ist nicht gelungen: $(wort update-ergebnis)"
		[ "$(drin dpkg-query -W -f='${Version}' rfkill)" = 0.1 ] || schlecht "Das Update hat ein vorhandenes Paket erneuert"

		sage "Es fehlt etwas, und die Quellen sind weg: Die alte Version läuft weiter"
		drin dpkg --remove --force-depends rfkill > /dev/null
		quellen weg
		umbenannt "$2" abcdef4 "${ARBEIT}/anders.tar.gz"
		aktualisieren "${ARBEIT}/anders.tar.gz" dev-9.9.4
		[ "$(wort update-ergebnis)" = einspielen ] || schlecht "Fehlendes Paket: Ergebnis „$(wort update-ergebnis)“ statt „einspielen“"
		[ "$(wort VERSION)" = abcdef3 ] || schlecht "Fehlendes Paket: Es läuft $(wort VERSION) statt der vorigen Version"
		steht_in dieses_update 'Diese Pakete ließen sich nicht holen: rfkill' || schlecht "Das Protokoll nennt das fehlende Paket nicht"
		warten_auf 60 curl -sf -o /dev/null "${SEITE}/" || schlecht "Danach antwortet die Eltern-App nicht"

		dieses_update | grep -A3 'Pakete installieren\|ließen sich' | hinweis "Fehlendes Paket, Quellen weg" || true

		sage "Quellen wieder da: Das Fehlende kommt, das Update gelingt"
		quellen da
		aktualisieren "${ARBEIT}/anders.tar.gz" dev-9.9.4
		[ "$(wort update-ergebnis)" = ok ] || schlecht "Mit Paketquellen gelingt das Update nicht: $(wort update-ergebnis)"
		drin dpkg-query -W -f='${Version}' rfkill | grep -q . || schlecht "Das fehlende Paket ist nicht gekommen"
		[ "$(paketstand)" = "${vor}" ] || schlecht "Das Update hat Programme des Systems verändert"
		;;
	system)
		# Das Skript aus dem Paket gegen echtes apt mit erfundenen Paketen (ersetzt die Paketquellen: nur als Letztes)
		P="${WURZEL}/opt/pruefung"
		mkdir -p "${P}"
		tar -xzf "$2" -C "${P}" ./system-update.sh ./zepobox-system-nachholen.service
		cp "${HIER}/../system-update-apt.sh" "${P}/"
		drin env ZEPOBOX_WEGWERF=ja bash /opt/pruefung/system-update-apt.sh /opt/pruefung/system-update.sh || schlecht "Sicherheits-Updates verhalten sich nicht wie erwartet"
		# Unterbrochen: Der Dienst beim Start räumt den Merker weg
		drin install -D -m 0755 /opt/pruefung/system-update.sh /opt/zepobox/system-update.sh
		drin install -m 0644 /opt/pruefung/zepobox-system-nachholen.service /etc/systemd/system/zepobox-system-nachholen.service
		drin systemctl daemon-reload
		drin touch /var/lib/zepobox-system/laeuft
		drin systemctl start zepobox-system-nachholen.service || schlecht "Der Dienst zum Nachholen läuft nicht"
		drin test ! -e /var/lib/zepobox-system/laeuft || schlecht "Nach dem Nachholen steht das Update noch als angefangen da"
		sage "Sicherheits-Updates: nur die Sicherheitsquelle, heikle Pakete bleiben, nichts entfernt, Unterbrochenes nachgeholt"
		;;
	gegenprobe)
		# Ein Programm, das gleich wieder endet: Die Prüfung muss es merken
		kaputt "$2"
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
	uebersprungen)
		n=0
		[ ! -f "${ARBEIT}/uebersprungen.txt" ] || { n=$(wc -l < "${ARBEIT}/uebersprungen.txt"); cat "${ARBEIT}/uebersprungen.txt"; }
		echo "::notice title=Übersprungen::${n} Prüfungen übersprungen$([ "${n}" = 0 ] || printf ': %s' "$(sed 's/^ÜBERSPRUNGEN: //' "${ARBEIT}/uebersprungen.txt" | tr '\n' ';')")"
		;;
	protokoll)
		drin journalctl -b --no-pager -n 300 | tee "${ARBEIT}/protokoll.txt" || true
		grep -v 'systemd\[1\]' "${ARBEIT}/protokoll.txt" | cut -c1-200 | hinweis "Protokoll der Testbox" || true
		drin systemctl --failed --no-pager || true
		;;
	*) sed -n '2,21p' "$0"; exit 2 ;;
esac
