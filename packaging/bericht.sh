#!/bin/bash
# ZePoBox: kurzer Bericht für die Fehlersuche, wenn die Box kein Netz hat (und es kein SSH gibt).
# Schreibt alle paar Minuten zepobox-bericht.txt auf die Boot-Partition der SD-Karte: Karte in den PC stecken,
# die Datei liegt neben config.txt.
#
# Aus dem Protokoll der Box nur Zeilen zu Anzeige und WLAN (nie Hörinhalte). Geschwärzt (ersetzt durch …): alles
# in Anführungszeichen (WLAN-Namen, Name der Box), WLAN-Namen nach „SSID“, MAC- und IP-Adressen, Seriennummern.

set -u
# (Schwärzen braucht UTF-8, sonst rutschen Namen mit Sonderzeichen durch)
export LC_ALL=C.UTF-8
BOOT=/boot/firmware
[ -d "${BOOT}" ] || BOOT=/boot
ZIEL="${BOOT}/zepobox-bericht.txt"

schwaerzen() {
	sed -E \
		-e 's/„[^“]*“/„…“/g' \
		-e 's/"[^"]*"/"…"/g' \
		-e "s/'[^']*'/'…'/g" \
		-e 's/([Ss][Ss][Ii][Dd])([=: ]+)[^ ,;)]+/\1\2…/g' \
		-e 's/([0-9a-fA-F]{2}[:-]){5}[0-9a-fA-F]{2}/xx:xx:xx:xx:xx:xx/g' \
		-e 's/[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}(\/[0-9]+)?/x.x.x.x/g' \
		-e 's/([Ss]erial[A-Za-z ]*[:=] *).*/\1…/g'
}

# Kurz und ohne Wartezeiten: nichts davon darf die Box aufhalten
nm() { timeout 10 nmcli "$@" 2>&1; }

