#!/bin/bash
# ZePoBox auf einer frischen Karte mit Raspberry Pi OS Lite (Trixie, 64 Bit) einrichten.
#
#   curl -fsSLO https://raw.githubusercontent.com/fetredlwl/ZePoBox/main/packaging/install.sh
#   sudo bash install.sh --display ws-43 --mupihat
#
# Optionen:
#   --display ws-43        Waveshare 4.3" DSI (800×480) einschalten
#   --mupihat              MupiHAT: Verstärker (MAX98357A), Ein-/Aus-Taster, Strom aus nach dem Herunterfahren
#   --import DATEI         Kacheln aus der data.json einer MuPiBox übernehmen
#   --paket DATEI          eigenes Paket (zepobox-aarch64.tar.gz) statt des Entwicklungsstands von GitHub
#   --nur-stabil           die Box nimmt nur stabile Versionen; andere bietet sie gar nicht erst an
#   --alle-kanaele         das wieder aufheben: stabil, Entwicklung und benannte Stände stehen zur Wahl (Vorgabe)
#   --update               wie bei der ersten Installation (Optionen aus /etc/zepobox/install.conf), ohne Fragen
#   --abbild               für das fertige SD-Karten-Abbild (läuft in einer chroot-Umgebung: nichts starten, nur einschalten)
#
# Das Skript kann mehrmals laufen (z. B. für ein Update): es ändert nur, was noch fehlt.
# Danach führt die Box am Display durch die Einrichtung; Spotify und Inhalte gehen auf dem Handy (QR-Code).

set -euo pipefail

REPO="fetredlwl/ZePoBox"
QUELLE="https://github.com/${REPO}/releases"
DISPLAY_MODEL=""
MUPIHAT=0
IMPORT=""
PAKET=""
UPDATE=0
ABBILD=0
KANAELE=""

while [ $# -gt 0 ]; do
	case "$1" in
		--display) DISPLAY_MODEL="${2:-}"; shift 2 ;;
		--mupihat) MUPIHAT=1; shift ;;
		--import) IMPORT="${2:-}"; shift 2 ;;
		--paket) PAKET="${2:-}"; shift 2 ;;
		--nur-stabil) KANAELE=stabil; shift ;;
		--alle-kanaele) KANAELE=alle; shift ;;
		--update) UPDATE=1; shift ;;
		--abbild) ABBILD=1; shift ;;
		-h | --help) sed -n '2,19p' "$0"; exit 0 ;;
		*) echo "Unbekannte Option: $1" >&2; exit 2 ;;
	esac
done

# 16-mal dieselbe Zahl, mit Komma (alle Farben der Textkonsole gleich)
gleich() { printf "$1%.0s," 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; printf '%s' "$1"; }
schritt() { echo; echo "== $*"; }
warnung() { echo "!! $*" >&2; }
# Dienste einschalten; auf der laufenden Box auch gleich starten (im Abbild läuft noch nichts)
einschalten() {
	if [ "${ABBILD}" = 1 ]; then systemctl enable "$@"; else systemctl enable --now "$@"; fi
}

[ "$(id -u)" = 0 ] || { echo "Bitte mit sudo starten." >&2; exit 1; }
[ "${ABBILD}" = 0 ] || [ -n "${PAKET}" ] || { echo "--abbild braucht --paket" >&2; exit 2; }
[ "$(uname -m)" = aarch64 ] || { echo "Nur für 64-Bit-Systeme (aarch64), hier: $(uname -m)" >&2; exit 1; }
if ! grep -q 'VERSION_CODENAME=trixie' /etc/os-release; then
	warnung "Gedacht für Raspberry Pi OS Trixie; dieses System ist ein anderes. Es geht trotzdem weiter."
fi
# Optionen der ersten Installation merken (für Updates)
INSTALL_CONF=/etc/zepobox/install.conf
if [ "${UPDATE}" = 1 ] && [ -f "${INSTALL_CONF}" ]; then
	DISPLAY_MODEL=$(sed -n 's/^DISPLAY_MODEL=\([a-z0-9-]*\)$/\1/p' "${INSTALL_CONF}")
	MUPIHAT=$(sed -n 's/^MUPIHAT=\([01]\)$/\1/p' "${INSTALL_CONF}")
	MUPIHAT=${MUPIHAT:-0}
fi
# (die Kanäle bleiben auch bei einer Installation von Hand, wie sie waren, bis jemand etwas anderes angibt)
if [ -z "${KANAELE}" ]; then KANAELE=$(sed -n 's/^KANAELE=\(stabil\|alle\)$/\1/p' "${INSTALL_CONF}" 2>/dev/null || true); fi
KANAELE=${KANAELE:-alle}
if [ "${KANAELE}" = stabil ]; then PAKET_URL="${QUELLE}/latest/download/zepobox-aarch64.tar.gz"; else PAKET_URL="${QUELLE}/download/dev/zepobox-aarch64.tar.gz"; fi
case "${DISPLAY_MODEL}" in "" | ws-43) ;; *) echo "Unbekanntes Display: ${DISPLAY_MODEL} (bekannt: ws-43)" >&2; exit 2 ;; esac

