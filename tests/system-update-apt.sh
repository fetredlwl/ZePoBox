#!/bin/bash
# packaging/system-update.sh gegen das echte apt mit zwei eigenen kleinen Paketarchiven. NUR in einem Wegwerf-System
# (Testbox oder Container) als root: Es ersetzt dessen Paketquellen und spielt erfundene Pakete ein.
set -euo pipefail
[ "${ZEPOBOX_WEGWERF:-}" = ja ] || { echo "Nur in einem Wegwerf-System: ZEPOBOX_WEGWERF=ja" >&2; exit 2; }
SKRIPT=$(readlink -f "${1:-$(dirname "$0")/../packaging/system-update.sh}")
command -v gpg > /dev/null || { apt-get update -q && apt-get install -y -q --no-install-recommends gpg gpg-agent; } > /dev/null 2>&1
T=$(mktemp -d)
chmod 0755 "${T}"
export GNUPGHOME="${T}/gpg"
mkdir -m 0700 "${GNUPGHOME}"
gpg --batch -q --passphrase '' --quick-gen-key pruefung@example.invalid ed25519 sign never
gpg --batch --export > "${T}/schluessel.pgp"

paket() { # Name Version Quellpaket Ordner [weitere Zeile]
	local d="${T}/bau/$1_$2"
	mkdir -p "${d}/DEBIAN"
	printf 'Package: %s\nSource: %s\nVersion: %s\nArchitecture: all\nMaintainer: Pruefung <pruefung@example.invalid>\nDescription: erfunden\n' "$1" "$3" "$2" > "${d}/DEBIAN/control"
	[ -z "${5:-}" ] || echo "$5" >> "${d}/DEBIAN/control"
	mkdir -p "$4"
	dpkg-deb --root-owner-group -b "${d}" "$4/$1_$2_all.deb" > /dev/null
}
archiv() { # Ordner Suite Label
	local d="$1/dists/$2" teil f
	for teil in main contrib non-free non-free-firmware; do
		mkdir -p "${d}/${teil}/binary-all" "${d}/${teil}/binary-$(dpkg --print-architecture)"
		: > "${d}/${teil}/binary-all/Packages"
	done
	for f in "$1"/pool/*.deb; do
		dpkg-deb -f "${f}"
		printf 'Filename: pool/%s\nSize: %s\nSHA256: %s\n\n' "$(basename "${f}")" "$(stat -c %s "${f}")" "$(sha256sum "${f}" | cut -d' ' -f1)"
	done > "${d}/main/binary-all/Packages"
	for teil in main contrib non-free non-free-firmware; do
		cp "${d}/${teil}/binary-all/Packages" "${d}/${teil}/binary-$(dpkg --print-architecture)/Packages"
	done
	{
		printf 'Origin: Pruefung\nLabel: %s\nSuite: %s\nCodename: %s\nArchitectures: all %s\nComponents: main contrib non-free non-free-firmware\nDate: %s\nSHA256:\n' \
			"$3" "$2" "$2" "$(dpkg --print-architecture)" "$(LC_ALL=C date -Ru)"
		(cd "${d}" && for f in */*/Packages; do printf ' %s %s %s\n' "$(sha256sum "${f}" | cut -d' ' -f1)" "$(stat -c %s "${f}")" "${f}"; done)
	} > "${d}/Release"
	gpg --batch -q --clearsign -o "${d}/InRelease" "${d}/Release"
}
CODENAME=$(sed -n 's/^VERSION_CODENAME=//p' /etc/os-release)
# installiert ist überall 1; die Sicherheitsquelle hat 2 von „harmlos“ und von „tonteil“ (Quelle bluez) und ein
# „stoerer“ 2, der nur ginge, wenn „opfer“ entfernt würde; die normale Quelle hat 2 von „anders“
for p in harmlos:harmlos tonteil:bluez anders:anders stoerer:stoerer opfer:opfer; do
	paket "${p%:*}" 1 "${p#*:}" "${T}/alt"
done
paket harmlos 2 harmlos "${T}/sicher/pool"
paket tonteil 2 bluez "${T}/sicher/pool"
paket stoerer 2 stoerer "${T}/sicher/pool" "Conflicts: opfer"
paket anders 2 anders "${T}/normal/pool"
archiv "${T}/sicher" "${CODENAME}-security" Pruefung-Security
archiv "${T}/normal" "${CODENAME}" Pruefung
dpkg -i "${T}"/alt/*.deb > /dev/null

rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*
printf 'Types: deb\nURIs: file:%s\nSuites: %s\nComponents: main\nSigned-By: %s\n\n' \
	"${T}/normal" "${CODENAME}" "${T}/schluessel.pgp" "${T}/sicher" "${CODENAME}-security" "${T}/schluessel.pgp" > /etc/apt/sources.list.d/pruefung.sources
mkdir "${T}/bin"
printf '#!/bin/sh\necho yes\n' > "${T}/bin/timedatectl"
chmod +x "${T}/bin/timedatectl"

FEHLER=0
pruefe() { if eval "$2" > /dev/null 2>&1; then echo "ok      $1"; else echo "FEHLER  $1"; FEHLER=1; fi; }
version() { dpkg-query -W -f='${Version}' "$1"; }
ENDE=0
PATH="${T}/bin:${PATH}" ZEPOBOX_SICHERHEITSQUELLE="file:${T}/sicher" ZEPOBOX_SCHLUESSEL="${T}/schluessel.pgp" bash "${SKRIPT}" > "${T}/ausgabe" 2>&1 || ENDE=$?
pruefe "Lauf klappt" '[ $ENDE = 0 ]'
pruefe "Sicherheits-Fassung ist da" '[ "$(version harmlos)" = 2 ]'
pruefe "heikles Paket (Quelle bluez) bleibt liegen" '[ "$(version tonteil)" = 1 ]'
pruefe "was nur in der normalen Quelle neu ist, bleibt liegen" '[ "$(version anders)" = 1 ]'
pruefe "nichts wird entfernt" '[ "$(version opfer)" = 1 ] && [ "$(version stoerer)" = 1 ]'
pruefe "ein heikles Paket wartet" 'grep -qx "wartend=1" /var/lib/zepobox-system/stand'
pruefe "Stand ist ok" 'grep -qx "ergebnis=ok" /var/lib/zepobox-system/stand'
[ "${FEHLER}" = 0 ] || cat "${T}/ausgabe" /var/lib/zepobox-system/stand
exit "${FEHLER}"