{
	echo "ZePoBox-Bericht (geschwärzt: WLAN-Namen, Adressen, Seriennummern)"
	echo "Erstellt: $(date '+%Y-%m-%d %H:%M'), läuft seit $(cut -d. -f1 /proc/uptime) Sekunden"
	echo "Version: $(cat /opt/zepobox/VERSION 2>/dev/null || echo unbekannt), Kanal: $(cat /opt/zepobox/KANAL 2>/dev/null || echo dev)"
	echo "Gerät: $(tr -d '\0' </proc/device-tree/model 2>/dev/null)"
	echo "System: $(. /etc/os-release && echo "${PRETTY_NAME}"), Kernel $(uname -r)"

	echo "SD-Karte (ganze Karte, in Sektoren zu 512 Bytes): $(cat /sys/class/block/mmcblk0/size 2>/dev/null)"
	echo "Davon nutzt das System:"
	df -h --output=size,avail / 2>&1

	echo
	echo "== Dienst"
	systemctl show zepobox.service -p ActiveState -p SubState -p NRestarts -p ExecMainStatus 2>&1
	echo "Anzeige-Schalter: $(grep -vE '^[[:space:]]*(#|$)' "${BOOT}/zepobox-anzeige.txt" 2>/dev/null | tr '\n' ' ')"

	echo
	echo "== USB-Geräte"
	lsusb 2>&1

	echo
	echo "== Funk (rfkill)"
	rfkill list 2>&1

	echo
	echo "== WLAN"
	echo "WLAN in NetworkManager: $(nm radio wifi)"
	nm -t -f DEVICE,TYPE,STATE device
	for d in /sys/class/net/*; do
		n=${d##*/}
		[ -d "${d}/wireless" ] || [ -d "${d}/phy80211" ] || continue
		treiber=$(basename "$(readlink -f "${d}/device/driver" 2>/dev/null)" 2>/dev/null)
		bus=$(basename "$(readlink -f "${d}/device/subsystem" 2>/dev/null)" 2>/dev/null)
		anzahl=$(timeout 10 nmcli -t -f SSID device wifi list ifname "${n}" --rescan no 2>/dev/null | grep -c .)
		echo "${n}: Treiber ${treiber:-?}, Anschluss ${bus:-?}, Netze in Reichweite: ${anzahl}"
	done
	echo "Gespeicherte WLAN-Verbindungen: $(nm -t -f TYPE connection show | grep -c 802-11-wireless)"

	echo
	echo "== Kernel (WLAN, Firmware, Anzeige)"
	dmesg 2>/dev/null | grep -iE 'brcm|wlan|firmware|rtl|rtw|mt7|8821|8188|8192|80211|regdom|drm|vc4|dsi|panel|backlight|touch|ft5|under-?voltage' | tail -n 60

	echo
	echo "== Anzeige-Modus (Auflösung, Takt, Bildwiederholrate)"
	for c in /sys/class/drm/card*-*; do
		[ -f "${c}/status" ] || continue
		[ "$(cat "${c}/status" 2>/dev/null)" = connected ] || continue
		echo "${c##*/}: $(tr '\n' ' ' < "${c}/modes" 2>/dev/null)"
	done
	# (Debug-Dateisystem: tatsächlicher Modus und Takte; „mode:“ = Name, Hz, Pixeltakt kHz, Zeilen- und Bildtakte)
	grep -hE '^[[:space:]]*(crtc\[|mode:|enable=|active=)' /sys/kernel/debug/dri/*/state 2>/dev/null | head -n 20
	grep -iE 'dsi|pixel|plld|pllh' /sys/kernel/debug/clk/clk_summary 2>/dev/null | head -n 20
	for b in /sys/class/backlight/*; do
		[ -e "${b}/brightness" ] || continue
		echo "Licht ${b##*/}: Helligkeit $(cat "${b}/brightness" 2>/dev/null) von $(cat "${b}/max_brightness" 2>/dev/null), bl_power $(cat "${b}/bl_power" 2>/dev/null)"
	done

	echo
	echo "== ZePoBox (nur Anzeige und WLAN)"
	journalctl -b -u zepobox.service --no-pager -o short-monotonic 2>/dev/null \
		| grep -v 'soloist: ' \
		| grep -iE 'zepobox [0-9]|wlan|wps|nmcli|empfänger|anzeige|display|slint|egl|gbm|drm|kms|render|femtovg|panic|backlight' | tail -n 80

	echo
	echo "== NetworkManager (Warnungen)"
	journalctl -b -u NetworkManager.service --no-pager -o short-monotonic -p warning 2>/dev/null | tail -n 40

	echo
	echo "== wpa_supplicant"
	journalctl -b -u wpa_supplicant.service --no-pager -o short-monotonic 2>/dev/null | tail -n 30
} 2>&1 | schwaerzen >"${ZIEL}.neu"

mv -f "${ZIEL}.neu" "${ZIEL}"
sync

# ------------------------------------------------------------------------------------------------
# Für die Diagnose der Box (src/diagnose/geraet.rs): dasselbe nur als Zahlen und feste Wörter, im Arbeitsspeicher.
# Die Box selbst darf Kernel-Meldungen und den Bildmodus nicht lesen. Keine Namen, keine Adressen.
GERAET=/run/zepobox-geraet
KERNEL=$(dmesg 2>/dev/null)
zaehle() { grep -ciE "$1" <<<"${KERNEL}" || true; }

