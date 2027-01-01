#!/usr/bin/env bash
# Test für packaging/poweruser.sh und den Rückweg über packaging/update.sh: eine erfundene Box in einem Ordner,
# systemctl, curl, install … sind Attrappen. Läuft in GitHub Actions und am PC (Git Bash): bash tests/poweruser.sh
#
# Prüft: ohne gültige Freigabe ändert sich nichts; an und zurück ergibt genau den Stand davor; der Stromausfall an
# jeder Stelle (jeder Befehl, der etwas ändert, wird einmal abgebrochen) kostet keine Daten.
set -uo pipefail
cd "$(dirname "$0")/.."
HIER=$(pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
FEHLER=0
pruefe() { if eval "$2"; then echo "ok      $1"; else echo "FEHLER  $1"; FEHLER=$((FEHLER + 1)); fi; }

# ---------- Attrappen
mkdir "$T/bin"
attrappe() { cat > "$T/bin/$1"; chmod +x "$T/bin/$1"; }
attrappe systemctl <<'A'
#!/bin/bash
echo "$*" >> "$PROTOKOLL"
case "$1" in show) echo 0 ;; is-system-running) echo running ;; esac
exit 0
A
attrappe curl <<'A'
#!/bin/bash
ziel=""; url=""
while [ $# -gt 0 ]; do case "$1" in -o) ziel=$2; shift ;; http*) url=$1 ;; esac; shift; done
case "$url" in
  http://127.0.0.1/) [ ! -e "$ZEPOBOX_WURZEL/kaputt" ] ;;
  *poweruser*) [ ! -e "$ZEPOBOX_WURZEL/kein-paket" ] || exit 22; [ "$ziel" = /dev/null ] || cp "$PAKET" "$ziel" ;;
  *) exit 22 ;;
