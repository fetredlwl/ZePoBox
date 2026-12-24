#!/bin/bash
# packaging/adresse.sh in einer erfundenen Umgebung: ändert nur bei einer gültigen Adresse etwas
set -euo pipefail
cd "$(dirname "$0")/.."
T=$(mktemp -d)
trap 'rm -rf "${T}"' EXIT
mkdir -p "${T}/bin" "${T}/etc/cloud/cloud.cfg.d" "${T}/var/lib/zepobox"
printf '#!/bin/sh\necho "$0 $*" | sed "s|.*/||" >> "%s/befehle"\n' "${T}" > "${T}/bin/hostnamectl"
cp "${T}/bin/hostnamectl" "${T}/bin/systemctl"
chmod +x "${T}/bin/"*
lauf() {
	printf '%s\n' "$1" > "${T}/var/lib/zepobox/adresse"
	printf '127.0.0.1\tlocalhost\n127.0.1.1\tzepobox\n' > "${T}/etc/hosts"
	rm -f "${T}/befehle"
	PATH="${T}/bin:${PATH}" ZEPOBOX_WURZEL="${T}" sh packaging/adresse.sh >/dev/null 2>&1
}
lauf leos-box
grep -qx 'hostnamectl set-hostname leos-box' "${T}/befehle"
grep -q 'restart avahi-daemon' "${T}/befehle"
grep -qxF "$(printf '127.0.1.1\tleos-box')" "${T}/etc/hosts"
grep -qxF "$(printf '127.0.0.1\tlocalhost')" "${T}/etc/hosts"
for falsch in '' '-x' 'x-' 'Leo' 'a b' 'a;reboot' 'a/b' '$(id)' localhost "$(printf 'x%.0s' $(seq 31))"; do
	if lauf "${falsch}"; then echo "FEHLER: „${falsch}“ angenommen"; exit 1; fi
	if [ -e "${T}/befehle" ] || ! grep -q 'zepobox' "${T}/etc/hosts"; then echo "FEHLER: „${falsch}“ hat etwas geändert"; exit 1; fi
done
echo "adresse.sh: wie erwartet"
