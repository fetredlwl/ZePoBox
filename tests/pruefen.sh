#!/usr/bin/env bash
# Prüft den Rückweg nach einem unterbrochenen Update (packaging/pruefen.sh und der Merker in update.sh), ohne Box.
# Aufruf im Projektordner: bash tests/pruefen.sh
set -uo pipefail
W=$(mktemp -d)
trap 'rm -rf "${W}"' EXIT
Z="${W}/opt/zepobox"
FEHLER=0
pruefe() { if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FEHLER: $1: „$2“ statt „$3“"; FEHLER=1; fi; }
box() { # Merker (leer: keiner)
	rm -rf "${W}/opt" "${W}/run" "${W}/aus" "${W}/etc" "${W}/var"; mkdir -p "${Z}" "${W}/run/zepobox"
	cp packaging/update.sh "${Z}/update.sh"
	echo neu > "${Z}/zepobox"; echo alt > "${Z}/zepobox.vorher"; echo bbbbbbb > "${Z}/VERSION"; echo aaaaaaa > "${Z}/VERSION.vorher"
	[ -z "$1" ] || echo "$1" > "${Z}/unbestaetigt"
}
# Ein Start der Box: GESUND = ab Sekunde so vielen meldet das Programm, AUS = dann geht der Strom weg
start() {
	(
		export ZEPOBOX_WURZEL="${W}" UHR=0
		sleep() { UHR=$((UHR + $1)); [ -z "${GESUND:-}" ] || [ "${UHR}" -lt "${GESUND}" ] || printf bbbbbbb > "${W}/run/zepobox/gesund"; [ -z "${AUS:-}" ] || [ "${UHR}" -lt "${AUS}" ] || exit 0; [ -z "${BEI:-}" ] || [ "${UHR}" != "${BEI}" ] || eval "${TU}"; }
		systemctl() { case "$1" in is-system-running) echo "${SYSTEM:-running}" ;; show) echo "${ZUSTAND:-inactive}" ;; stop | restart) echo "$1" >> "${W}/aus" ;; esac; }
		timeout() { shift; "$@"; }
		. packaging/pruefen.sh
	) > /dev/null 2>&1
}
# (AUS beendet nur diesen Start)
stand() { echo "$(cat "${Z}/zepobox") $([ -f "${Z}/unbestaetigt" ] && cat "${Z}/unbestaetigt" || echo -)"; }

box 0; GESUND=60 start; pruefe "gesund: bleibt, Merker weg" "$(stand)" "neu -"
box 0; AUS=100 start; AUS=100 start; AUS=100 start; pruefe "dreimal gleich wieder ausgeschaltet: nichts geschieht" "$(stand)" "neu 0"
box 0; for _ in 1 2 3 4 5; do AUS=100 start; done; GESUND=60 start; pruefe "mehrmals nur kurz an, dann gesund: die neue Version bleibt, Merker weg" "$(stand)" "neu -"
box 0; start; pruefe "fünf Minuten ohne „gesund“: zurück" "$(stand)" "alt -"
pruefe "die Version ist als fehlerhaft vermerkt" "$(cat "${Z}/VERSION.fehlerhaft")/$(cat "${Z}/VERSION")" bbbbbbb/aaaaaaa
box 0; AUS=200 start; pruefe "erster Start über zwei Minuten: nur gezählt" "$(stand)" "neu 1"
AUS=200 start; pruefe "zweiter: zurück" "$(stand)" "alt -"
box 1; GESUND=10 start; pruefe "gezählt, dann gesund: bleibt" "$(stand)" "neu -"
box 1; SYSTEM=stopping start; pruefe "wird gerade ausgeschaltet: bleibt" "$(stand)" "neu 1"
box 1; echo '# (ältere Version)' > "${Z}/update.sh"; start; pruefe "ältere Version installiert: nichts zu prüfen" "$(cat "${Z}/zepobox") $([ -f "${Z}/unbestaetigt" ] || echo -)" "neu -"
box ""; start; pruefe "ohne Merker: nichts" "$(stand)" "neu -"