BOOT_CONFIG=/boot/firmware/config.txt
[ -f "${BOOT_CONFIG}" ] || BOOT_CONFIG=/boot/config.txt

# ------------------------------------------------------------------------------------------------
schritt "Pakete installieren"
export DEBIAN_FRONTEND=noninteractive
# Nur was fehlt: Ein Update der ZePoBox erneuert nicht nebenbei PipeWire oder mpv (die Rückkehr zur vorigen Version holte sie
# nicht zurück). Das macht „Betriebssystem aktualisieren“. Fehlt nichts, braucht es auch keine Paketquellen.
fehlende() { # Paket …
	local p
	for p in "$@"; do
		[ "$(dpkg-query -W -f='${db:Status-Status}' "${p}" 2>/dev/null || true)" = installed ] || echo "${p}"
	done
}
mapfile -t FEHLT < <(fehlende \
	pipewire wireplumber pipewire-pulse pipewire-alsa libspa-0.2-bluetooth dbus-user-session \
	mpv libinput10 libxkbcommon0 libudev1 libssl3t64 libfontconfig1 fonts-dejavu-core avahi-daemon avahi-utils \
	network-manager bluez rfkill \
	gpiod polkitd ca-certificates curl tar \
	libegl1 libegl-mesa0 libgles2 libgbm1 libgl1-mesa-dri)
# Firmware für WLAN-Sticks (Realtek, MediaTek, Atheros); ohne sie bleibt ein Stick stumm, obwohl der Treiber da ist
mapfile -t FIRMWARE < <(fehlende firmware-realtek firmware-misc-nonfree firmware-atheros)
if [ "${#FEHLT[@]}" -gt 0 ]; then
	echo "Es fehlen: ${FEHLT[*]}"
	if ! { apt-get update -q && apt-get install -y -q --no-install-recommends "${FEHLT[@]}"; }; then
		echo "Diese Pakete ließen sich nicht holen: ${FEHLT[*]}. Ist die Box online? Es bleibt alles, wie es ist." >&2
		exit 1
	fi
fi
if [ "${#FIRMWARE[@]}" -gt 0 ]; then
	{ [ "${#FEHLT[@]}" -gt 0 ] || apt-get update -q; } && apt-get install -y -q --no-install-recommends "${FIRMWARE[@]}" 2>/dev/null \
		|| warnung "Firmware für WLAN-Sticks nicht verfügbar (non-free-firmware fehlt in den Paketquellen?)"
fi

# ------------------------------------------------------------------------------------------------
schritt "Benutzer zepobox"
for g in audio video input render gpio bluetooth netdev systemd-journal; do getent group "$g" >/dev/null || groupadd --system "$g"; done
if ! id zepobox >/dev/null 2>&1; then
	useradd --system --create-home --home-dir /var/lib/zepobox --shell /usr/sbin/nologin zepobox
fi
usermod -a -G audio,video,input,render,gpio,bluetooth,netdev,systemd-journal zepobox
ZUID=$(id -u zepobox)
# Eigenes PipeWire für zepobox, gleich beim Hochfahren (ohne Anmeldung). Im Abbild läuft logind
# noch nicht: dann genügt die Datei, die loginctl sonst anlegt.
if [ "${ABBILD}" = 1 ] || ! loginctl enable-linger zepobox 2>/dev/null; then
	install -d -m 0755 /var/lib/systemd/linger
	touch /var/lib/systemd/linger/zepobox
fi
install -d -o zepobox -g zepobox -m 0755 /var/lib/zepobox /var/cache/zepobox
install -d -m 0755 /etc/zepobox /opt/zepobox
printf 'DISPLAY_MODEL=%s\nMUPIHAT=%s\nKANAELE=%s\n' "${DISPLAY_MODEL}" "${MUPIHAT}" "${KANAELE}" > "${INSTALL_CONF}"
# Dasselbe Recht wie in zepobox.service für PipeWire und WirePlumber selbst: Ton in Echtzeit, ohne RTKit
# (gilt ab dem nächsten Einschalten; jetzt neu starten hieße, den Ton mitten im Update abzureißen)
install -d -m 0755 "/etc/systemd/system/user@${ZUID}.service.d"
cat > "/etc/systemd/system/user@${ZUID}.service.d/zepobox-ton.conf" <<'EOF'
[Service]
LimitRTPRIO=95
LimitNICE=-19
LimitMEMLOCK=64M
EOF
# Bluetooth-Kopfhörer auch ohne angemeldeten Benutzer am Display (WirePlumber prüft sonst den „Sitz“)
# Die Ton-Einstellung liegt in /etc.
# Die alte Stelle (bis 0.0.24, hätte Vorrang) räumt der Benutzer zepobox selbst weg.
WP_CONF=/etc/wireplumber/wireplumber.conf.d/80-zepobox-bluetooth.conf
WP_VORHER=$(cat "${WP_CONF}" 2>/dev/null || true)
setpriv --reuid=zepobox --regid=zepobox --clear-groups rm -f -- /var/lib/zepobox/.config/wireplumber/wireplumber.conf.d/80-zepobox-bluetooth.conf \
	|| warnung "Alte Einstellung für WirePlumber ließ sich nicht entfernen"
