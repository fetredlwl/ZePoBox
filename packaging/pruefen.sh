#!/bin/bash
# Nach einem Update, dessen Prüfung nicht zu Ende kam (Strom weg, Neustart): Läuft die neue Version wirklich?
# Läuft beim Hochfahren als zepobox-pruefen.service (root). Der Merker /opt/zepobox/unbestaetigt steht vom Einspielen bis
# zum ersten „gesund“ (src/gesund.rs). Ohne „gesund“ kommt die vorige Version genau einmal zurück: nach fünf Minuten am
# Stück, oder beim zweiten Start, der je drei Minuten lang lief (ein Pi Zero braucht über eine Minute allein zum Starten).
# Kürzere Starts zählen nicht (wer die Box gleich wieder ausschaltet, setzt sie nicht zurück). Im Testmodus und während
# eines Updates (Dienst läuft oder Sperre belegt) tut es nichts.
W="${ZEPOBOX_WURZEL:-}" # (nur für den Test: tests/pruefen.sh)
MERKER="${W}/opt/zepobox/unbestaetigt"
[ -f "${MERKER}" ] || exit 0
# (eine ältere Version meldet nichts: Dann gibt es nichts zu prüfen)
grep -q '^# MELDET-GESUND' "${W}/opt/zepobox/update.sh" 2>/dev/null || { rm -f "${MERKER}"; exit 0; }
. "${W}/opt/zepobox/update.sh"

ANFANG=$(kennung)
# Darf dieses Skript gerade handeln? Sonst lässt es alles, wie es ist, auch den Merker: Im Testmodus gilt der eigene
# Rückweg (poweruser.sh), und ein laufendes Update prüft selbst
handeln_oder_lassen() {
	[ ! -e "${W}/etc/zepobox/poweruser.json" ] && [ ! -d "${W}/var/lib/zepobox-vorher" ] || exit 0
	local d
	for d in zepobox-update.service zepobox-poweruser.service; do
		# (ein oneshot-Dienst ist, während er läuft, „activating“; so auch das alte update.sh, das keine Sperre kennt)
		case "$(systemctl show "${d}" -p ActiveState --value 2>/dev/null)" in activating | active) exit 0 ;; esac
	done
	exec 8> "${W}/run/zepobox-update.lock"
	flock -n 8 || exit 0
	# (inzwischen geprüft, zurückgesetzt oder eine andere Version eingespielt)
	[ -f "${MERKER}" ] && [ "$(kennung)" = "${ANFANG}" ] || exit 0
}

# Meldet die installierte Version „gesund“, innerhalb von $1 Blicken im Abstand von 5 s?
gemeldet() {
	local n
	for n in $(seq "$1"); do
		if gesund "${ANFANG}"; then
			handeln_oder_lassen
			rm -f "${MERKER}"
			exit 0
		fi
		sleep 5
	done
}

# Läuft schon das gesicherte Programm (ein Update, das den Merker nicht kannte, hat es zurückgeholt), gibt es nichts zu
# prüfen: nur der Merker fällt. Was als fehlerhaft vermerkt ist, bleibt
if cmp -s "${ZIEL}/zepobox" "${ZIEL}/zepobox.vorher"; then
	handeln_oder_lassen
	rm -f "${MERKER}"
	exit 0
fi

gemeldet 36
ohne=$(($(tr -dc '0-9' 2>/dev/null < "${MERKER}" | head -c 3 || true) + 1))
if [ "${ohne}" -lt 2 ]; then
	handeln_oder_lassen
	echo "${ohne}" > "${MERKER}.neu" && sync "${MERKER}.neu" && mv -f "${MERKER}.neu" "${MERKER}"
	exec 8>&- # (beim Warten hält es keine Sperre)
	gemeldet 24
fi
# (wird gerade ausgeschaltet: nichts folgern)
[ "$(systemctl is-system-running 2>/dev/null)" != stopping ] || exit 0
handeln_oder_lassen
[ -s "${ZIEL}/zepobox.vorher" ] || { rm -f "${MERKER}"; exit 0; }
echo "Version ${ANFANG} läuft nach dem Update nicht: zurück zur vorigen" >&2
ergebnis zurueck
echo "${ANFANG}" > "${ZIEL}/VERSION.fehlerhaft"
zurueck
rm -f "${MERKER}"
