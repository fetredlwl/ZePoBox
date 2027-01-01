#!/bin/bash
# packaging/system-update.sh mit nachgemachtem apt: nur die Sicherheitsquelle, heikle Pakete bleiben liegen, nichts wird
# entfernt, ohne Uhr, Platz oder Netz ändert sich nichts, ein abgebrochener Lauf wird nachgeholt
set -uo pipefail
cd "$(dirname "$0")/.."
T=$(mktemp -d)
trap 'rm -rf "${T}"' EXIT
FEHLER=0
pruefe() { # Name Bedingung
	if eval "$2" > /dev/null 2>&1; then echo "ok      $1"; else echo "FEHLER  $1"; FEHLER=1; fi
}

mkdir -p "${T}/bin"
# apt-get: schreibt mit, was verlangt wird, und was in Quellen und Vorrang-Dateien dieses Aufrufs steht
cat > "${T}/bin/apt-get" <<'ATTRAPPE'
#!/bin/bash
echo "apt-get $*" >> "${T}/befehle"
quellen=; vorrang=
for a in "$@"; do
	case "${a}" in
	Dir::Etc::SourceParts=*) quellen=${a#*=} ;;
	Dir::Etc::PreferencesParts=*) vorrang=${a#*=} ;;
	esac
done
[ -z "${quellen}" ] || cat "${quellen}"/* > "${T}/quellen" 2>/dev/null
[ -z "${vorrang}" ] || cat "${vorrang}"/* > "${T}/vorrang" 2>/dev/null
marker="${T}/box/var/lib/zepobox-system/laeuft"
case " $* " in
*" --download-only "*)
	[ ! -e "${marker}" ] || echo ja >> "${T}/laedt-mit-marker"
	echo geladen >> "${T}/geladen"
	exit 0 ;;
*" update "*) [ -z "${KEIN_NETZ:-}" ] || exit 100 ;;
*" -s "*)
	echo "Inst harmlos [1] (2)"
	[ -n "${vorrang}" ] || printf 'Inst bluez [1] (2)\nInst linux-image-rpi-v8 [1] (2)\n' ;;
*" upgrade "*)
	echo "upgrade" >> "${T}/geaendert"
	[ -e "${marker}" ] || echo ja >> "${T}/ohne-marker"
	[ -z "${ABBRUCH:-}" ] || kill -9 "${PPID}"
	[ -z "${UPGRADE_KAPUTT:-}" ] || exit 100 ;;
esac
exit 0
ATTRAPPE
printf '#!/bin/bash\necho "dpkg $*" >> "${T}/befehle"\n' > "${T}/bin/dpkg"
printf '#!/bin/bash\necho "${UHR:-yes}"\n' > "${T}/bin/timedatectl"
printf '#!/bin/bash\nexit 0\n' > "${T}/bin/sleep"
printf '#!/bin/bash\necho Avail; echo "${FREI:-5000}"\n' > "${T}/bin/df"
printf '#!/bin/bash\n[ -z "${BELEGT:-}" ]\n' > "${T}/bin/flock"
chmod +x "${T}/bin/"*
export T

neu() {
	rm -rf "${T}/laedt-mit-marker" "${T}/geladen" "${T}/ohne-marker" "${T}/box" "${T}/befehle" "${T}/quellen" "${T}/vorrang" "${T}/geaendert"
	mkdir -p "${T}/box/etc/apt/preferences.d" "${T}/box/usr/share/keyrings" "${T}/box/run"
	echo 'VERSION_CODENAME=trixie' > "${T}/box/etc/os-release"
	touch "${T}/box/usr/share/keyrings/debian-archive-keyring.pgp"
	printf 'Package: eigenes\nPin: release *\nPin-Priority: 7\n' > "${T}/box/etc/apt/preferences.d/von-der-box.pref"
	: > "${T}/befehle"
}
lauf() { env PATH="${T}/bin:${PATH}" ZEPOBOX_WURZEL="${T}/box" "$@" bash packaging/system-update.sh ${MODUS:-} > "${T}/ausgabe" 2>&1; }
stand() { sed -n "s/^$1=//p" "${T}/box/var/lib/zepobox-system/stand" 2>/dev/null; }
LAEUFT="box/var/lib/zepobox-system/laeuft"

neu; lauf; ENDE=$?
pruefe "Lauf klappt" '[ $ENDE = 0 ]'
pruefe "nur die Sicherheitsquelle" 'grep -q "^Suites: trixie-security$" "$T/quellen" && [ "$(grep -c ^Suites: "$T/quellen")" = 1 ]'
pruefe "eigener Listen-Ordner beim Einspielen" 'grep -E " upgrade( |$)" "$T/befehle" | grep -v -- " -s " | grep -q "Dir::State::Lists=$T/box/var/lib/zepobox-system/listen"'
pruefe "nichts entfernen" 'grep -q -- "--no-remove" "$T/befehle" && ! grep -qE "dist-upgrade|full-upgrade|autoremove| remove | purge " "$T/befehle"'
for p in linux linux-signed-arm64 raspi-firmware firmware-nonfree pipewire wireplumber bluez mesa network-manager systemd wpa bluez-firmware libdrm; do
	pruefe "heikel bleibt liegen: $p" 'grep -E "^Package:" "$T/vorrang" | grep -qE "src:'"$p"'( |$)"'
done
pruefe "Vorrang der Box gilt weiter" 'grep -q "Pin-Priority: 7" "$T/vorrang"'
pruefe "an den Einstellungen der Box ändert sich nichts" '[ "$(ls "$T/box/etc/apt/preferences.d")" = von-der-box.pref ] && ! grep -q apt-mark "$T/befehle"'
pruefe "Stand: ok, zwei heikle warten" '[ "$(stand ergebnis)" = ok ] && [ "$(stand wartend)" = 2 ] && [ -n "$(stand erfolg)" ]'
pruefe "erst alles laden, dann einrichten" '[ -s "$T/geladen" ]'
pruefe "beim Laden gilt nichts als angefangen, beim Einrichten schon" '[ ! -e "$T/laedt-mit-marker" ] && [ ! -e "$T/ohne-marker" ]'
pruefe "nichts bleibt als angefangen stehen" '[ ! -e "$T/$LAEUFT" ]'

for fall in "UHR=no uhr" "FREI=300 platz" "KEIN_NETZ=1 netz" "BELEGT=1 belegt"; do
	neu; lauf "${fall% *}"; ENDE=$?
	pruefe "${fall% *}: Abbruch, nichts geändert" '[ $ENDE != 0 ] && [ ! -e "$T/geaendert" ] && [ ! -e "$T/$LAEUFT" ]'
	pruefe "${fall% *}: Grund ${fall#* }" '[ "$(stand ergebnis)" = "${fall#* }" ] && [ -z "$(stand erfolg)" ]'
done

# Testmodus (Entwickler): „Zurück“ nähme Systempakete nicht mit
for merker in etc/zepobox/poweruser.json var/lib/zepobox-vorher; do
	neu; mkdir -p "${T}/box/$(dirname "${merker}")" "${T}/box/var/lib"
	case "${merker}" in *.json) touch "${T}/box/${merker}" ;; *) mkdir "${T}/box/${merker}" ;; esac
	lauf; ENDE=$?
	pruefe "Testmodus (${merker##*/}): nichts geändert, kein apt" '[ $ENDE != 0 ] && [ ! -s "$T/befehle" ] && [ ! -e "$T/$LAEUFT" ]'
	pruefe "Testmodus (${merker##*/}): Grund steht im Stand" '[ "$(stand ergebnis)" = testmodus ]'