install -d -m 0755 /etc/wireplumber/wireplumber.conf.d
cat > "${WP_CONF}" <<'EOF'
# ZePoBox: Bluetooth-Ton ohne Anmeldung (die Box läuft als Dienst)
wireplumber.profiles = {
  main = {
    monitor.bluez.seat-monitoring = disabled
    # Nur für Desktop-PCs: Kameras und die Rechte-Abfrage. Auf der Box fehlen die Gegenstücke, WirePlumber suchte sie
    # bei jedem Start vergeblich und schrieb sechs Fehler ins Protokoll (24.12.2026)
    monitor.v4l2 = disabled
    monitor.libcamera = disabled
    support.portal-permissionstore = disabled
    script.client.access-portal = disabled
  }
}
# Die Lautstärke regelt nur die Box. Sonst regelt sie der Kopfhörer („absolute Lautstärke“), und je nach Gerät tat
# „lauter“ erst nichts und dann viel auf einmal (Rückmeldung 24.12.2026)
monitor.bluez.properties = {
  bluez5.enable-hw-volume = false
}
# Ein neuer Ausgang beginnt leise (15 %, als Zahl 0,15 hoch 3), bis die Box ihn stellt. Die Vorgabe sind 40 %
# (Rückmeldung 27.12.2026: nach dem Neustart sehr laut)
wireplumber.settings = {
  device.routes.default-sink-volume = 0.003375
}
# WirePlumber merkt sich keine Lautstärke der Abspieler. Es führt mpv und Soloist unter demselben Namen („Music“): Stand der eine
# beim stummen Vorspulen auf 0, war danach auch der andere stumm, auch nach dem Neustart (Rückmeldung 28.12.2026). Nur für die
# Abspieler, nicht für die Ausgänge: Ein Ausgang ohne Regler am Gerät käme sonst nach jedem Neustart mit 100 % wieder
stream.rules = [
  {
    matches = [ { media.class = "~Stream/.*" } ]
    actions = { update-props = { state.restore-props = false } }
  }
]
EOF
chmod 0644 "${WP_CONF}"
# (WirePlumber liest das nur beim Start; ein Update startet die Box nicht immer neu)
if [ "${ABBILD}" != 1 ] && [ "${WP_VORHER}" != "$(cat "${WP_CONF}")" ]; then
	# (die schon gemerkte 0 der Abspieler auch löschen, sonst wäre eine ältere Version gleich wieder stumm. Dabei muss WirePlumber
	# stehen, es schreibt die Datei beim Beenden)
	WP_GEMERKT=/var/lib/zepobox/.local/state/wireplumber/stream-properties
	systemctl --user -M zepobox@ stop wireplumber.service 2>/dev/null || true
	# (ebenfalls als zepobox: Die Datei liegt in seinem Ordner)
	[ ! -f "${WP_GEMERKT}" ] || setpriv --reuid=zepobox --regid=zepobox --clear-groups sed -i '/^Output\/Audio:/d' "${WP_GEMERKT}" || true
	systemctl --user -M zepobox@ start wireplumber.service 2>/dev/null \
		|| warnung "WirePlumber nicht neu gestartet: Die Bluetooth-Lautstärke stimmt erst nach dem nächsten Einschalten"
