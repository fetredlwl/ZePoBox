#!/usr/bin/env bash
# Prüft die Kanalwahl von packaging/update.sh in einem Ordner statt auf einer Box, ohne Internet.
# Aufruf im Projektordner: bash tests/kanal.sh
set -euo pipefail
W=$(mktemp -d)
trap 'rm -rf "${W}"' EXIT
export ZEPOBOX_WURZEL="${W}"
mkdir -p "${W}/opt/zepobox" "${W}/etc/zepobox" "${W}/var/lib/zepobox"
WUNSCH="${W}/var/lib/zepobox/update-wunsch"
NEUESTE="latest/download/zepobox-aarch64.tar.gz"
FEHLER=0

# Welche Adresse nimmt das Skript? $1 installiert aus, $2 Wunsch der Eltern-App, $3 Zeile KANAELE, $4 erwartet
pruefe() {
	local da
	rm -f "${W}/opt/zepobox/KANAL" "${WUNSCH}" "${W}/opt/zepobox/VERSION.ergebnis"
	if [ -n "$1" ]; then echo "$1" > "${W}/opt/zepobox/KANAL"; fi
	if [ -n "$2" ]; then printf '%b\n' "$2" > "${WUNSCH}"; fi
	echo "$3" > "${W}/etc/zepobox/install.conf"
	# shellcheck source=../packaging/update.sh
	da=$( (. packaging/update.sh; ergebnis() { :; }; kanal_waehlen > /dev/null 2>&1; echo "${PAKET_URL##*/releases/} ${ERZWINGEN:-0}") || echo abgelehnt)
	if [ "${da}" != "$4" ]; then
		echo "FEHLER: installiert „$1“, Wunsch „$2“, $3: ${da} statt $4"
		FEHLER=1
	fi
	if [ -e "${WUNSCH}" ]; then echo "FEHLER: der Wunsch „$2“ blieb liegen"; FEHLER=1; fi
}

DEV="download/dev/zepobox-aarch64.tar.gz"
# ohne Wunsch: weiter aus dem Kanal der installierten Version
pruefe "" "" "KANAELE=alle" "${DEV} 0"
pruefe "dev" "" "KANAELE=alle" "${DEV} 0"
pruefe "stabil v1.0" "" "KANAELE=alle" "${NEUESTE} 0"
pruefe "tag dev-2026-12-23" "" "KANAELE=alle" "download/dev-2026-12-23/zepobox-aarch64.tar.gz 0"
# (eine Box von früher kennt die Zeile noch nicht)
pruefe "" "" "MUPIHAT=1" "${DEV} 0"
# mit Wunsch
pruefe "dev" "stabil v1.0" "KANAELE=alle" "download/v1.0/zepobox-aarch64.tar.gz 1"
pruefe "stabil v1.0" "dev" "KANAELE=alle" "${DEV} 1"
pruefe "dev" "tag dev-2026-12-23-probe" "KANAELE=alle" "download/dev-2026-12-23-probe/zepobox-aarch64.tar.gz 1"
pruefe "dev" "tag dev-0.0.1" "KANAELE=alle" "download/dev-0.0.1/zepobox-aarch64.tar.gz 1"
pruefe "tag dev-0.0.1" "" "KANAELE=alle" "download/dev-0.0.1/zepobox-aarch64.tar.gz 0"
pruefe "dev" "tag dev-0.0.1.1" "KANAELE=alle" "abgelehnt"
# Unsinn führt nie zu einer fremden Adresse
pruefe "dev" "stabil ../../x" "KANAELE=alle" "abgelehnt"
pruefe "dev" "stabil x" "KANAELE=alle" "${NEUESTE} 1"
pruefe "dev" "beta" "KANAELE=alle" "${DEV} 1"
pruefe "dev" "tag dev-2026-12-23/../../x" "KANAELE=alle" "abgelehnt"
pruefe "dev" 'tag $(id)' "KANAELE=alle" "abgelehnt"
pruefe "dev" "http://example.org/x" "KANAELE=alle" "abgelehnt"
pruefe "dev" "stabil v1.0\ndev" "KANAELE=alle" "download/v1.0/zepobox-aarch64.tar.gz 1"
# Karte „nur stabil“: gleich was gewünscht oder installiert ist
pruefe "dev" "" "KANAELE=stabil" "${NEUESTE} 0"
pruefe "stabil v1.0" "dev" "KANAELE=stabil" "${NEUESTE} 1"
pruefe "stabil v1.0" "tag dev-2026-12-23" "KANAELE=stabil" "${NEUESTE} 1"
pruefe "stabil v1.0" "stabil v1.1" "KANAELE=stabil" "download/v1.1/zepobox-aarch64.tar.gz 1"

