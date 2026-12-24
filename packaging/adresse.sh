#!/bin/sh
# Adresse der Box im Heimnetz ändern (Dienst zepobox-adresse, root): „leos-box“ -> http://leos-box.local
# Den Wunsch legt die Box in /var/lib/zepobox/adresse ab (Eltern-Seite › Über die Box). Er wird hier noch einmal geprüft.

set -eu
W="${ZEPOBOX_WURZEL:-}" # (nur für den Test: tests/adresse.sh)

NAME=$(head -c 64 "${W}/var/lib/zepobox/adresse" | head -n 1)
case "${NAME}" in
	"" | -* | *- | localhost | *[!a-z0-9-]*)
		echo "Ungültige Adresse, nichts geändert" >&2
		exit 1
		;;
esac
if [ "${#NAME}" -gt 30 ]; then
	echo "Adresse zu lang, nichts geändert" >&2
	exit 1
fi

# (zuerst /etc/hosts: Findet die Box ihren eigenen Namen nicht, warten manche Programme)
if grep -qE '^127\.0\.1\.1[[:space:]]' "${W}/etc/hosts"; then
	sed -i -E "s/^127\.0\.1\.1[[:space:]].*/127.0.1.1	${NAME}/" "${W}/etc/hosts"
else
	printf '127.0.1.1	%s\n' "${NAME}" >> "${W}/etc/hosts"
fi
# (cloud-init setzt sonst beim nächsten Start womöglich den alten Namen wieder)
if [ -d "${W}/etc/cloud/cloud.cfg.d" ]; then
	echo 'preserve_hostname: true' > "${W}/etc/cloud/cloud.cfg.d/99-zepobox-adresse.cfg"
fi
hostnamectl set-hostname "${NAME}"
# Im Netz bekannt machen
systemctl restart avahi-daemon.service
echo "Adresse der Box: ${NAME}.local"