fi
# BlueZ einstellen (/etc/bluetooth/main.conf; gilt nach dem nächsten Start von bluetoothd):
#  Experimental        Akkustand der Kopfhörer meldet BlueZ nur damit
#  AlwaysPairable      Kopplungen werden auch ohne laufendes Kopplungsprogramm dauerhaft gespeichert (sonst musste
#                      man Kopfhörer immer wieder neu koppeln, Rückmeldung 24.12.2026)
#  JustWorksRepairing  hat der Kopfhörer seinen Schlüssel vergessen (z. B. am Handy neu gekoppelt), koppelt er ohne Hilfe neu
#  FastConnectable     ein Kopfhörer, der angeht, findet die Box schneller
#  AutoEnable          Bluetooth ist nach dem Einschalten an
bt_conf_geaendert=0
bt_setzen() { # Abschnitt Schlüssel Wert
	local f=/etc/bluetooth/main.conf
	[ -f "$f" ] || return 0
	grep -qE "^[[:space:]]*$2[[:space:]]*=[[:space:]]*$3[[:space:]]*$" "$f" && return 0
	if grep -qE "^#?[[:space:]]*$2[[:space:]]*=" "$f"; then
		sed -i -E "0,/^#?[[:space:]]*$2[[:space:]]*=.*/s//$2 = $3/" "$f"
	elif grep -qE "^\[$1\][[:space:]]*$" "$f"; then
		sed -i "s/^\[$1\][[:space:]]*$/[$1]\n$2 = $3/" "$f"
	else
		printf '\n[%s]\n%s = %s\n' "$1" "$2" "$3" >> "$f"
	fi
	bt_conf_geaendert=1
}
bt_setzen General Experimental true
bt_setzen General AlwaysPairable true
bt_setzen General JustWorksRepairing always
bt_setzen General FastConnectable true
bt_setzen Policy AutoEnable true
if [ "${bt_conf_geaendert}" = 1 ] && [ "${ABBILD}" != 1 ]; then
	systemctl try-restart bluetooth.service 2>/dev/null || true
fi
einschalten bluetooth.service NetworkManager.service 2>/dev/null || true

# ------------------------------------------------------------------------------------------------
schritt "ZePoBox holen"
ARBEIT=$(mktemp -d)
trap 'rm -rf "${ARBEIT}"' EXIT
if [ -n "${PAKET}" ]; then
	cp "${PAKET}" "${ARBEIT}/paket.tar.gz"
else
	curl -fL --retry 3 -o "${ARBEIT}/paket.tar.gz" "${PAKET_URL}"
fi
mkdir "${ARBEIT}/inhalt"
tar -xzf "${ARBEIT}/paket.tar.gz" -C "${ARBEIT}/inhalt"
# Jede Datei erst daneben schreiben, auf die Karte bringen und dann umbenennen: Fällt mitten im Update der Strom aus,
# ist sie noch ganz alt oder schon ganz neu (sonst startet die Box nicht mehr oder kann sich nicht mehr aktualisieren)
ersetzen() { # Rechte Quelle Ziel
	install -m "$1" "$2" "$3.neu"
	sync "$3.neu"
	mv -f "$3.neu" "$3"
}
# Prüfdienst für ein Update, das Strom oder Neustart unterbricht (packaging/pruefen.sh). Er und der Merker kommen vor dem
# Programm: Beim ersten Mal läuft noch ein update.sh, das beides nicht kennt
if [ -f "${ARBEIT}/inhalt/pruefen.sh" ]; then
	ersetzen 0755 "${ARBEIT}/inhalt/pruefen.sh" /opt/zepobox/pruefen.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-pruefen.service" /etc/systemd/system/zepobox-pruefen.service
	systemctl daemon-reload
	systemctl enable zepobox-pruefen.service
	# (nur wenn das gesicherte Programm wirklich das bisherige ist, also gerade eben gesichert wurde)
	if [ "${UPDATE}" = 1 ] && [ ! -f /opt/zepobox/unbestaetigt ] && cmp -s /opt/zepobox/zepobox /opt/zepobox/zepobox.vorher; then
		echo 0 > /opt/zepobox/unbestaetigt
	fi
fi
ersetzen 0755 "${ARBEIT}/inhalt/zepobox" /opt/zepobox/zepobox
ersetzen 0644 "${ARBEIT}/inhalt/config.example.toml" /opt/zepobox/config.example.toml
ersetzen 0644 "${ARBEIT}/inhalt/media.example.json" /opt/zepobox/media.example.json
ersetzen 0755 "${ARBEIT}/inhalt/update.sh" /opt/zepobox/update.sh
ersetzen 0644 "${ARBEIT}/inhalt/zepobox-update.service" /etc/systemd/system/zepobox-update.service
if [ -f "${ARBEIT}/inhalt/system-update.sh" ]; then
	ersetzen 0755 "${ARBEIT}/inhalt/system-update.sh" /opt/zepobox/system-update.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-system-update.service" /etc/systemd/system/zepobox-system-update.service
