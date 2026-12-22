#!/bin/sh
# Startbild der ZePoBox: so früh wie möglich beim Hochfahren in den Bildspeicher kopieren (Dienst zepobox-startbild).
# Das fertige Bild hat die Box im Lauf davor gemalt (src/bilder.rs), passend zu Größe und Farbtiefe des Displays.
# Bleibt stehen, bis die ZePoBox selbst zeichnet.

ORDNER=/var/lib/zepobox/bilder
FB=/sys/class/graphics/fb0

zeigen() {
	[ -r "${FB}/virtual_size" ] || return 1
	groesse=$(tr ',' 'x' < "${FB}/virtual_size")
	datei="${ORDNER}/start-${groesse}-$(cat "${FB}/bits_per_pixel")-$(cat "${FB}/stride").raw"
	[ -f "${datei}" ] && cat "${datei}" > /dev/fb0 2>/dev/null
}

# Den Bildspeicher gibt es erst, wenn der Treiber geladen ist; danach löscht die Textkonsole ihn vielleicht noch
# einmal, oder ein anderer Treiber übernimmt. Darum dreimal, und wieder bei jedem Wechsel.
vorher=""
noch=3
n=0
while [ "${n}" -lt 150 ] && [ ! -d /run/zepobox ]; do
	jetzt=$(cat "${FB}/name" "${FB}/virtual_size" 2>/dev/null)
	[ "${jetzt}" = "${vorher}" ] || noch=3
	vorher="${jetzt}"
	if [ -n "${jetzt}" ] && [ "${noch}" -gt 0 ]; then
		zeigen
		noch=$((noch - 1))
	fi
	n=$((n + 1))
	if [ -z "${jetzt}" ]; then sleep 0.1; else sleep 0.3; fi
done
exit 0