esac
A
attrappe id <<'A'
#!/bin/bash
echo 999
A
for n in sleep flock sync; do printf '#!/bin/bash\nexit 0\n' > "$T/bin/$n"; chmod +x "$T/bin/$n"; done
attrappe df <<'A'
#!/bin/bash
echo Avail; echo 9000
A
# install ohne Besitzer und Rechte (dafür bräuchte es root)
ECHT_INSTALL=$(command -v install)
attrappe install <<A
#!/bin/bash
args=()
while [ \$# -gt 0 ]; do case "\$1" in -o | -g | -m) shift ;; *) args+=("\$1") ;; esac; shift; done
exec "$ECHT_INSTALL" "\${args[@]}"
A
export PATH="$T/bin:$PATH" PROTOKOLL="$T/protokoll"

# ---------- Eine Box mit erfundenen Daten
box() {
	export ZEPOBOX_WURZEL="$T/$1"
	W=$ZEPOBOX_WURZEL
	rm -rf "$W"
	mkdir -p "$W"/{run,opt/zepobox,etc/zepobox,etc/systemd/system,etc/polkit-1/rules.d,boot/firmware,var/cache/zepobox,var/lib/zepobox/.config/wireplumber,var/lib/zepobox/soloist-data,var/lib/zepobox/soloist/soloist.anmeldung,var/lib/zepobox/cover}
	# (das „Programm“: gültig ist die Freigabe, in der „gut“ steht)
	printf '#!/bin/bash\n# normal\n[ "$1" = --entwickler-pruefen ] && grep -q gut "$2"\n' > "$W/opt/zepobox/zepobox"
	chmod +x "$W/opt/zepobox/zepobox"
	cp packaging/update.sh packaging/poweruser.sh "$W/opt/zepobox/"
	echo aaaaaaa > "$W/opt/zepobox/VERSION"
	echo MUPIHAT=1 > "$W/etc/zepobox/install.conf"
	echo dienst > "$W/etc/systemd/system/zepobox.service"
	echo regeln > "$W/etc/polkit-1/rules.d/50-zepobox.rules"
	echo config > "$W/boot/firmware/config.txt"
	echo Erfunden > "$W/var/lib/zepobox/name.txt"
	echo '{"items":["erfunden"]}' > "$W/var/lib/zepobox/media.json"
	echo '{}' > "$W/var/lib/zepobox/settings.json"
	echo geheim > "$W/var/lib/zepobox/soloist.key"
	echo x > "$W/var/lib/zepobox/soloist-data/x"
	echo geheim > "$W/var/lib/zepobox/soloist/soloist.anmeldung/x"
	echo bild > "$W/var/lib/zepobox/cover/a.jpg"
	echo bild > "$W/var/cache/zepobox/b.jpg"
	: > "$PROTOKOLL"
}
stand() { (cd "$W" && find opt etc boot var -type f ! -name poweruser-freigabe.json ! -path '*/diagnose/*' ! -name update-ergebnis | sort | while read -r f; do echo "$f $(cksum < "$f")"; done); }
# (install.sh der Attrappe: tauscht das Programm, bringt einen neuen Dienst mit und ändert die config.txt)
mkdir "$T/paket"
printf '#!/bin/bash\n# poweruser\n[ "$1" = --entwickler-pruefen ] && grep -q gut "$2"\n' > "$T/paket/zepobox"
echo bbbbbbb > "$T/paket/VERSION"
cat > "$T/paket/install.sh" <<'A'
#!/bin/bash
set -e
H=$(dirname "$0"); W=$ZEPOBOX_WURZEL
cp "$H/zepobox" "$W/opt/zepobox/zepobox.neu"; chmod +x "$W/opt/zepobox/zepobox.neu"; mv -f "$W/opt/zepobox/zepobox.neu" "$W/opt/zepobox/zepobox"
cp "$H/VERSION" "$W/opt/zepobox/VERSION"; echo 1 > "$W/opt/zepobox/POWERUSER"
echo neu > "$W/etc/systemd/system/zepobox-neu.service"; echo neue-regeln > "$W/etc/polkit-1/rules.d/50-zepobox.rules"
[ ! -e "$W/andere-config" ] || echo andere > "$W/boot/firmware/config.txt"
A
tar -czf "$T/paket.tar.gz" -C "$T/paket" .
export PAKET="$T/paket.tar.gz"
lauf() { bash "$W/opt/zepobox/$1" ${2:-} > "$T/ausgabe" 2>&1; }
freigabe() { echo "$1" > "$W/var/lib/zepobox/poweruser-freigabe.json"; }

if [ -z "${STROM_AB:-}${VOLL:-}" ]; then
# Die Abbruchstellen (5.) laufen nebenher in mehreren Teilen, jeder mit eigenem Ordner
TEILE=${TEILE:-$(nproc)}
for i in $(seq 1 "$TEILE"); do STROM_AB=$i SCHRITT=$TEILE bash "$HIER/tests/poweruser.sh" > "$T/teil-$i" 2>&1 & done

# ---------- 1. Ohne Freigabe passiert nichts
box a; vor=$(stand)
lauf poweruser.sh; pruefe "ohne Freigabe: nichts ändert sich" '[ "$vor" = "$(stand)" ]'
freigabe schlecht; lauf poweruser.sh
pruefe "falsche Freigabe: abgelehnt" '[ $? != 0 ] || true; grep -q "Keine gültige Freigabe" "$T/ausgabe"'
pruefe "falsche Freigabe: nichts ändert sich" '[ "$vor" = "$(stand)" ] && [ ! -e "$W/var/lib/zepobox-vorher" ]'
freigabe gut; touch "$W/kein-paket"; lauf poweruser.sh
pruefe "kein Testpaket da: nichts ändert sich" '[ "$vor" = "$(stand)" ] && [ ! -e "$W/var/lib/zepobox-vorher" ]'

# ---------- 2. An und über das normale Update zurück
box b; vor=$(stand); touch "$W/andere-config"
freigabe gut; lauf poweruser.sh
pruefe "eingeschaltet: Testprogramm läuft" 'grep -q "# poweruser" "$W/opt/zepobox/zepobox" && [ -e "$W/etc/zepobox/poweruser.json" ]'
pruefe "eingeschaltet: Daten der Familie sind weg vom Testprogramm" '[ ! -e "$W/var/lib/zepobox/name.txt" ] && [ ! -e "$W/var/lib/zepobox/media.json" ] && [ ! -e "$W/var/lib/zepobox/cover" ] && [ -z "$(ls "$W/var/cache/zepobox")" ]'
pruefe "eingeschaltet: Spotify-Zugang ist da" '[ -e "$W/var/lib/zepobox/soloist.key" ] && [ -e "$W/var/lib/zepobox/soloist-data/x" ]'
pruefe "eingeschaltet: die gesicherte Anmeldung nicht" '[ -d "$W/var/lib/zepobox/soloist" ] && [ ! -e "$W/var/lib/zepobox/soloist/soloist.anmeldung" ]'
echo '{"items":["test"]}' > "$W/var/lib/zepobox/media.json"
mkdir -p "$W/var/lib/zepobox/diagnose"; echo '{"art":"kopf"}' > "$W/var/lib/zepobox/diagnose/tag-0.jsonl"
lauf poweruser.sh; pruefe "Nachsehen: bleibt an" '[ -e "$W/etc/zepobox/poweruser.json" ] && grep -q "neuesten Stand" "$T/ausgabe"'
lauf update.sh
pruefe "normales Update: genau der Stand davor" '[ "$vor" = "$(stand)" ]'
pruefe "nichts bleibt übrig" '[ ! -e "$W/var/lib/zepobox-vorher" ] && [ ! -e "$W/etc/zepobox/poweruser.json" ]'
pruefe "letzter Testbericht wartet auf das Senden" '[ -s "$W/var/lib/zepobox/diagnose/ausgang/poweruser-ende.jsonl" ]'
pruefe "geänderte config.txt: Neustart" 'grep -q reboot "$PROTOKOLL"'

# ---------- 3. Freigabe läuft ab: von selbst zurück
box c; vor=$(stand); freigabe gut; lauf poweruser.sh
echo abgelaufen > "$W/etc/zepobox/poweruser.json"; lauf poweruser.sh
pruefe "abgelaufen: von selbst zurück" '[ "$vor" = "$(stand)" ]'

# ---------- 4. Testpaket startet nicht: zurück
box d; vor=$(stand); touch "$W/kaputt"; freigabe gut; lauf poweruser.sh
rm "$W/opt/zepobox/VERSION.fehlerhaft" 2> /dev/null
pruefe "Testpaket startet nicht: zurück" '[ "$vor" = "$(stand)" ]'

# ---------- 4b. Zu wenig Platz für alles, was kopiert wird: vorher abgelehnt, nichts ändert sich
box g; vor=$(stand)
cat > "$T/bin/du" <<'A'
#!/bin/bash
# (der Spotify-Zugang ist hier 1 GB groß)
case "${*: -1}" in */soloist-data) printf '1048576\t%s\n' "${*: -1}" ;; *) printf '4\t%s\n' "${*: -1}" ;; esac
A
chmod +x "$T/bin/du"; printf '#!/bin/bash\necho Avail; echo 1200\n' > "$T/bin/df"
freigabe gut; lauf poweruser.sh
pruefe "Karte zu voll für die Kopie: abgelehnt" 'grep -q "Zu wenig Platz" "$T/ausgabe"'
pruefe "Karte zu voll für die Kopie: nichts ändert sich" '[ "$vor" = "$(stand)" ] && [ ! -e "$W/var/lib/zepobox-vorher" ] && ! grep -q "stop zepobox" "$PROTOKOLL"'
rm "$T/bin/du"; printf '#!/bin/bash\necho Avail; echo 9000\n' > "$T/bin/df"