fi
if [ -f "${ARBEIT}/inhalt/poweruser.sh" ]; then
	# (Testmodus des Entwicklers: Der Dienst tut nur mit einer von ihm unterschriebenen Freigabe etwas. Der Zeitgeber
	# wird hier nicht eingeschaltet, das macht poweruser.sh selbst)
	ersetzen 0755 "${ARBEIT}/inhalt/poweruser.sh" /opt/zepobox/poweruser.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-poweruser.service" /etc/systemd/system/zepobox-poweruser.service
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-poweruser.timer" /etc/systemd/system/zepobox-poweruser.timer
fi
if [ -f "${ARBEIT}/inhalt/POWERUSER" ]; then ersetzen 0644 "${ARBEIT}/inhalt/POWERUSER" /opt/zepobox/POWERUSER; else rm -f /opt/zepobox/POWERUSER; fi
if [ -f "${ARBEIT}/inhalt/VERSION" ]; then ersetzen 0644 "${ARBEIT}/inhalt/VERSION" /opt/zepobox/VERSION; fi
# Woher diese Version kommt (steht im Paket: „dev“, „stabil v1.0“ oder „tag dev-2026-12-23“)
if [ -f "${ARBEIT}/inhalt/KANAL" ]; then ersetzen 0644 "${ARBEIT}/inhalt/KANAL" /opt/zepobox/KANAL; fi
echo "Version: $(cat /opt/zepobox/VERSION 2>/dev/null || echo unbekannt), Kanal: $(cat /opt/zepobox/KANAL 2>/dev/null || echo dev), erlaubt: ${KANAELE}"

[ -f /etc/zepobox/config.toml ] || ersetzen 0644 /opt/zepobox/config.example.toml /etc/zepobox/config.toml

# ------------------------------------------------------------------------------------------------
schritt "Kacheln"
if [ -n "${IMPORT}" ]; then
	/opt/zepobox/zepobox --import-mupibox "${IMPORT}" /var/lib/zepobox/media.json
	chown -h zepobox:zepobox /var/lib/zepobox/media.json
elif [ ! -f /var/lib/zepobox/media.json ]; then
	install -o zepobox -g zepobox -m 0644 /opt/zepobox/media.example.json /var/lib/zepobox/media.json
	warnung "Noch keine eigenen Kacheln: /var/lib/zepobox/media.json ist nur ein Muster."
	warnung "Übernehmen aus einer MuPiBox: sudo bash install.sh --import /pfad/zur/data.json"
else
	echo "media.json bleibt, wie sie ist"
fi

# ------------------------------------------------------------------------------------------------
schritt "Rechte: Ausschalten, Neustart, WLAN, Update, Display-Licht"
cat > /etc/polkit-1/rules.d/50-zepobox.rules <<'EOF'
// ZePoBox (Benutzer zepobox) darf genau das, was die Box braucht – sonst nichts:
polkit.addRule(function (action, subject) {
	if (subject.user != "zepobox") {
		return polkit.Result.NOT_HANDLED;
	}
	// Ausschalten und neu starten (Schlaftimer, Taster, Eltern-App)
	if (action.id.indexOf("org.freedesktop.login1.power-off") == 0 || action.id.indexOf("org.freedesktop.login1.reboot") == 0) {
		return polkit.Result.YES;
	}
	// WLAN suchen, verbinden, vergessen (Display und Eltern-App)
	if (action.id.indexOf("org.freedesktop.NetworkManager.") == 0) {
		return polkit.Result.YES;
	}
	// Das Update der ZePoBox, das des Betriebssystems, die Lampe im Schalter, die Adresse der Box und der Testmodus des Entwicklers
	// (nur diese Dienste, nur starten; der Testmodus prüft selbst, ob er freigegeben ist)
	if (action.id == "org.freedesktop.systemd1.manage-units" && action.lookup("verb") == "start" &&
		(action.lookup("unit") == "zepobox-update.service" || action.lookup("unit") == "zepobox-system-update.service" || action.lookup("unit") == "zepobox-led.service" ||
		action.lookup("unit") == "zepobox-adresse.service" ||
		action.lookup("unit") == "zepobox-poweruser.service")) {
		return polkit.Result.YES;
	}
	return polkit.Result.NOT_HANDLED;
});
EOF
# WLAN per WPS-Taste: mit wpa_supplicant nur über dessen WPS-Teil sprechen (Zugangsdaten holen, nicht speichern)
cat > /etc/dbus-1/system.d/zepobox-wps.conf <<'EOF'
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-BUS Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<!-- ZePoBox: WLAN per WPS-Taste am Router (Benutzer zepobox) -->
<busconfig>
  <policy user="zepobox">
    <allow send_destination="fi.w1.wpa_supplicant1" send_interface="fi.w1.wpa_supplicant1" send_member="GetInterface"/>
    <allow send_destination="fi.w1.wpa_supplicant1" send_interface="fi.w1.wpa_supplicant1.Interface.WPS"/>
    <allow send_destination="fi.w1.wpa_supplicant1" send_interface="org.freedesktop.DBus.Properties"/>
    <allow receive_sender="fi.w1.wpa_supplicant1"/>
  </policy>
