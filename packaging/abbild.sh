#!/bin/bash
# Baut das fertige SD-Karten-Abbild: Raspberry Pi OS Lite (64 Bit) mit der ZePoBox schon darauf.
# Läuft auf GitHub (ARM-Rechner, als root); die Box-Software kommt aus dem frisch gebauten Paket.
#
#   sudo bash packaging/abbild.sh zepobox-aarch64.tar.gz zepobox-sd-karte.img [nur-stabil]
#
# Mit „nur-stabil“ holt sich die Box später ausschließlich stabile Versionen; Entwicklung und benannte Stände bietet
# sie dann gar nicht an (KANAELE=stabil in /etc/zepobox/install.conf). Ohne Angabe stehen alle Kanäle zur Wahl.
#
# Das Abbild enthält kein WLAN, keinen Benutzer zum Anmelden und kein SSH: Die Box startet gleich mit dem
# Einrichtungsassistenten am Display (WLAN aus der Liste oder per WPS-Taste). Schlüssel und Kennungen
# entstehen erst auf der Box selbst, beim ersten Start; zwei Karten aus demselben Abbild teilen nichts.
#
# Ausgestattet für: Raspberry Pi 3 B+ mit Waveshare 4,3″ DSI und MupiHAT (wie die erste Box).

set -euo pipefail

PAKET=$(realpath "${1:?Paket fehlt}")
ZIEL=${2:?Ziel fehlt}
case "${3:-}" in
	"") KANAELE=--alle-kanaele ;;
	nur-stabil) KANAELE=--nur-stabil ;;
	*) echo "Unbekannt: $3 (möglich: nur-stabil)" >&2; exit 2 ;;
esac
QUELLE="https://downloads.raspberrypi.com/raspios_lite_arm64_latest"
MEHR_PLATZ=1536M # für die Pakete der Box; beim ersten Start wächst das System ohnehin auf die ganze Karte

[ "$(id -u)" = 0 ] || { echo "Bitte als root starten." >&2; exit 1; }
[ "$(uname -m)" = aarch64 ] || { echo "Nur auf einem ARM-Rechner (aarch64)." >&2; exit 1; }

schritt() { echo; echo "== $*"; }
# Auf GitHub als Hinweis in der Zusammenfassung zeigen (lesbar ohne Anmeldung)
hinweis() { echo "$*"; [ -z "${GITHUB_ACTIONS:-}" ] || echo "::notice title=Abbild::$*"; }
trap 'echo "::error title=Abbild fehlgeschlagen::Zeile ${LINENO}: ${BASH_COMMAND}"' ERR

ARBEIT=$(mktemp -d)
WURZEL="${ARBEIT}/wurzel"
LOOP=""
aufraeumen() {
	set +e
	for m in boot/firmware dev/pts dev proc sys run; do
		mountpoint -q "${WURZEL}/${m}" && umount -l "${WURZEL}/${m}"
	done
	mountpoint -q "${WURZEL}" && umount -l "${WURZEL}"
	[ -n "${LOOP}" ] && losetup -d "${LOOP}"
	rm -rf "${ARBEIT}"
}
trap aufraeumen EXIT

# ------------------------------------------------------------------------------------------------
schritt "Raspberry Pi OS Lite laden"
URL=$(curl -fsSIL -o /dev/null -w '%{url_effective}' "${QUELLE}")
echo "${URL}"
case "${URL}" in https://downloads.raspberrypi.com/*.img.xz) ;; *) echo "Unerwartete Adresse" >&2; exit 1 ;; esac
curl -fL --retry 3 -o "${ARBEIT}/os.img.xz" "${URL}"
SUMME=$(curl -fsSL --retry 3 "${URL}.sha256" | cut -d' ' -f1)
echo "${SUMME}  ${ARBEIT}/os.img.xz" | sha256sum -c -
xz -dc "${ARBEIT}/os.img.xz" > "${ZIEL}"
rm -f "${ARBEIT}/os.img.xz"
echo "${URL##*/}" > "${ARBEIT}/grundlage"

