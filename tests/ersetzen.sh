#!/usr/bin/env bash
# Prüft: Fällt mitten in install.sh der Strom aus, ist jede Datei des Programms und jeder Dienst entweder noch ganz alt oder
# schon ganz neu, nie halb. Nachgestellt: Der n-te Schreibbefehl schreibt nur die Hälfte, und alles endet dort.
# Aufruf im Projektordner: bash tests/ersetzen.sh
set -euo pipefail
W=$(mktemp -d)
trap 'rm -rf "${W}"' EXIT
NAMEN="zepobox config.example.toml media.example.json update.sh zepobox-update.service zepobox.service system-update.sh zepobox-system-update.service poweruser.sh zepobox-poweruser.service zepobox-poweruser.timer POWERUSER VERSION KANAL"
mkdir "${W}/neu"
for n in ${NAMEN}; do printf 'neu %s @UID@\nzweite Zeile\ndritte Zeile\n' "$n" > "${W}/neu/$n"; done
(cd "${W}/neu" && tar -czf "${W}/paket.tar.gz" ./*)

ziel() { case "$1" in *.service | *.timer) echo "${B}/etc/$1" ;; *) echo "${B}/opt/$1" ;; esac; }
{
	sed -n '/^ARBEIT=$(mktemp -d)$/,/^echo "Version: /p' packaging/install.sh | sed '/^ARBEIT=\|^trap /d'
	# (zepobox.service: die Zeile mit @UID@ und, wenn sie nur daneben schreibt, die danach)
	grep -A1 '^sed "s/@UID@/.*zepobox\.service' packaging/install.sh | grep -v '^#'
	grep -E '^sync$' packaging/install.sh || true
} > "${W}/abschnitt"
grep -q 'VERSION' "${W}/abschnitt" || { echo "FEHLER: Abschnitt in install.sh nicht gefunden"; exit 1; }
grep -q '@UID@' "${W}/abschnitt" || { echo "FEHLER: zepobox.service in install.sh nicht gefunden"; exit 1; }

einspielen() { # beim wievielten Schreibbefehl der Strom wegfällt (0: nie)
	B="${W}/box"; rm -rf "${B}" "${W}/arbeit"; mkdir -p "${B}/opt" "${B}/etc" "${W}/arbeit"
	for n in ${NAMEN}; do printf 'alt %s\nzweite Zeile\n' "$n" > "$(ziel "$n")"; done
	sed "s#/opt/zepobox#${B}/opt#g; s#/etc/systemd/system#${B}/etc#g" "${W}/abschnitt" > "${W}/lauf.sh"
	(
		set -euo pipefail
		ARBEIT="${W}/arbeit" PAKET="${W}/paket.tar.gz" KANAELE=alle ZUID=997 ZAEHLER=0 BEI=$1
		schritt() { :; }
		halb() { head -c 8 "$1" > "$2"; exit 99; } # Quelle Ziel
		install() {
			local alle=("$@") z="${!#}"
			ZAEHLER=$((ZAEHLER + 1))
			if [ "${ZAEHLER}" = "${BEI}" ]; then
				local q="${alle[2]}"
				[ ! -d "$z" ] || z="$z/$(basename "$q")"
				halb "$q" "$z"
			fi
			command install "$@"
		}
		sed() {
			ZAEHLER=$((ZAEHLER + 1))
			if [ "${ZAEHLER}" = "${BEI}" ]; then command sed "$@" | head -c 8; exit 99; fi
			command sed "$@"
		}
		. "${W}/lauf.sh"
		echo "${ZAEHLER}" > "${W}/anzahl"
	) > /dev/null
}
ganz() { # alle Ziele ganz alt oder ganz neu?
	local n z
	for n in ${NAMEN}; do
		z=$(ziel "$n")
		[ -f "$z" ] || { echo "$n fehlt"; continue; }
		cmp -s "$z" <(printf 'alt %s\nzweite Zeile\n' "$n") && continue
		cmp -s "$z" "${W}/neu/$n" && continue
		[ "$n" = zepobox.service ] && cmp -s "$z" <(command sed 's/@UID@/997/g' "${W}/neu/$n") && continue
		echo "$n ist halb"
	done
}
FEHLER=0
einspielen 0 || { echo "FEHLER: ungestört eingespielt scheitert"; exit 1; }
ANZAHL=$(cat "${W}/anzahl")
for n in ${NAMEN}; do
	if cmp -s "$(ziel "$n")" <(printf 'alt %s\nzweite Zeile\n' "$n"); then echo "FEHLER: ungestört bleibt $n alt"; FEHLER=1; fi
done
for i in $(seq "${ANZAHL}"); do
	einspielen "$i" || true
	schlecht=$(ganz)
	[ -z "${schlecht}" ] || { echo "FEHLER: Strom weg beim Schreibbefehl $i: ${schlecht}"; FEHLER=1; }
done
# Auch außerhalb des nachgestellten Abschnitts schreibt nichts aus dem Paket direkt an seine Stelle
direkt=$(grep -nE '^[^#]*\binstall -m [0-9]+ ("\$\{ARBEIT\}|/opt/zepobox/config)' packaging/install.sh || true)
[ -z "${direkt}" ] || { echo "FEHLER: direkt geschrieben: ${direkt}"; FEHLER=1; }
[ "${FEHLER}" = 0 ] && echo "Strom weg an ${ANZAHL} Stellen: nirgends eine halbe Datei" || exit 1
