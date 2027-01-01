#!/bin/bash
# Sicherheits-Updates des Betriebssystems der ZePoBox (nur aus der Sicherheitsquelle von Debian).
# Läuft als Dienst zepobox-system-update.service (root); gestartet über die Eltern-App oder von Hand:
#   sudo systemctl start zepobox-system-update.service      (Protokoll: journalctl -u zepobox-system-update)
#
# Es wird nichts entfernt, und die heiklen Pakete (Kern, Firmware, Ton, Bluetooth, Grafik, Netz, systemd) bleiben
# liegen: Geht dort etwas schief, gibt es keinen Rückweg. Sie werden nur gezählt.
#
#   system-update.sh              Sicherheits-Updates einspielen
#   system-update.sh nachholen    beim Start: ein abgebrochenes Einrichten zu Ende bringen
#
# Stand für die Box (Schlüssel=Wert): /var/lib/zepobox-system/stand
#   erfolg=<Sekunden seit 1970>  ergebnis=ok|uhr|platz|netz|paket|belegt|testmodus  wartend=<Zahl heikler Pakete, -1 unbekannt>

set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
export LC_ALL=C.UTF-8

W="${ZEPOBOX_WURZEL:-}" # (nur für die Tests)
ZUSTAND="${W}/var/lib/zepobox-system"
LAEUFT="${ZUSTAND}/laeuft"
STAND="${ZUSTAND}/stand"
# (Namen der Quellpakete: gilt so für alle Pakete, die daraus gebaut werden)
HEIKEL="src:linux src:linux-signed-arm64 src:raspi-firmware src:firmware-nonfree src:pipewire src:wireplumber src:bluez src:mesa src:network-manager src:systemd src:wpa src:bluez-firmware src:libdrm"

# (läuft gerade ein anderer Paketlauf, warten; geänderte Einstellungsdateien bleiben, wie sie sind)
OPTIONEN=(-q -o DPkg::Lock::Timeout=600 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold)

install -d -m 0755 "${ZUSTAND}" "${W}/run"
wert() { sed -n "s/^$1=//p" "${STAND}" 2>/dev/null | tail -n 1 || true; }
# Ergebnis, Zahl der wartenden heiklen Pakete; der letzte Erfolg bleibt stehen, bis es wieder klappt
melde() {
	local erfolg
	erfolg=$(wert erfolg)
	[ "$1" != ok ] || erfolg=$(date +%s)
	printf 'ergebnis=%s\nerfolg=%s\nwartend=%s\n' "$1" "${erfolg}" "${2:--1}" > "${STAND}.neu"
	chmod 0644 "${STAND}.neu"
	mv -f "${STAND}.neu" "${STAND}"
}
abbruch() { # Grund Meldung
	echo "$2" >&2
	melde "$1" "$(wert wartend)"
	exit 1
}

# Nie gleichzeitig mit einem Update der ZePoBox (dieselbe Sperre wie dort)
exec 8> "${W}/run/zepobox-update.lock"
if ! flock -w 3600 8; then
	[ "${1:-}" != nachholen ] || exit 1
	abbruch belegt "Ein Update der ZePoBox läuft noch. Bitte später noch einmal."
fi
# (bis sie geprüft ist, kann die ZePoBox noch zurückgehen; „nachholen“ behält dabei seinen Merker für den nächsten Start)
[ ! -f "${W}/opt/zepobox/unbestaetigt" ] || abbruch belegt "Die neue Version der ZePoBox ist noch nicht geprüft."

if [ "${1:-}" = nachholen ]; then
	[ -f "${LAEUFT}" ] || exit 0
	echo "Ein Update des Betriebssystems wurde unterbrochen: zu Ende einrichten"
	dpkg --force-confdef --force-confold --configure -a
	rm -f "${LAEUFT}"
	exit 0
fi

# Im Testmodus (Entwickler) gilt dessen eigener Rückweg, und der nähme Systempakete nicht mit zurück
if [ -e "${W}/etc/zepobox/poweruser.json" ] || [ -d "${W}/var/lib/zepobox-vorher" ]; then
	abbruch testmodus "Die Box ist im Testmodus: kein Update des Betriebssystems."
fi

# (ohne Uhr-Chip kann die Zeit falsch sein: dann gelten die Unterschriften der Paketlisten nicht)
# (gleich nach dem Einschalten braucht das Stellen einen Augenblick)
uhr() { [ "$(timedatectl show -p NTPSynchronized --value 2>/dev/null)" = yes ]; }
for _ in $(seq 24); do
	! uhr || break
	sleep 5