# ------------------------------------------------------------------------------------------------
schritt "Platz schaffen und einhängen"
truncate -s "+${MEHR_PLATZ}" "${ZIEL}"
LOOP=$(losetup -fP --show "${ZIEL}")
growpart "${LOOP}" 2
e2fsck -fy "${LOOP}p2" || [ $? -le 2 ]
resize2fs "${LOOP}p2"
mkdir -p "${WURZEL}"
mount "${LOOP}p2" "${WURZEL}"
mount "${LOOP}p1" "${WURZEL}/boot/firmware"
mount --bind /dev "${WURZEL}/dev"
mount --bind /dev/pts "${WURZEL}/dev/pts"
mount -t proc proc "${WURZEL}/proc"
mount -t sysfs sys "${WURZEL}/sys"
mount -t tmpfs tmpfs "${WURZEL}/run"

# Namensauflösung für apt (die echte Datei der Box kommt am Ende zurück)
RESOLV="${WURZEL}/etc/resolv.conf"
if [ -e "${RESOLV}" ] || [ -L "${RESOLV}" ]; then mv "${RESOLV}" "${RESOLV}.zepobox"; fi
cp -L /run/systemd/resolve/resolv.conf "${RESOLV}" 2>/dev/null || cp -L /etc/resolv.conf "${RESOLV}"
# Während des Bauens keine Dienste starten
printf '#!/bin/sh\nexit 101\n' > "${WURZEL}/usr/sbin/policy-rc.d"
chmod 0755 "${WURZEL}/usr/sbin/policy-rc.d"

# Kennung der Maschine so lassen, wie Raspberry Pi OS sie ausliefert (leer: entsteht beim ersten Start)
cp -a "${WURZEL}/etc/machine-id" "${ARBEIT}/machine-id"

hinweis "Grundlage: $(cat "${ARBEIT}/grundlage")"
hinweis "cmdline.txt: $(cat "${WURZEL}/boot/firmware/cmdline.txt")"
hinweis "Pakete: $(chroot "${WURZEL}" dpkg-query -W -f='${Package} ${Version}, ' cloud-init userconf-pi raspberrypi-sys-mods 2>/dev/null || true)"

# ------------------------------------------------------------------------------------------------
schritt "ZePoBox installieren"
cp "${PAKET}" "${WURZEL}/tmp/zepobox-aarch64.tar.gz"
mkdir "${ARBEIT}/paket"
tar -xzf "${PAKET}" -C "${ARBEIT}/paket"
cp "${ARBEIT}/paket/install.sh" "${WURZEL}/tmp/install.sh"
chroot "${WURZEL}" bash /tmp/install.sh --abbild --display ws-43 --mupihat "${KANAELE}" --paket /tmp/zepobox-aarch64.tar.gz
rm -f "${WURZEL}/tmp/install.sh" "${WURZEL}/tmp/zepobox-aarch64.tar.gz"