done

neu; lauf; alt=$(stand erfolg); lauf UPGRADE_KAPUTT=1; ENDE=$?
pruefe "Paketfehler: Grund, letzter Erfolg bleibt" '[ $ENDE != 0 ] && [ "$(stand ergebnis)" = paket ] && [ "$(stand erfolg)" = "$alt" ]'

neu; lauf ABBRUCH=1
pruefe "hart abgebrochen: bleibt als angefangen stehen" '[ -e "$T/$LAEUFT" ]'
: > "${T}/befehle"; MODUS=nachholen lauf; ENDE=$?
pruefe "nachholen: dpkg zu Ende, ohne Netz und ohne Pakete zu holen" '[ $ENDE = 0 ] && grep -q "^dpkg .*--configure -a$" "$T/befehle" && ! grep -q apt-get "$T/befehle" && [ ! -e "$T/$LAEUFT" ]'
: > "${T}/befehle"; MODUS=nachholen lauf
pruefe "nachholen ohne Angefangenes: tut nichts" '[ ! -s "$T/befehle" ]'

# Die neue Version der ZePoBox ist noch nicht geprüft: am System ändert sich nichts
neu; mkdir -p "${T}/box/opt/zepobox"; echo 0 > "${T}/box/opt/zepobox/unbestaetigt"; MODUS= lauf; ENDE=$?
pruefe "ungeprüfte ZePoBox: kein Lauf" '[ $ENDE != 0 ] && [ "$(stand ergebnis)" = belegt ] && [ ! -s "$T/befehle" ] && grep -q "noch nicht geprüft" "$T/ausgabe"'
BELEGT=1 MODUS= lauf
pruefe "erst die Sperre, dann die Prüfung" 'grep -q "läuft noch" "$T/ausgabe" && ! grep -q "noch nicht geprüft" "$T/ausgabe"'
mkdir -p "${T}/box/var/lib/zepobox-system"; : > "${T}/${LAEUFT}"; : > "${T}/befehle"; MODUS=nachholen lauf; ENDE=$?
pruefe "ungeprüfte ZePoBox: nachholen wartet und vergisst nichts" '[ $ENDE != 0 ] && [ -e "$T/$LAEUFT" ] && [ ! -s "$T/befehle" ]'
rm "${T}/box/opt/zepobox/unbestaetigt"; MODUS=nachholen lauf
pruefe "danach wird nachgeholt" 'grep -q "^dpkg .*--configure -a$" "$T/befehle" && [ ! -e "$T/$LAEUFT" ]'

pruefe "der Dienst zum Nachholen ist dabei" 'grep -q "ConditionPathExists=/var/lib/zepobox-system/laeuft" packaging/zepobox-system-nachholen.service'
pruefe "wird mit eingerichtet und gebaut" 'grep -q "zepobox-system-nachholen.service" packaging/install.sh && grep -q "zepobox-system-nachholen.service" .github/workflows/build.yml'

[ "${FEHLER}" = 0 ] && echo "system-update.sh: wie erwartet"
exit "${FEHLER}"
