#!/bin/sh
# Lampe im Ein-/Ausschalter (Dienst zepobox-led, root; wie led_control.py der MuPiBox).
#
# - Trägt den gewählten Anschluss in die config.txt ein (gilt nach einem Neustart). Gewählt wird er auf der
#   Eltern-Seite; die Box legt ihn in /var/lib/zepobox/led-pin ab. Ohne Auswahl: GPIO 13 beim MupiHAT, sonst keiner.
# - Macht die Lampe für die Box beschreibbar und blinkt, bis die Box läuft. Hell, gedimmt und aus schaltet dann das
#   Programm (src/led.rs).
#
# led.sh --config   nur die config.txt (install.sh); schreibt „geaendert“, wenn sich etwas geändert hat

set -u
if [ -z "${BOOT_CONFIG:-}" ]; then
	BOOT_CONFIG=/boot/firmware/config.txt
	[ -f "${BOOT_CONFIG}" ] || BOOT_CONFIG=/boot/config.txt
fi

PIN=$(head -c 8 /var/lib/zepobox/led-pin 2>/dev/null | tr -dc '0-9')
if [ -z "${PIN}" ]; then
	PIN=0
	if grep -qx 'MUPIHAT=1' /etc/zepobox/install.conf 2>/dev/null; then PIN=13; fi
fi
case "${PIN}" in
	# (nur diese beiden kann der Pi ohne Flackern dimmen)
	12 | 13) ZEILE="dtoverlay=pwm,pin=${PIN},func=4" ;;
	22 | 23 | 24 | 25 | 26 | 27) ZEILE="dtoverlay=pwm-gpio,gpio=${PIN}" ;;
	*) ZEILE="" ;;
esac

config() {
	[ -f "${BOOT_CONFIG}" ] || return 0
	jetzt=$(sed -n '/^# >>> Lampe der ZePoBox/,/^# <<< Lampe der ZePoBox/{/^dtoverlay=/p}' "${BOOT_CONFIG}")
	[ "${jetzt}" = "${ZEILE}" ] && return 0
	neu=$(mktemp) || return 1
	sed '/^# >>> Lampe der ZePoBox/,/^# <<< Lampe der ZePoBox/d' "${BOOT_CONFIG}" > "${neu}" || return 1
	if [ -n "${ZEILE}" ]; then
		printf '# >>> Lampe der ZePoBox (led.sh schreibt diesen Block neu)\n[all]\n%s\n# <<< Lampe der ZePoBox\n' "${ZEILE}" >> "${neu}"
	fi
	# (nie eine leere config.txt hinterlassen)
	if [ -s "${neu}" ]; then
		cp "${neu}" "${BOOT_CONFIG}" && sync && echo geaendert
	fi
	rm -f "${neu}"
}

config
[ "${1:-}" = "--config" ] && exit 0
rm -f /run/zepobox-led
[ -n "${ZEILE}" ] || exit 0

# Der Kernel legt die Lampe einen Augenblick später an
KANAL=0
[ "${PIN}" = 13 ] && KANAL=1
n=0
while [ "${n}" -lt 50 ]; do
	for chip in /sys/class/pwm/pwmchip*; do
		[ -r "${chip}/npwm" ] || continue
		[ "$(cat "${chip}/npwm")" -gt "${KANAL}" ] || continue
		[ -d "${chip}/pwm${KANAL}" ] || echo "${KANAL}" > "${chip}/export" 2>/dev/null
		LED="${chip}/pwm${KANAL}"
		[ -w "${LED}/period" ] && break 2
	done
	n=$((n + 1))
	sleep 0.1
done
if [ ! -w "${LED:-/nichts}/period" ]; then
	echo "Lampe an GPIO ${PIN}: noch nicht da (nach einem Neustart)"
	exit 0
fi

# 3000 Hz wie die MuPiBox. (zuerst 0: eine längere Leuchtdauer als die neue Periode nähme der Kernel nicht an)
PERIODE=333333
echo 0 > "${LED}/duty_cycle"
echo "${PERIODE}" > "${LED}/period"
echo 1 > "${LED}/enable"
chgrp gpio "${LED}/duty_cycle" && chmod g+w "${LED}/duty_cycle"
echo "${LED}" > /run/zepobox-led

# Blinken, bis die Box läuft
n=0
while [ "${n}" -lt 150 ] && [ ! -d /run/zepobox ]; do
	if [ $((n % 2)) = 0 ]; then echo "${PERIODE}"; else echo 0; fi > "${LED}/duty_cycle"
	n=$((n + 1))
	sleep 0.4
done
exit 0