done
uhr || abbruch uhr "Die Uhr der Box ist noch nicht gestellt."
FREI=$(df --output=avail -m "${W:-/}" | tail -n 1 | tr -dc '0-9')
[ "${FREI:-0}" -ge 700 ] || abbruch platz "Zu wenig Platz auf der SD-Karte (${FREI:-0} MB frei, nötig sind 700 MB)."

ARBEIT=$(mktemp -d)
trap 'rm -rf "${ARBEIT}"' EXIT
mkdir "${ARBEIT}/quellen" "${ARBEIT}/vorrang"
install -d -m 0755 "${ZUSTAND}/listen/partial"

AUSGABE=$(sed -n 's/^VERSION_CODENAME=//p' "${W}/etc/os-release")
for SCHLUESSEL in "${W}"/usr/share/keyrings/debian-archive-keyring.{pgp,gpg}; do
	[ ! -f "${SCHLUESSEL}" ] || break
done
cat > "${ARBEIT}/quellen/sicherheit.sources" <<QUELLE
Types: deb
URIs: ${ZEPOBOX_SICHERHEITSQUELLE:-http://deb.debian.org/debian-security/}
Suites: ${AUSGABE:-trixie}-security
Components: main contrib non-free non-free-firmware
Signed-By: ${ZEPOBOX_SCHLUESSEL:-${SCHLUESSEL}}
QUELLE
# Vorrang nur für diesen Lauf (an den Einstellungen der Box ändert sich nichts, auch nicht bei Stromausfall):
# was die Box selbst vorgibt, und dazu „heikel nie“
for f in "${W}"/etc/apt/preferences.d/*; do
	[ ! -f "${f}" ] || cp "${f}" "${ARBEIT}/vorrang/"
done
printf 'Package: %s\nPin: release *\nPin-Priority: -1\n' "${HEIKEL}" > "${ARBEIT}/vorrang/zz-zepobox-heikel.pref"

EIGENE=(-o Dir::Etc::SourceList=/dev/null -o "Dir::Etc::SourceParts=${ARBEIT}/quellen"
	-o "Dir::State::Lists=${ZUSTAND}/listen" -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache=)
NUR=(-o "Dir::Etc::PreferencesParts=${ARBEIT}/vorrang")

# Der Merker steht nur, solange an Paketen gearbeitet wird: Dann wartet „Ausschalten“, und nach einem Abbruch bringt
# „nachholen“ es zu Ende. Wird nur gewartet oder geladen, darf die Box jederzeit ausgehen
angefangen() {
	: > "${LAEUFT}"
	sync "${LAEUFT}"
}

# (falls beim letzten Mal der Strom weg war: angefangene Pakete zu Ende einrichten)
angefangen
dpkg --force-confdef --force-confold --configure -a || abbruch paket "Ein angefangenes Paket lässt sich nicht einrichten."
rm -f "${LAEUFT}"

echo "Liste der Sicherheits-Updates holen"
apt-get "${OPTIONEN[@]}" "${EIGENE[@]}" -o APT::Update::Error-Mode=any update || abbruch netz "Die Sicherheitsquelle ist nicht erreichbar. Ist die Box online?"
einspielen() { apt-get "${OPTIONEN[@]}" "${EIGENE[@]}" "${NUR[@]}" -y --no-remove "$@" upgrade; }
echo "Sicherheits-Updates laden"
einspielen --download-only || abbruch netz "Die Updates ließen sich nicht laden. Ist die Box online?"
echo "Sicherheits-Updates einspielen"
angefangen
einspielen || abbruch paket "Ein Paket ließ sich nicht einspielen."
apt-get "${OPTIONEN[@]}" clean
rm -f "${LAEUFT}"

# Wie viele heikle Pakete warten? Alles, was anstünde, mit und ohne den Vorrang (nur gerechnet, nichts geändert)
zaehle() { apt-get "${OPTIONEN[@]}" -s "$@" upgrade | grep -c '^Inst ' || true; }
WARTEND=-1
if apt-get "${OPTIONEN[@]}" -o APT::Update::Error-Mode=any update && ALLE=$(zaehle) && OHNE=$(zaehle "${NUR[@]}"); then
	WARTEND=$((ALLE - OHNE))
fi
melde ok "${WARTEND}"
echo "Fertig. Heikle Pakete, die noch warten: ${WARTEND}"