# Erstes Update von einer Version, deren update.sh den Merker nicht kennt, gescheitert: Sie läuft wieder (Programm gleich dem
# gesicherten, sie meldet nie „gesund“), der Merker liegt noch, die kaputte Version ist vermerkt
anhalten() { [ -s "${W}/aus" ] && tr '\n' ' ' < "${W}/aus" || echo nie; }
box 0; echo alt > "${Z}/zepobox"; echo aaaaaaa > "${Z}/VERSION"; echo ddddddd > "${Z}/VERSION.fehlerhaft"; start
pruefe "schon zurück: nur der Merker fällt" "$(stand) $(cat "${Z}/VERSION.fehlerhaft") angehalten: $(anhalten)" "alt - ddddddd angehalten: nie"
box 0; echo alt > "${Z}/zepobox"; AUS=1 start; pruefe "schon zurück: ohne Warten, gleich beim Start" "$(stand)" "alt -"
box 1; echo alt > "${Z}/zepobox"; ZUSTAND=activating start; pruefe "gleich, aber ein Update läuft: nichts" "$(stand)" "alt 1"
box 0; start; pruefe "verschieden und nie gesund: Rückweg wie bisher" "$(stand) angehalten: $(anhalten)" "alt - angehalten: stop restart "
box 0; rm "${Z}/zepobox.vorher"; start; e=$?; pruefe "ohne gesichertes Programm: nur der Merker fällt" "$e $(stand) angehalten: $(anhalten)" "0 neu - angehalten: nie"
box 0; : > "${Z}/zepobox.vorher"; start; e=$?; pruefe "gesichertes Programm leer: ebenso" "$e $(stand) angehalten: $(anhalten)" "0 neu - angehalten: nie"

# Während pruefen.sh wartet, kommt ihm nichts in die Quere (BEI: bei Sekunde 100 passiert TU)
box 0; BEI=100 TU='echo ccccccc > "${Z}/VERSION"; echo 0 > "${Z}/unbestaetigt"' start; pruefe "inzwischen eine andere Version: kein Zurück, ihr Merker bleibt" "$(stand)" "neu 0"
box 1; ZUSTAND=activating start; pruefe "ein Update läuft als Dienst: nichts" "$(stand)" "neu 1"
box 1; GESUND=10 ZUSTAND=activating start; pruefe "auch gesund rührt den Merker dann nicht an" "$(stand)" "neu 1"
# (die Sperre hält dieses Skript selbst, ohne Wartezeiten: Auf einem vollen Rechner ließ eine Frist sie zu früh los)
box 1; exec 8> "${W}/run/zepobox-update.lock"; flock 8; start; pruefe "ein Update hält die Sperre (von Hand gestartet): nichts" "$(stand)" "neu 1"; exec 8>&-
box 1; mkdir -p "${W}/etc/zepobox"; : > "${W}/etc/zepobox/poweruser.json"; start; pruefe "Testmodus (Freigabe): nichts" "$(stand)" "neu 1"
box 1; mkdir -p "${W}/var/lib/zepobox-vorher"; start; pruefe "Testmodus (weggeschlossene Daten): nichts" "$(stand)" "neu 1"
box 0; AUS=100 start; GESUND=150 start; pruefe "langsamer Start (Pi Zero): nach zweieinhalb Minuten gesund genügt" "$(stand)" "neu -"
box 1; GESUND=150 start; pruefe "auch beim zweiten Start" "$(stand)" "neu -"

# update.sh: Ein zweites Update nach einem unterbrochenen überschreibt den Rückweg nicht
aktualisieren_probe() { # gesund gemeldet (ja/nein)
	box 0; echo halb > "${Z}/zepobox"; echo gut > "${Z}/zepobox.vorher"
	[ "$1" = nein ] || printf bbbbbbb > "${W}/run/zepobox/gesund"
	(
		export ZEPOBOX_WURZEL="${W}"
		. packaging/update.sh
		ergebnis() { :; }
		holen() { mkdir -p "${ARBEIT}/inhalt"; echo ccccccc > "${ARBEIT}/inhalt/VERSION"; echo 'exit 0' > "${ARBEIT}/inhalt/install.sh"; cp packaging/update.sh "${ARBEIT}/inhalt/"; }
		laeuft() { exit 0; } # (hier endet der Strom)
		aktualisieren
	) > /dev/null 2>&1
	cat "${Z}/zepobox.vorher"
}
pruefe "unbestätigt: der alte Rückweg bleibt" "$(aktualisieren_probe nein)" gut
pruefe "inzwischen gesund: das Laufende wird gesichert" "$(aktualisieren_probe ja)" halb
pruefe "der Merker steht vor dem Einspielen" "$([ -f "${Z}/unbestaetigt" ] && echo da)" da

[ "${FEHLER}" = 0 ] && echo "Alles in Ordnung" || exit 1
