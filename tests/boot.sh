#!/usr/bin/env bash
# Prüft, wie packaging/install.sh die config.txt ändert: ein zweites Mal ändert nichts, auch nicht die Reihenfolge der Blöcke.
# Aufruf im Projektordner: bash tests/boot.sh
set -euo pipefail
W=$(mktemp -d)
trap 'rm -rf "${W}"' EXIT
# Nur der Abschnitt der Boot-Einstellungen, in einem Ordner statt auf einer Box
sed -n '/^# Den eigenen Block dort ersetzen/,/^rm -f "${NEU}"/p' packaging/install.sh > "${W}/abschnitt.sh"
grep -q block_einsetzen "${W}/abschnitt.sh" || { echo "FEHLER: Abschnitt in install.sh nicht gefunden"; exit 1; }
FEHLER=0
einspielen() { # Datei, MupiHAT, Display
	( set -euo pipefail; schritt() { :; }; BOOT_CONFIG="$1" MUPIHAT="$2" DISPLAY_MODEL="$3" NEUSTART=0; . "${W}/abschnitt.sh" > /dev/null; echo "${NEUSTART}" )
}
pruefe() { # was, ist, soll
	if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FEHLER: $1: „$2“ statt „$3“"; FEHLER=1; fi
}
frisch() { printf 'dtparam=audio=on\ncamera_auto_detect=1\ndisplay_auto_detect=1\ndtoverlay=vc4-kms-v3d\n[cm5]\ndtoverlay=dwc2,dr_mode=host\n\n[all]\n' > "$1"; }
lampe() { printf '# >>> Lampe der ZePoBox\n[all]\ndtoverlay=gpio-led,gpio=25\n# <<< Lampe der ZePoBox\n' >> "$1"; }

C="${W}/config.txt"
frisch "${C}"
pruefe "frische Karte: neu starten" "$(einspielen "${C}" 1 ws-43)" 1
pruefe "der Ton kommt nur vom MupiHAT" "$(grep -c 'dtparam=audio=off\|vc4-kms-v3d,noaudio' "${C}")" 2
lampe "${C}"
cp "${C}" "${W}/davor"
pruefe "zweites Mal, dahinter die Lampe: kein Neustart" "$(einspielen "${C}" 1 ws-43)" 0
pruefe "die Datei ist gleich geblieben" "$(cmp -s "${C}" "${W}/davor" && echo gleich)" gleich
# Die Eltern stellen die Lampe um (das echte led.sh hängt seinen Block neu an), danach zwei Updates hintereinander
C2="${W}/zwei.txt"
frisch "${C2}"
einspielen "${C2}" 1 ws-43 > /dev/null
sed "s#/var/lib/zepobox/led-pin#${W}/led-pin#" packaging/led.sh > "${W}/led.sh"
lampe_stellen() { echo "$1" > "${W}/led-pin"; BOOT_CONFIG="${C2}" sh "${W}/led.sh" --config; }
pruefe "Lampe eingeschaltet" "$(lampe_stellen 13)" geaendert
for wann in "nach der neuen Lampe" "zweites Update in Folge"; do
	cp "${C2}" "${W}/davor2"
	pruefe "${wann}: kein Neustart" "$(einspielen "${C2}" 1 ws-43)$(lampe_stellen 13)" 0
	pruefe "${wann}: Inhalt gleich" "$(cmp -s "${C2}" "${W}/davor2" && echo gleich)" gleich
done
pruefe "Lampe umgestellt" "$(lampe_stellen 24)" geaendert
cp "${C2}" "${W}/davor2"
pruefe "nach der umgestellten Lampe: kein Neustart" "$(einspielen "${C2}" 1 ws-43)$(lampe_stellen 24)" 0
pruefe "nach der umgestellten Lampe: Inhalt gleich" "$(cmp -s "${C2}" "${W}/davor2" && echo gleich)" gleich
# (der Platz der eigenen Blöcke ist nur gleichgültig, wenn jeder für alle Geräte gilt)
pruefe "beide Blöcke beginnen mit [all]" "$(grep -A1 '^# >>> ' "${C2}" | grep -c '^\[all\]$')" 2
# Boxen, auf denen eine frühere Version die Blöcke schon vertauscht hat
{ sed '/^# >>> ZePoBox/,/^# <<< ZePoBox/d' "${W}/davor"; sed -n '/^# >>> ZePoBox/,/^# <<< ZePoBox/p' "${W}/davor"; } > "${C}"
pruefe "vertauschte Blöcke: kein Neustart" "$(einspielen "${C}" 1 ws-43)" 0
# Eine echte Änderung zählt weiter, der Block bleibt einmal da
sed -i 's/^dtoverlay=i2s-mmap$/dtoverlay=alt/' "${C}"
pruefe "anderer Inhalt: neu starten" "$(einspielen "${C}" 1 ws-43)" 1
pruefe "genau ein Block" "$(grep -c '^# >>> ZePoBox' "${C}")" 1
pruefe "die Lampe ist noch da" "$(grep -c 'gpio-led' "${C}")" 1
pruefe "die Zeilen von Raspberry Pi OS sind noch da" "$(grep -c '^\[cm5\]\|dwc2' "${C}")" 2
exit "${FEHLER}"