# ------------------------------------------------------------------------------------------------
schritt "Box-Einstellungen"
# Name im Netz (wie im Imager): http://zepobox.local
echo zepobox > "${WURZEL}/etc/hostname"
sed -i -E 's/^(127\.0\.1\.1[[:space:]]+).*/\1zepobox/' "${WURZEL}/etc/hosts"
grep -qE '^127\.0\.1\.1' "${WURZEL}/etc/hosts" || echo "127.0.1.1	zepobox" >> "${WURZEL}/etc/hosts"
# Deutsche Uhrzeit
ln -sf /usr/share/zoneinfo/Europe/Berlin "${WURZEL}/etc/localtime"
echo Europe/Berlin > "${WURZEL}/etc/timezone"
# WLAN-Land Deutschland (sonst bleibt das WLAN gesperrt oder auf wenige Kanäle beschränkt)
CMDLINE="${WURZEL}/boot/firmware/cmdline.txt"
grep -q 'cfg80211.ieee80211_regdom=' "${CMDLINE}" || sed -i '1 s/$/ cfg80211.ieee80211_regdom=DE/' "${CMDLINE}"
hinweis "cmdline.txt fertig: $(cat "${CMDLINE}")"
for f in "${WURZEL}"/var/lib/systemd/rfkill/*wlan; do
	if [ -e "${f}" ]; then echo 0 > "${f}"; fi
done
# Keine Frage nach Benutzer und Tastatur beim ersten Start: Die Box bedient man am Display,
# nicht an einer Konsole. (Wer doch SSH möchte, richtet es im Imager unter „Anpassung“ ein.)
chroot "${WURZEL}" systemctl mask userconfig.service 2>/dev/null || true

# ------------------------------------------------------------------------------------------------
schritt "Aufräumen"
rm -f "${WURZEL}/usr/sbin/policy-rc.d"
rm -f "${RESOLV}"
if [ -e "${RESOLV}.zepobox" ] || [ -L "${RESOLV}.zepobox" ]; then mv "${RESOLV}.zepobox" "${RESOLV}"; fi
# Woher jedes Paket stammt: Fassungen von Raspberry Pi („+rpt“) stehen über den Sicherheits-Updates von Debian
# shellcheck disable=SC2046
chroot "${WURZEL}" apt-cache policy $(chroot "${WURZEL}" dpkg-query -W -f='${binary:Package}\n') \
	| awk '/^[^ ]/ { p = $1; sub(/:$/, "", p) } /^ \*\*\* / { v = $2; if ((getline) > 0) print p, v, $2, $3 }' > "${ARBEIT}/paket-herkunft.txt" || true
echo "Paket-Herkunft (Paket Fassung Quelle Suite):"
cat "${ARBEIT}/paket-herkunft.txt"
hinweis "Pakete je Quelle: $(awk '{ z[$3 " " $4]++ } END { for (q in z) printf "%s: %d, ", q, z[q] }' "${ARBEIT}/paket-herkunft.txt")"
chroot "${WURZEL}" apt-get clean
rm -rf "${WURZEL}"/var/lib/apt/lists/*
# Kennungen entstehen auf jeder Box neu (wie bei Raspberry Pi OS selbst: dessen erster Start erledigt das)
cp -a "${ARBEIT}/machine-id" "${WURZEL}/etc/machine-id"
[ -L "${WURZEL}/var/lib/dbus/machine-id" ] || rm -f "${WURZEL}/var/lib/dbus/machine-id"
rm -rf "${WURZEL}"/var/lib/zepobox/.cache "${WURZEL}"/root/.bash_history
# Nichts aus der Box-Software darf schon Schlüssel oder Anmeldungen enthalten
# (erlaubt: Muster-Kacheln, Bluetooth-Einstellung, das erste Startbild und die Startdateien aus /etc/skel)
if find "${WURZEL}/var/lib/zepobox" -type f ! -name media.json ! -name '80-zepobox-bluetooth.conf' \
	! -path '*/zepobox/bilder/start-*.raw' ! -path '*/zepobox/bilder/naechstes' ! -path '*/zepobox/bilder/gezeigt' \
	! -name .bashrc ! -name .profile ! -name .bash_logout | grep -q .; then
	echo "Unerwartete Dateien in /var/lib/zepobox:" >&2
	find "${WURZEL}/var/lib/zepobox" -type f >&2
	exit 1
fi

hinweis "Eingeschaltet: $(ls "${WURZEL}/etc/systemd/system/multi-user.target.wants" | tr '\n' ' ')"
hinweis "ZePoBox-Version: $(cat "${WURZEL}/opt/zepobox/VERSION"), Kanal: $(cat "${WURZEL}/opt/zepobox/KANAL" 2>/dev/null || echo dev), $(grep '^KANAELE=' "${WURZEL}/etc/zepobox/install.conf"), Größe: $(du -sh --apparent-size "${ZIEL}" | cut -f1)"
grep -A20 '^# >>> ZePoBox' "${WURZEL}/boot/firmware/config.txt"

for m in boot/firmware dev/pts dev proc sys run; do umount "${WURZEL}/${m}"; done
umount "${WURZEL}"
# Freie Blöcke nullen: das gepackte Abbild wird deutlich kleiner
e2fsck -fy "${LOOP}p2" || [ $? -le 2 ]
zerofree "${LOOP}p2"
losetup -d "${LOOP}"
LOOP=""

ls -l "${ZIEL}"
echo "Fertig: ${ZIEL}"