</busconfig>
EOF
cat > /etc/udev/rules.d/90-zepobox-backlight.rules <<'EOF'
# ZePoBox schaltet das Display-Licht (Gruppe video)
SUBSYSTEM=="backlight", RUN+="/bin/sh -c 'chgrp video /sys%p/brightness /sys%p/bl_power; chmod g+w /sys%p/brightness /sys%p/bl_power'"
EOF
if [ "${ABBILD}" = 0 ]; then
	udevadm control --reload || true
	udevadm trigger --subsystem-match=backlight || true
fi

# ------------------------------------------------------------------------------------------------
# Den eigenen Block dort ersetzen, wo er steht, sonst hinten anfügen. Nie verschieben: Eine andere Reihenfolge sähe wie eine Änderung
# aus, die Box startete neu, bevor das Update die neue Version geprüft hat, und eine kaputte bliebe drauf
block_einsetzen() { # Datei Block
	awk -v block="$2" '
		function ausgeben(z) { while ((getline z < block) > 0) print z; close(block); da = 1 }
		/^# >>> ZePoBox/ { drin = 1; if (!da) ausgeben(); next }
		/^# <<< ZePoBox/ { drin = 0; next }
		!drin { print }
		END { if (!da) ausgeben() }' "$1"
}
schritt "Boot-Einstellungen (${BOOT_CONFIG})"
[ -f "${BOOT_CONFIG}.vor-zepobox" ] || cp -p "${BOOT_CONFIG}" "${BOOT_CONFIG}.vor-zepobox"
NEU=$(mktemp) BLOCK=$(mktemp)
cp "${BOOT_CONFIG}" "${NEU}"
if [ "${MUPIHAT}" = 1 ]; then
	# Nur der Verstärker des MupiHAT als Tonausgabe: Ton über HDMI und den Klinkenstecker aus
	sed -i -E 's/^[[:space:]]*dtoverlay=vc4-kms-v3d[[:space:]]*$/dtoverlay=vc4-kms-v3d,noaudio/' "${NEU}"
	sed -i -E 's/^[[:space:]]*dtparam=audio=on[[:space:]]*$/dtparam=audio=off/' "${NEU}"
fi
if [ "${DISPLAY_MODEL}" = ws-43 ]; then
	# Raspberry Pi OS sucht das Display sonst selbst: Das Waveshare gibt sich als offizielles 7″-Display aus, die
	# Firmware lädt dessen Overlay zusätzlich zu unserem. Dann meldet der Kernel „failed to add DSI device -17“
	# und das Bild verwischt (die MuPiBox hat diese Zeile nicht)
	sed -i -E 's/^[[:space:]]*display_auto_detect=1[[:space:]]*$/display_auto_detect=0/' "${NEU}"
fi
# (ohne den eigenen Block: Was darin steht, zählt nicht als schon vorhanden)
OHNE=$(sed '/^# >>> ZePoBox/,/^# <<< ZePoBox/d' "${NEU}")
grep -qE '^[[:space:]]*dtoverlay=vc4-kms-v3d' <<< "${OHNE}" || KMS_FEHLT=1
{
	echo "# >>> ZePoBox (install.sh schreibt diesen Block neu)"
	echo "[all]"
	[ "${KMS_FEHLT:-0}" = 1 ] && { [ "${MUPIHAT}" = 1 ] && echo "dtoverlay=vc4-kms-v3d,noaudio" || echo "dtoverlay=vc4-kms-v3d"; }
	echo "disable_splash=1"
	if [ "${DISPLAY_MODEL}" = ws-43 ]; then
		# (Nicht das Overlay des offiziellen 7″-Displays: dessen Taktung nimmt das Waveshare nicht ganz an,
		# dann reißen Schrift und Kanten zeilenweise aus und das Bild zittert. Eigenes Overlay seit Kernel 6.6.)
		echo "# Waveshare 4.3\" DSI, 800×480"
		echo "display_auto_detect=0"
		echo "dtoverlay=vc4-kms-dsi-waveshare-800x480"
	fi
	if [ "${MUPIHAT}" = 1 ]; then
		echo "# MupiHAT: Verstärker MAX98357A über I2S, Strom aus nach dem Herunterfahren (KILL an GPIO 4)"
		echo "dtparam=i2c_arm=on"
		echo "dtparam=i2c_arm_baudrate=50000"
		echo "dtoverlay=max98357a,sdmode-pin=16"
		echo "dtoverlay=i2s-mmap"
		grep -qE '^[[:space:]]*dtoverlay=.*gpio-(poweroff|shutdown)' <<< "${OHNE}" || echo "dtoverlay=gpio-poweroff,gpiopin=4,active_low=1"
	fi
	echo "# <<< ZePoBox"
} > "${BLOCK}"
block_einsetzen "${NEU}" "${BLOCK}" > "${BLOCK}.ganz" && mv "${BLOCK}.ganz" "${NEU}"
if ! cmp -s "${NEU}" "${BOOT_CONFIG}"; then
	cp "${NEU}" "${BOOT_CONFIG}"
	NEUSTART=1
	echo "geändert (alte Fassung: ${BOOT_CONFIG}.vor-zepobox)"