# Liegt unter „stabil“ ein Paket, das keines ist, bleibt alles, wie es ist
echo "KANAELE=stabil" > "${W}/etc/zepobox/install.conf"
echo aaaaaaa > "${W}/opt/zepobox/VERSION"
echo "echo eingespielt > '${W}/eingespielt'" > "${W}/install.sh"
paket() {
	(
		. packaging/update.sh
		ergebnis() { :; }
		holen() { mkdir -p "${ARBEIT}/inhalt"; echo bbbbbbb > "${ARBEIT}/inhalt/VERSION"; echo "$PAKET_KANAL" > "${ARBEIT}/inhalt/KANAL"; cp "${W}/install.sh" "${ARBEIT}/inhalt/"; }
		laeuft() { return 0; }
		PAKET_KANAL=$1
		main
	) > /dev/null 2>&1 || true
}
echo alt > "${W}/opt/zepobox/zepobox"
paket dev
if [ -e "${W}/eingespielt" ]; then echo "FEHLER: ein Entwicklungspaket kam auf eine Box „nur stabil“"; FEHLER=1; fi
paket "stabil v1.0"
if [ ! -e "${W}/eingespielt" ]; then echo "FEHLER: das stabile Paket wurde nicht eingespielt"; FEHLER=1; fi

# Nach dem Update: Die Eltern-App allein genügt nicht, die neue Version muss „gesund“ melden. Ältere Pakete melden nichts
gesundheit() { # Meldung in /run | update.sh des Pakets | Soll: „bleibt“ oder „zurueck“
	rm -rf "${W}/run"; mkdir -p "${W}/run/zepobox"
	[ -z "$1" ] || printf '%s' "$1" > "${W}/run/zepobox/gesund"
	ist=$(
		. packaging/update.sh
		ergebnis() { :; }
		holen() { mkdir -p "${ARBEIT}/inhalt"; printf '%s\n' "${KENNUNG:-bbbbbbb}" > "${ARBEIT}/inhalt/VERSION"; echo dev > "${ARBEIT}/inhalt/KANAL"; echo true > "${ARBEIT}/inhalt/install.sh"; printf '%b' "$PAKET_UPDATE" > "${ARBEIT}/inhalt/update.sh"; }
		zurueck() { echo zurueck > "${W}/weg"; }
		# (die Uhr der Attrappe: „gesund“ kommt erst nach SPAET Sekunden)
		UHR=0
		sleep() { UHR=$((UHR + $1)); [ -z "${SPAET:-}" ] || [ "${UHR}" -lt "${SPAET}" ] || printf 'bbbbbbb' > "${W}/run/zepobox/gesund"; }
		curl() { :; }
		systemctl() { case "$1" in show) echo 0 ;; is-system-running) echo "${SYSTEM:-running}" ;; esac; }
		PAKET_UPDATE=$2
		rm -f "${W}/weg"
		(aktualisieren) > /dev/null 2>&1 || true
		cat "${W}/weg" 2>/dev/null || echo bleibt
	)
	if [ "${ist}" != "$3" ]; then echo "FEHLER: gesund=„$1“, Paket „$2“: ${ist} statt $3"; FEHLER=1; fi
}
echo aaaaaaa > "${W}/opt/zepobox/VERSION"
neu='# MELDET-GESUND\n'
gesundheit bbbbbbb "${neu}" bleibt
gesundheit "" "${neu}" zurueck
gesundheit aaaaaaa "${neu}" zurueck
gesundheit "" '# (ältere Version)\n' bleibt
# Kein falsches Zurück: ganze Commit-Kennung, langsamer Start (vier Minuten), während der Prüfung ausgeschaltet
lang=0123456789abcdef0123456789abcdef01234567
KENNUNG=$lang gesundheit "$lang" "${neu}" bleibt
SPAET=240 gesundheit "" "${neu}" bleibt
SYSTEM=stopping gesundheit "" "${neu}" bleibt

if [ "${FEHLER}" = 0 ]; then echo "Kanalwahl: alles in Ordnung"; fi
exit "${FEHLER}"