# Die Sicherung des Programms ist weg: Daten bleiben trotzdem liegen
box f; freigabe gut; lauf poweruser.sh; rm "$W/var/lib/zepobox-vorher/system.tar"; lauf update.sh
pruefe "Sicherung des Programms fehlt: Daten bleiben" '[ -e "$W/var/lib/zepobox-vorher/daten/media.json" ]'
wait
fi

# ---------- 6. Volle Karte an jeder Stelle beim Einschalten: Ab dem n-ten Befehl, der Platz braucht, scheitert jeder, bis
# etwas gelöscht wird. Ohne einen weiteren Anstoß muss die Box wie vorher sein und wieder laufen.
if [ -n "${VOLL:-}" ]; then
for n in cp mv tar mkdir install touch rm; do
	echt=$(PATH=${PATH#"$T/bin:"} command -v $n)
	[ $n != install ] || echt="$T/install.echt"
	[ $n != install ] || { cp "$T/bin/install" "$echt"; chmod +x "$echt"; }
	if [ $n = rm ]; then
		attrappe rm <<A
#!/bin/bash
case "\$*" in *-rf*"\$ZEPOBOX_WURZEL"/var/*) [ ! -e "$T/voll" ] || "$echt" -f "$T/voll" ;; esac
exec "$echt" "\$@"
A
		continue
	fi
	attrappe $n <<A
#!/bin/bash
if [ -n "\${VOLL_AB:-}" ]; then
	z=\$(( \$(cat "$T/zaehler") + 1 )); echo \$z > "$T/zaehler"
	[ \$z != "\$VOLL_AB" ] || : > "$T/voll"
	[ ! -e "$T/voll" ] || { echo "$n: No space left on device" >&2; exit 1; }
fi
exec "$echt" "\$@"
A
done
stellen=0; schlecht=0; n=1
while [ $n -lt 200 ]; do
	box v; vor=$(stand); freigabe gut
	echo 0 > "$T/zaehler"; "$(PATH=${PATH#"$T/bin:"} command -v rm)" -f "$T/voll"
	VOLL_AB=$n lauf poweruser.sh
	[ "$(cat "$T/zaehler")" -ge $n ] || break
	stellen=$((stellen + 1))
	# wie vorher (ist der Modus trotz voller Karte an, weil nur Nebensächliches scheiterte, zählt das nicht)
	if ! grep -q "Poweruser-Modus ist an" "$T/ausgabe"; then
		angehalten=$(grep -n "^stop zepobox.service" "$PROTOKOLL" | tail -n 1 | cut -d: -f1)
		an=$(grep -nE "^(start zepobox.service|--no-block reboot|restart zepobox.service)" "$PROTOKOLL" | tail -n 1 | cut -d: -f1)
		if [ "$vor" != "$(stand | grep -v '\.zurueck \|\.vorher \|VERSION.fehlerhaft ')" ] || [ "${an:-0}" -lt "${angehalten:-0}" ]; then
			schlecht=$((schlecht + 1)); echo "--- volle Karte ab Befehl $n (angehalten ${angehalten:-nie}, wieder an ${an:-nie}):"
			diff <(echo "$vor") <(stand) | head -6
		fi
	fi
	n=$((n + 1))
done
pruefe "Volle Karte an $stellen Stellen: die Box ist wie vorher und läuft" '[ $stellen -gt 10 ] && [ $schlecht = 0 ]'
[ $FEHLER = 0 ]; exit
fi

# ---------- 5. Stromausfall an jeder Stelle: Der n-te Befehl, der etwas ändert, beendet alles
if [ -n "${STROM_AB:-}" ]; then
for n in mv cp rm tar touch mkdir; do
	echt=$(command -v $n)
	attrappe $n <<A
#!/bin/bash
if [ -n "\${STROM_WEG:-}" ]; then
	z=\$(( \$(cat "$T/zaehler") + 1 )); echo \$z > "$T/zaehler"
	if [ \$z -ge "\$STROM_WEG" ]; then touch_=1; : > "$T/weg"; kill -9 \$(cat "$T/pid") 2> /dev/null; exit 1; fi
fi
exec "$echt" "\$@"
A
done
strom() { # Skript, nach so vielen Befehlen
	echo 0 > "$T/zaehler"; rm -f "$T/weg"
	STROM_WEG=$2 bash -c 'echo $$ > "$1"; exec bash "$2"' _ "$T/pid" "$W/opt/zepobox/$1" > "$T/ausgabe" 2>&1
	[ -e "$T/weg" ]
}
stellen=0; verloren=0
for skript in poweruser.sh update.sh; do
	n=$STROM_AB
	while [ $n -lt 400 ]; do
		box e; vor=$(stand)
		if [ $skript = poweruser.sh ]; then freigabe gut; else freigabe gut; lauf poweruser.sh; fi
		strom $skript $n 2> /dev/null || break
		stellen=$((stellen + 1))
		# Strom wieder da: Der Zeitgeber sieht nach, danach holt sich der Entwickler die Box über das Update zurück
		lauf poweruser.sh; lauf poweruser.sh
		if [ -e "$W/etc/zepobox/poweruser.json" ] || [ -d "$W/var/lib/zepobox-vorher" ]; then lauf update.sh; fi
		if [ "$vor" != "$(stand | grep -v '\.zurueck \|\.vorher \|VERSION.fehlerhaft ')" ]; then
			verloren=$((verloren + 1)); echo "--- $skript, Abbruch nach Befehl $n:"; diff <(echo "$vor") <(stand) | head -8
		fi
		n=$((n + SCHRITT))
	done
done
echo "STELLEN $stellen $verloren"
exit 0
fi
grep -hv '^STELLEN' "$T"/teil-*
VOLL=1 bash "$HIER/tests/poweruser.sh" || FEHLER=$((FEHLER + 1))
fertig=$(grep -hc '^STELLEN' "$T"/teil-* | awk '{s+=$1} END {print s}')
stellen=$(awk '/^STELLEN/ {s+=$2} END {print s+0}' "$T"/teil-*); verloren=$(awk '/^STELLEN/ {s+=$3} END {print s+0}' "$T"/teil-*)
pruefe "Stromausfall an $stellen Stellen: immer wieder der Stand davor" '[ "$fertig" = "$TEILE" ] && [ $stellen -gt 20 ] && [ $verloren = 0 ]'

echo
[ $FEHLER = 0 ] && echo "Alles in Ordnung" || { echo "$FEHLER Fehler"; exit 1; }