else
	echo "unverändert"
fi
rm -f "${NEU}" "${BLOCK}"
# Adresse der Box im Heimnetz (Eltern-App › Über die Box)
if [ -f "${ARBEIT}/inhalt/adresse.sh" ]; then
	ersetzen 0755 "${ARBEIT}/inhalt/adresse.sh" /opt/zepobox/adresse.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-adresse.service" /etc/systemd/system/zepobox-adresse.service
fi
# Lampe im Ein-/Ausschalter: eigener Block, den auch die Eltern-App ändern kann (led.sh)
if [ -f "${ARBEIT}/inhalt/led.sh" ]; then
	ersetzen 0755 "${ARBEIT}/inhalt/led.sh" /opt/zepobox/led.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-led.service" /etc/systemd/system/zepobox-led.service
	if [ "$(BOOT_CONFIG="${BOOT_CONFIG}" sh /opt/zepobox/led.sh --config)" = geaendert ]; then
		NEUSTART=1
		echo "Lampe im Schalter eingetragen"
	fi
fi
# MupiHAT: I2C für Programme freigeben (Ladechip unter 0x6b, wie in der MuPiBox)
if [ "${MUPIHAT}" = 1 ]; then
	echo i2c-dev > /etc/modules-load.d/zepobox-mupihat.conf
else
	rm -f /etc/modules-load.d/zepobox-mupihat.conf
fi

# Kein Text auf dem Display: Meldungen beim Hochfahren auf eine unsichtbare Konsole (tty3), kein Logo, kein
# blinkender Cursor, und die Konsole schaltet das Display nie von selbst dunkel. (Über die serielle Schnittstelle
# bleibt alles lesbar.)
CMDLINE="$(dirname "${BOOT_CONFIG}")/cmdline.txt"
if [ -f "${CMDLINE}" ]; then
	[ -f "${CMDLINE}.vor-zepobox" ] || cp -p "${CMDLINE}" "${CMDLINE}.vor-zepobox"
	ZEILE=$(head -n 1 "${CMDLINE}" | tr -d '\r')
	NEUE_ZEILE=""
	for wort in ${ZEILE}; do
		case "${wort}" in
			console=tty[0-9]*) wort="console=tty3" ;;
		esac
		NEUE_ZEILE="${NEUE_ZEILE:+${NEUE_ZEILE} }${wort}"
	done
	# (die leere Konsole ist himmelblau statt schwarz: das Startbild kommt einen Augenblick später)
	for wort in console=tty3 quiet loglevel=3 logo.nologo vt.global_cursor_default=0 consoleblank=0 \
		vt.default_red="$(gleich 155)" vt.default_grn="$(gleich 216)" vt.default_blu="$(gleich 238)" \
		systemd.show_status=false rd.systemd.show_status=false udev.log_level=3 rd.udev.log_level=3; do
		schluessel=${wort%%=*}
		case " ${NEUE_ZEILE} " in
			*" ${schluessel}="* | *" ${schluessel} "*) ;;
			*) NEUE_ZEILE="${NEUE_ZEILE} ${wort}" ;;
		esac
	done
	if [ "${NEUE_ZEILE}" != "${ZEILE}" ]; then
		printf '%s\n' "${NEUE_ZEILE}" > "${CMDLINE}"
		NEUSTART=1
		echo "cmdline.txt: Startmeldungen ausgeblendet (alte Fassung: ${CMDLINE}.vor-zepobox)"
	fi
fi

# Schalter für die Anzeige (am PC auf der Boot-Partition der Karte zu ändern, ohne SSH); bleibt bei Updates erhalten
ANZEIGE_DATEI="$(dirname "${BOOT_CONFIG}")/zepobox-anzeige.txt"
if [ ! -e "${ANZEIGE_DATEI}" ]; then
	cat > "${ANZEIGE_DATEI}" <<'EOF2'
# ZePoBox: Einstellungen der Anzeige. Normal bleibt alles mit # davor.
# Flackert das Display oder laufen Striche durch: vor EINER der Zeilen das # entfernen,
# speichern, Karte zurück in die Box, Strom an.
#
# Ohne Grafikeinheit zeichnen:
#SLINT_BACKEND=linuxkms-software
# Ohne Grafikeinheit und über den alten Bildspeicher (/dev/fb0) zeichnen:
#SLINT_BACKEND_LINUXFB=1
# Bild um 180 Grad drehen:
#SLINT_KMS_ROTATION=180
EOF2
fi