anzeige_modus() {
	# „mode: "800x480": 60 27777 800 859 …“ der laufenden Ausgabe: Breite, Höhe, Hz, Pixeltakt in kHz
	cat /sys/kernel/debug/dri/*/state 2>/dev/null | awk '
		/^crtc\[/ { an = 0 }
		/^[ \t]*(enable|active)=1/ { an = 1 }
		/^[ \t]*mode:/ && an && !fertig {
			if (match($0, /"[0-9]+x[0-9]+[a-z]*": *[0-9]+ [0-9]+/)) {
				s = substr($0, RSTART, RLENGTH); gsub(/["x:a-z]/, " ", s); split(s, w, " ")
				print "breite=" w[1]; print "hoehe=" w[2]; print "hz=" w[3]; print "takt_khz=" w[4]; fertig = 1
			}
		}'
}

overlay() {
	# (nur Zeilen, die gelten; welches Display, nicht der ganze Eintrag)
	local zeilen
	zeilen=$(grep -hE '^[[:space:]]*dtoverlay=' "${BOOT}/config.txt" 2>/dev/null | grep -iE 'dsi|waveshare|panel')
	case "${zeilen}" in
		"") echo keins ;;
		*waveshare*) echo waveshare ;;
		*7inch* | *rpi-display*) echo offiziell ;;
		*) echo sonstiges ;;
	esac
}

{
	anzeige_modus
	for b in /sys/class/backlight/*; do
		[ -e "${b}/brightness" ] || continue
		echo "licht=$(cat "${b}/brightness" 2>/dev/null)"
		echo "licht_max=$(cat "${b}/max_brightness" 2>/dev/null)"
		break
	done
	echo "overlay=$(overlay)"
	if grep -qE '^[[:space:]]*display_auto_detect=1' "${BOOT}/config.txt" 2>/dev/null; then echo auto_erkennung=1; else echo auto_erkennung=0; fi
	echo "dsi_fehler=$(zaehle '(dsi|panel).*(error|failed|timeout|timed out)|failed to add dsi')"
	echo "grafik_fehler=$(zaehle '(vc4|v3d|drm).*(\*ERROR\*|error|failed|underrun|timed out|resetting gpu)')"
	echo "usb_getrennt=$(zaehle 'usb.*(disconnect|device descriptor read.*error|not accepting address)')"
	echo "firmware_fehlt=$(zaehle 'firmware.*(failed|not found|error -2)|direct firmware load')"
	echo "karte_fehler=$(zaehle 'mmc[0-9].*(error|timeout)|EXT4-fs error|I/O error')"
	if rfkill list wifi 2>/dev/null | grep -qE 'blocked: yes'; then echo funk_gesperrt=1; else echo funk_gesperrt=0; fi
	# (der benutzte WLAN-Empfänger zuerst: der mit Verbindung, sonst der erste)
	anzahl=0
	benutzt=""
	for d in /sys/class/net/*; do
		[ -d "${d}/wireless" ] || [ -d "${d}/phy80211" ] || continue
		anzahl=$((anzahl + 1))
		if [ -z "${benutzt}" ] || [ "$(cat "${d}/operstate" 2>/dev/null)" = up ]; then benutzt="${d}"; fi
	done
	echo "wlan_empfaenger=${anzahl}"
	if [ -n "${benutzt}" ]; then
		echo "wlan_treiber=$(basename "$(readlink -f "${benutzt}/device/driver" 2>/dev/null)" 2>/dev/null)"
		echo "wlan_anschluss=$(basename "$(readlink -f "${benutzt}/device/subsystem" 2>/dev/null)" 2>/dev/null)"
	fi
	WPA=$(journalctl -b -u wpa_supplicant.service --no-pager -o cat 2>/dev/null)
	echo "wlan_abgelehnt=$(grep -cE 'CTRL-EVENT-(SSID-TEMP-DISABLED|ASSOC-REJECT|AUTH-REJECT)' <<<"${WPA}")"
	echo "wlan_abbrueche=$(grep -c 'CTRL-EVENT-DISCONNECTED' <<<"${WPA}")"
	echo "dienst_neustarts=$(systemctl show zepobox.service -p NRestarts --value 2>/dev/null)"
} >"${GERAET}.neu" 2>/dev/null
chmod 0644 "${GERAET}.neu"
mv -f "${GERAET}.neu" "${GERAET}"