# ------------------------------------------------------------------------------------------------
schritt "Dienst"
sed "s/@UID@/${ZUID}/g" "${ARBEIT}/inhalt/zepobox.service" > "${ARBEIT}/zepobox.service"
ersetzen 0644 "${ARBEIT}/zepobox.service" /etc/systemd/system/zepobox.service
# WLAN und Bluetooth beim Hochfahren freigeben: Ein noch gesperrter Funk (rfkill) ließe die Box
# sonst ohne Netz, und am Display gäbe es keinen Weg, das zu lösen.
cat > /etc/systemd/system/zepobox-funk.service <<'ENDE'
[Unit]
Description=ZePoBox: WLAN und Bluetooth freigeben
After=systemd-rfkill.service
Before=NetworkManager.service bluetooth.service

[Service]
Type=oneshot
ExecStart=/usr/sbin/rfkill unblock wifi
ExecStart=/usr/sbin/rfkill unblock bluetooth

[Install]
WantedBy=multi-user.target
ENDE
# Startbild: so früh wie möglich beim Hochfahren (das erste malt das Programm hier, danach immer das für das nächste Mal)
if [ -f "${ARBEIT}/inhalt/startbild.sh" ]; then
	ersetzen 0755 "${ARBEIT}/inhalt/startbild.sh" /opt/zepobox/startbild.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-startbild.service" /etc/systemd/system/zepobox-startbild.service
	if [ ! -f /var/lib/zepobox/bilder/naechstes ]; then
		runuser -u zepobox -- /opt/zepobox/zepobox --startbilder /var/lib/zepobox/bilder || warnung "Startbild ließ sich nicht malen"
	fi
	systemctl enable zepobox-startbild.service
fi
systemctl daemon-reload
systemctl enable zepobox-funk.service
# Ein unterbrochenes Update des Betriebssystems beim nächsten Start zu Ende bringen
if [ -f "${ARBEIT}/inhalt/zepobox-system-nachholen.service" ]; then
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-system-nachholen.service" /etc/systemd/system/zepobox-system-nachholen.service
	systemctl enable zepobox-system-nachholen.service
fi
[ -f /etc/systemd/system/zepobox-led.service ] && systemctl enable zepobox-led.service
# Auf dem Handy reicht „http://zepobox.local“ (Avahi ist auf Raspberry Pi OS dabei)
einschalten avahi-daemon.service 2>/dev/null || true
systemctl enable zepobox.service
# Kein Anmeldebildschirm auf dem Display (auch nicht, wenn die Box einmal neu startet)
if [ "${ABBILD}" = 1 ]; then
	systemctl disable getty@tty1.service 2>/dev/null || true
else
	systemctl disable --now getty@tty1.service 2>/dev/null || true
fi
systemctl mask getty@tty1.service autovt@tty1.service 2>/dev/null || true
# Bericht für die Fehlersuche ohne Netz: alle paar Minuten eine Textdatei auf der Boot-Partition
# (am PC lesbar; WLAN-Namen und Adressen geschwärzt)
if [ -f "${ARBEIT}/inhalt/bericht.sh" ]; then
	ersetzen 0755 "${ARBEIT}/inhalt/bericht.sh" /opt/zepobox/bericht.sh
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-bericht.service" /etc/systemd/system/zepobox-bericht.service
	ersetzen 0644 "${ARBEIT}/inhalt/zepobox-bericht.timer" /etc/systemd/system/zepobox-bericht.timer
	systemctl daemon-reload
	einschalten zepobox-bericht.timer 2>/dev/null || true
fi

sync
if [ "${ABBILD}" = 1 ]; then
	echo
	echo "Fertig fürs Abbild."
	exit 0
elif [ "${NEUSTART:-0}" = 1 ] && [ "${UPDATE}" = 1 ]; then
	# Update über die Eltern-App oder das Display: Niemand tippt dort „sudo reboot“. Die Box startet selbst
	# neu, damit die neuen Boot-Einstellungen (Display, Konsole) gelten und das neue Programm läuft
	echo
	echo "Fertig. Die Boot-Einstellungen haben sich geändert: Die Box startet neu."
	systemctl --no-block reboot
elif [ "${NEUSTART:-0}" = 1 ]; then
	echo
	echo "Fertig. Die Boot-Einstellungen haben sich geändert: bitte neu starten (sudo reboot)."
else
	systemctl restart zepobox.service
	echo
	echo "Fertig. ZePoBox läuft. Protokoll: journalctl -u zepobox -f"
fi
if [ "${UPDATE}" = 0 ]; then
	echo
	echo "Weiter am Display: Eine neue Box führt durch die Einrichtung (WLAN, Name, Update, dann QR-Code fürs Handy)."
	echo "Lief die Box schon vorher: lange (3 Sekunden) auf das WLAN-Zeichen drücken › „Eltern-WebApp“."
fi
