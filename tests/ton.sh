#!/usr/bin/env bash
# Kommt wirklich Ton heraus? Die ganze Box ohne Display, mit echtem PipeWire, WirePlumber und mpv, der WirePlumber-Datei aus
# packaging/install.sh und einem Ersatz für Soloist. Der Ausgang ist stumm und wird abgehört: Podcast, Ansage und jedes Lied haben
# einen eigenen Ton. Alles spielt in einem eigenen Ordner, an der Tonanlage des Rechners ändert sich nichts.
#
#   bash tests/ton.sh [PROGRAMM] [SZENE …]     (PROGRAMM: target/debug/zepobox; ohne SZENE alle, je drei nebeneinander)
#
# Braucht pipewire, wireplumber, mpv, lame, dbus-run-session, curl, python3.
set -euo pipefail
HIER=$(cd "$(dirname "$0")/.." && pwd)
SZENEN=(nacheinander abbruch anfang stromlos heilen selbst leise)
PROGRAMM="${HIER}/target/debug/zepobox"
if [ -x "${1:-}" ] && [ -f "$1" ]; then PROGRAMM=$(realpath "$1"); shift; fi

if [ -z "${ZEPOBOX_TON:-}" ]; then
	[ $# -gt 0 ] || set -- "${SZENEN[@]}"
	W=$(mktemp -d)
	trap 'rm -rf "${W}"' EXIT
	mkdir "${W}/toene"
	python3 "${HIER}/tests/ton/toene.py" schreiben "${W}/toene"
	for t in podcast ansage; do lame --quiet -t -b 128 -r -s 48 --bitwidth 16 --signed --little-endian -m m "${W}/toene/${t}.roh" "${W}/toene/${t}.mp3" 2> /dev/null; done
	nr=0
	for szene in "$@"; do
		nr=$((nr + 1))
		# (mehr auf einmal, und mpv stockt: Dann ist es aus dem falschen Grund still)
		while [ "$(jobs -rp | wc -l)" -ge 3 ]; do sleep 0.5; done
		mkdir -p "${W}/${szene}"
		ZEPOBOX_TON="${W}/${szene}" ZEPOBOX_TON_TOENE="${W}/toene" \
			dbus-run-session bash "$0" "${PROGRAMM}" "${szene}" > "${W}/${szene}.txt" 2>&1 &
		pids[nr]=$!
	done
	FEHLER=0 nr=0
	for szene in "$@"; do
		nr=$((nr + 1))
		if wait "${pids[nr]}"; then e=ok; else e=FEHLER FEHLER=1; fi
		echo "== ${szene}: ${e}"
		cat "${W}/${szene}.txt"
	done
	exit "${FEHLER}"
fi

# ---------- Eine Szene ----------
W=${ZEPOBOX_TON}
read -r PORT RADIO < <(python3 -c 'import socket
a, b = (socket.create_server(("127.0.0.1", 0)) for _ in range(2))
print(a.getsockname()[1], b.getsockname()[1])')
export HOME="${W}/zuhause" XDG_RUNTIME_DIR="${W}/lauf" XDG_CONFIG_HOME="${W}/zuhause/.config" XDG_STATE_HOME="${W}/zuhause/.local/state" TMPDIR="${W}/tmp"
export no_proxy=127.0.0.1,localhost NO_PROXY=127.0.0.1,localhost
DATEN="${HOME}/daten"
WP="${XDG_CONFIG_HOME}/wireplumber/wireplumber.conf.d/80-zepobox-bluetooth.conf"
GEMERKT="${XDG_STATE_HOME}/wireplumber/stream-properties"
SEITE="http://127.0.0.1:${PORT}"
ERFOLG=1
mkdir -p "${DATEN}" "${XDG_RUNTIME_DIR}" "${TMPDIR}" "${XDG_CONFIG_HOME}/pipewire/pipewire.conf.d" "${W}/protokoll"
chmod 700 "${XDG_RUNTIME_DIR}"
schlecht() { echo "FEHLER: $*"; ERFOLG=0; }
aufhoeren() { echo "ABGEBROCHEN: $*"; grep -aE 'WARN|ERROR|panicked' "${W}"/protokoll/box* | tail -8; exit 1; }
aufraeumen() { local f; for f in "${W}"/pid.*; do [ ! -f "${f}" ] || kill -9 "$(cat "${f}")" 2> /dev/null || true; done; pkill -9 -f "${W}/" 2> /dev/null || true; }
trap aufraeumen EXIT
warten_auf() { local ende=$((SECONDS + $1)); shift; until "$@" > /dev/null 2>&1; do [ "${SECONDS}" -lt "${ende}" ] || return 1; sleep 0.2; done; }

# Der Abschnitt aus install.sh, der WirePlumber einstellt, in diesem Ordner statt auf der Box
einrichten() {
	sed -n '/^# Bluetooth-Kopfhörer auch ohne/,/^# BlueZ einstellen/p' "${HIER}/packaging/install.sh" | sed "s#/var/lib/zepobox#${HOME}#g; s#/etc/wireplumber#${XDG_CONFIG_HOME}/wireplumber#g; s#-o zepobox -g zepobox##" > "${W}/abschnitt.sh"
	grep -q 'WP_CONF=' "${W}/abschnitt.sh" || aufhoeren "Abschnitt in install.sh nicht gefunden"
	(
		chown() { :; }
		setpriv() { while [[ "$1" == --* ]]; do shift; done; "$@"; }
		warnung() { echo "!! $*"; }
		systemctl() { # --user -M zepobox@ stop|start|try-restart wireplumber.service
			case "$4" in stop) wp_aus ;; start) [ ! -S "${XDG_RUNTIME_DIR}/pipewire-0" ] || wp_an ;; try-restart | restart) [ ! -f "${W}/pid.wp" ] || { wp_aus; wp_an; } ;; esac
		}
		ABBILD=0
		. "${W}/abschnitt.sh"
	)
}
# So war es bis dev-0.0.21: ohne die Regel für die Abspieler
alte_einrichtung() { mkdir -p "$(dirname "${WP}")"; printf 'wireplumber.settings = {\n  device.routes.default-sink-volume = 0.003375\n}\n' > "${WP}"; }

pw_an() { setsid pipewire > "${W}/protokoll/pipewire" 2>&1 < /dev/null & echo $! > "${W}/pid.pw"; disown; warten_auf 5 test -S "${XDG_RUNTIME_DIR}/pipewire-0"; }
wp_an() { setsid wireplumber > "${W}/protokoll/wireplumber" 2>&1 < /dev/null & echo $! > "${W}/pid.wp"; disown; warten_auf 10 wpctl inspect @DEFAULT_AUDIO_SINK@; }
beenden() { # Name Signal
	[ -f "${W}/pid.$1" ] || return 0
	local p; p=$(cat "${W}/pid.$1"); rm -f "${W}/pid.$1"
	kill "-${2:-TERM}" "${p}" 2> /dev/null || return 0
	warten_auf 5 beendet "${p}" || kill -9 "${p}" 2> /dev/null || true
}
beendet() { ! kill -0 "$1" 2> /dev/null || grep -q ') Z' "/proc/$1/stat" 2> /dev/null; }
wp_aus() { beenden wp; }
LAUF=0
box_an() {
	LAUF=$((LAUF + 1))
	RUST_LOG=info setsid "${PROGRAMM}" --ohne-display "${HOME}/config.toml" > "${W}/protokoll/box${LAUF}" 2>&1 < /dev/null &
	echo $! > "${W}/pid.box"; disown
	warten_auf 30 curl -sf -o /dev/null "${SEITE}/" || aufhoeren "Die Box startet nicht"
	CSRF=$(hol "${SEITE}/api/session" | feld csrf)
	[ -n "${CSRF}" ] || aufhoeren "Keine Sitzung in der Eltern-App"
}
alles_an() { pw_an && wp_an || aufhoeren "PipeWire oder WirePlumber startet nicht"; box_an; }
# Ohne Vorwarnung, wie Strom weg. (WirePlumber schreibt eine Sekunde nach einer Änderung, ausgelastet später: So lange war sie vorher da)
strom_weg() { sleep 3; local n; for n in box wp pw; do beenden "${n}" KILL; done; pkill -9 -f "${W}/" 2> /dev/null || true; sleep 0.5; rm -f "${XDG_RUNTIME_DIR}"/pipewire-0*; }

hol() { curl -sf --max-time 10 -H "Cookie: zepobox=$(cat "${W}/anmeldung")" -H "X-CSRF: ${CSRF:-}" -H 'Content-Type: application/json' "$@"; }
feld() { python3 -c 'import json,sys; print(json.load(sys.stdin).get(sys.argv[1], ""))' "$1"; }
# (gleich nach dem Start ist Spotify noch nicht angemeldet, dann lehnt die Box ab)
steuern() { warten_auf 20 hol -o /dev/null -d "$1" "${SEITE}/api/control" || aufhoeren "Die Box lehnt ab: $1"; }
zustand() { [ "$(hol "${SEITE}/api/state" | feld state)" = "$1" ]; }
spielt() { warten_auf 25 zustand playing || schlecht "$1 spielt nicht: $(hol "${SEITE}/api/state" | feld state)"; }
stopp() { steuern '{"action":"stop"}'; sleep 0.7; }
podcast() { hol -o /dev/null "${SEITE}/api/episodes?id=testpodcast" && hol -o /dev/null -d '{"id":"testpodcast","episode":"testfolge","action":"play"}' "${SEITE}/api/episodes" || aufhoeren "Die Folge startet nicht"; }
ansage() { hol -o /dev/null -d '{"text":"Testansage"}' "${SEITE}/api/announce" || aufhoeren "Die Ansage startet nicht"; }
album() { steuern "{\"action\":\"play\",\"id\":\"$1\"}"; }

horchen() { # Sekunden
	local mal ist
	# („kaputt“: Es wurde nichts aufgenommen, etwa auf einem ausgelasteten Rechner. Das ist keine Stille, also noch einmal, etwas länger)
	for mal in 0 2 4; do
		rm -f "${W}/aufnahme.wav"
		timeout --signal=INT $(($1 + mal)) pw-record --target=testton -P '{ stream.capture.sink = true }' --rate=48000 --channels=2 --format=s16 "${W}/aufnahme.wav" 2> /dev/null || true
		ist=$(python3 "${HIER}/tests/ton/toene.py" hoeren "${W}/aufnahme.wav")
		[ "${ist}" = kaputt ] || break
	done
	echo "${ist}"
}
urteil() { # wann, Name des Tons, gehört
	if grep -qE "(^| )$2(:|$)" <<< "$3"; then echo "ok: $1: $3"; else schlecht "$1: zu hören ist „$3“, erwartet „$2“"; fi
	GEHOERT=$3
}
hoert() { # wann, Name des Tons, Sekunden
	urteil "$1" "$2" "$(horchen "${3:-2}")"
}
# Die Ansage klingt nur einmal: Erst läuft die Aufnahme, dann kommt die Durchsage. Und lange genug, denn auf einem vollen
# Rechner beginnt sie Sekunden später
aufgenommen() { [ "$(stat -c %s "${W}/aufnahme.wav" 2> /dev/null || echo 0)" -gt 20000 ]; }
# Wie lange es dauerte, steht immer dabei. In Ruhe sind mehr als 4 s ein Fehler; auf einem vollen Rechner zählt nur, dass sie kommt
ANSAGE_MAX=4 LAST_AB=8
ansage_hoeren() { # wann
	local mal ist aufnahme ab von last
	for mal in 1 2 3; do
		rm -f "${W}/aufnahme.wav"
		timeout --signal=INT 15 pw-record --target=testton -P '{ stream.capture.sink = true }' --rate=48000 --channels=2 --format=s16 "${W}/aufnahme.wav" 2> /dev/null &
		aufnahme=$!
		warten_auf 10 aufgenommen || true
		# (so viele Sekunden waren schon aufgenommen, als die Durchsage verlangt wurde: 48000 × 2 Spuren × 2 Byte)
		ab=$(($(stat -c %s "${W}/aufnahme.wav" 2> /dev/null || echo 44) - 44))
		ansage
		wait "${aufnahme}" || true
		ist=$(python3 "${HIER}/tests/ton/toene.py" hoeren "${W}/aufnahme.wav")
		[ "${ist}" = kaputt ] || break
	done
	urteil "$1" ansage "${ist}"
	von=$(python3 "${HIER}/tests/ton/toene.py" beginn "${W}/aufnahme.wav" ansage)
	[ -n "${von}" ] || return 0
	read -r last _ < /proc/loadavg
	von=$(LC_ALL=C awk -v v="${von}" -v b="${ab}" 'BEGIN { s = v - b / 192000; printf "%.1f", (s > 0 ? s : 0) }')
	echo "Ansage begann nach ${von} s (Last ${last})"
	if LC_ALL=C awk -v v="${von}" -v l="${last}" -v m="${ANSAGE_MAX}" -v g="${LAST_AB}" 'BEGIN { exit !(v > m && l < g) }'; then
		schlecht "$1: begann erst nach ${von} s, in Ruhe höchstens ${ANSAGE_MAX}"
	fi
}
# Alle drei Abspieler nacheinander
alle_drei() { # wann
	podcast; spielt "Podcast"; sleep 1; hoert "$1, Podcast" podcast; stopp
	ansage_hoeren "$1, Ansage"
	album album2; spielt "Spotify"; sleep 1; hoert "$1, Spotify" lied0; stopp
}

stroeme() { # Eigenschaften der Abspieler: „Nummer Lautstärke“
	pw-dump 2> /dev/null | python3 -c 'import json, sys
for o in json.load(sys.stdin):
    i = o.get("info") or {}
    if (i.get("props") or {}).get("media.class") == "Stream/Output/Audio":
        v = [p["channelVolumes"][0] for p in i["params"].get("Props", []) if p.get("channelVolumes")]
        print(o["id"], v[0] if v else "-")'
}
stummgemerkt() { mkdir -p "$(dirname "${GEMERKT}")"; printf '[stream-properties]\nOutput/Audio:media.role:Music={"channelMap":["FL", "FR"], "mute":false, "volume":1.000000, "channelVolumes":[0.000000, 0.000000]}\nAudio/Sink:node.name:testton={"mute":false, "volume":1.000000, "channelMap":["FL", "FR"], "channelVolumes":[0.027000, 0.027000]}\n' > "${GEMERKT}"; }

vorbereiten() {
	cat > "${XDG_CONFIG_HOME}/pipewire/pipewire.conf.d/testton.conf" <<-'ENDE'
		context.objects = [ { factory = adapter args = {
		  factory.name = support.null-audio-sink node.name = "testton" node.description = "Stummer Ausgang"
		  media.class = Audio/Sink audio.position = [ FL FR ] monitor.channel-volumes = true } } ]
	ENDE
	python3 -c 'import secrets; print(secrets.token_hex(32))' > "${W}/anmeldung"
	python3 "${HIER}/tests/testbox/daten.py" anlegen "${DATEN}" "${RADIO}" "${W}/anmeldung" > /dev/null
	python3 - "${DATEN}" <<-'ENDE'
		import json, sys
		o = sys.argv[1]
		m = json.load(open(f"{o}/media.json"))
		for n, uri in ((2, "abcdefghijkl0123456789"), (3, "bcdefghijkl01234567890")):
		    m["items"].append({"id": f"album{n}", "artist": "Die Erfundenen", "title": f"Album {n}", "category": "audiobook", "cover": "", "source": {"kind": "spotify", "uri": f"spotify:album:{uri}"}})
		json.dump(m, open(f"{o}/media.json", "w"))
		s = json.load(open(f"{o}/settings.json"))
		s["speech"] = {"gong": False, "announce_pause": True}
		json.dump(s, open(f"{o}/settings.json", "w"))
	ENDE
	cat > "${HOME}/config.toml" <<-ENDE
		data_dir = "${DATEN}"
		cache_dir = "${HOME}/zwischen"
		runtime_dir = "${XDG_RUNTIME_DIR}/zepobox"
		[volume]
		start = 30
		max = 63
		[web]
		port = ${PORT}
		https_port = 0
		[power]
		kind = "simulated"
		[spotify]
		auto_update = false
		soloist_path = "${W}/ersatz"
	ENDE
	printf '#!/bin/sh\nexec python3 %q "$@"\n' "${HIER}/tests/ton/ersatz.py" > "${W}/ersatz"
	chmod 755 "${W}/ersatz"
	echo erfundener-schluessel > "${DATEN}/soloist.key"
	# Die Ansage ist schon geholt (Name der Datei wie in src/sprache.rs, file_for)
	mkdir -p "${HOME}/zwischen/ansagen"
	cp "${ZEPOBOX_TON_TOENE}/ansage.mp3" "${HOME}/zwischen/ansagen/$(printf 'de|Testansage' | sha256sum | cut -c1-32).mp3"
	setsid python3 "${HIER}/tests/testbox/radio.py" senden "${ZEPOBOX_TON_TOENE}/podcast.mp3" "${RADIO}" > /dev/null 2>&1 & echo $! > "${W}/pid.radio"; disown
	warten_auf 10 curl -sf -o /dev/null "http://127.0.0.1:${RADIO}/da" || aufhoeren "Der Testsender startet nicht"
	SOLOIST="${DATEN}/soloist-data"
	mkdir -p "${SOLOIST}"
}

# ---------- Szenen ----------
# Weiterhören bei Lied 3 spult stumm vor, danach ist alles zu hören, auch die anderen Abspieler
nacheinander() {
	einrichten; alles_an
	alle_drei "frisch"
	album album2; spielt Spotify; sleep 1
	album album1; spielt Spotify; sleep 1.5; hoert "nach dem stummen Vorspulen" lied3; stopp
	alle_drei "danach"
}
# Mitten im stummen Vorspulen bricht es ab
abbruch() {
	einrichten; alles_an
	album album2; spielt Spotify; sleep 1
	touch "${SOLOIST}/haengt"
	album album1; sleep 1.2
	podcast; spielt Podcast; sleep 1; hoert "Vorspulen hängt, Podcast angetippt" podcast; stopp
	ansage_hoeren "danach Ansage"
	# Der Spotify-Player stürzt dabei ab
	album album1; sleep 1.2
	rm -f "${SOLOIST}/haengt"
	pkill -9 -f "ersatz.py --device-name.*${W}/" || schlecht "Kein Ersatz für Soloist gefunden"
	sleep 6
	album album2; spielt "Spotify nach dem Absturz"; sleep 1; hoert "nach dem Absturz, Spotify" lied0; stopp
	# „lauter“ kommt eine Weile nicht an
	touch "${SOLOIST}/taub"
	album album1; sleep 5
	rm -f "${SOLOIST}/taub"
	sleep 14; hoert "„lauter“ ging verloren, die Box stellt es nach" "lied[0-9]+"; stopp
}
# Am Anfang einer Liste ist es still, bis Soloist sagt, ob er mischt. Hier sagt er es nie, und dann kommt etwas dazwischen
anfang() {
	einrichten; alles_an
	touch "${SOLOIST}/schweigt"
	album album2; spielt Spotify; sleep 4; hoert "Er sagt nicht, ob er mischt" lied0
	touch "${SOLOIST}/trennt"
	album album3; spielt Spotify; sleep 5; hoert "Verbindung weg" lied0
	touch "${SOLOIST}/handy"
	album album2; sleep 1.5
	podcast; spielt Podcast; sleep 1; hoert "das Handy übernimmt, danach Podcast" podcast; stopp
	album album3; spielt Spotify; sleep 4; hoert "danach Spotify" lied0
	# Strom weg, solange es still ist („taub“: damit es das lange genug bleibt)
	touch "${SOLOIST}/taub"
	album album2; strom_weg
	rm -f "${SOLOIST}/taub"
	alles_an
	alle_drei "Strom weg am Anfang der Liste"
}
# Strom weg, während stumm vorgespult wird
stromlos() {
	einrichten; alles_an
	album album2; spielt Spotify; sleep 1
	touch "${SOLOIST}/haengt"
	album album1; sleep 1.5
	strom_weg
	rm -f "${SOLOIST}/haengt"
	alles_an
	alle_drei "nach dem Stromausfall"
}
# Eine Box, auf der dev-0.0.21 schon alles stumm gemacht hat
heilen() {
	alte_einrichtung; stummgemerkt; pw_an && wp_an || aufhoeren "PipeWire startet nicht"
	# (Gegenprobe: So klingt es ohne die neue Version. Findet der Test hier Ton, taugt er nichts)
	setsid mpv --no-config --no-video --really-quiet --no-terminal --ao=pipewire "${ZEPOBOX_TON_TOENE}/podcast.mp3" > /dev/null 2>&1 & local alt=$!; disown
	sleep 1.5; hoert "Gegenprobe, vor dem Update stumm" nichts
	# (install.sh läuft, während die alte Version noch spielt; danach startet die neue)
	einrichten
	grep -q 'Output/Audio' "${GEMERKT}" && schlecht "Die gemerkte 0 steht noch da: Eine ältere Version wäre wieder stumm"
	grep -q '^Audio/Sink:node.name:testton=' "${GEMERKT}" || schlecht "Die Lautstärke des Ausgangs ist vergessen"
	kill -9 "${alt}" 2> /dev/null || true
	box_an
	alle_drei "nach dem Update"
	cp "${WP}" "${W}/wp.davor"
	local vorher; vorher=$(cat "${W}/pid.wp")
	einrichten
	[ "${vorher}" = "$(cat "${W}/pid.wp")" ] && cmp -s "${WP}" "${W}/wp.davor" && echo "ok: Ein zweites Update lässt WirePlumber in Ruhe" || schlecht "Ein zweites Update startet WirePlumber neu"
}
# Der Stream steht auf 0, obwohl die Box „spielt“ zeigt: Sie stellt ihn selbst zurück und vermerkt es. Hier mit der alten
# Einrichtung: Auch dann darf es nicht still bleiben.
# Sie sieht nur nach, wenn eine 0 entstehen kann (Beginn, Sprung, Titelwechsel, Ansage, neuer Ausgang), nicht im Takt. Eine 0
# mitten im Lied, wie hier von Hand gestellt, fällt also erst beim nächsten Anlass auf. Einen Auslöser dafür kennen wir auf
# der Box nicht; findet sich einer, wird er selbst behoben
alle_stroeme() { stroeme 2> /dev/null | while read -r nr _; do wpctl "$1" "${nr}" "$2"; done; }
selbst() {
	alte_einrichtung; stummgemerkt; alles_an
	podcast; spielt Podcast; sleep 7; hoert "gemerkte 0, Podcast heilt sich" podcast
	alle_stroeme set-mute 1
	sleep 3; hoert "Gegenprobe, mitten im Hören stumm" nichts
	steuern '{"action":"toggle"}'; sleep 1; steuern '{"action":"toggle"}'; spielt "Podcast nach der Pause"
	sleep 7; hoert "stumm, dann Pause und weiter" podcast
	alle_stroeme set-mute 1
	ansage; sleep 14; hoert "stumm, dann eine Ansage, danach Podcast" podcast; stopp
	ansage_hoeren "danach Ansage"
	album album2; spielt Spotify; sleep 9
	alle_stroeme set-volume 0
	sleep 3; hoert "Gegenprobe, Spotify mitten im Lied auf 0" nichts
	steuern '{"action":"next"}'; sleep 7; hoert "Spotify auf 0, dann das nächste Lied" lied1; stopp
	# (beim Beenden schreibt die Box, was noch aussteht)
	beenden box
	local n; n=$(cat "${DATEN}"/diagnose/tag-*.jsonl | grep -c '"ABSPIELER_STUMM"' || true)
	[ "${n}" -ge 3 ] && echo "ok: steht ${n}-mal in der Diagnose" || schlecht "In der Diagnose steht es ${n}-mal statt 3-mal"
}
# Leiser Start und Hörschutz: Der Ausgang (ohne Routen) kommt nach dem Neustart nicht mit 100 % wieder
leise() {
	einrichten; alles_an
	steuern '{"action":"volume","value":20}'
	podcast; spielt Podcast; sleep 1; hoert "20 %" podcast
	local soll; soll=$(sed -n 's/.*podcast:\([0-9]*\).*/\1/p' <<< "${GEHOERT}")
	# (Messprobe: Ohne monitor.channel-volumes hörte der Test auch einen stummen Ausgang, und alles wäre grün. Die Box hält
	# dabei still: Sie sieht regelmäßig nach dem Ausgang und schaltet ihn wieder an, auf einem vollen Rechner vor dem Ende
	# der Aufnahme. mpv spielt weiter)
	kill -STOP "$(cat "${W}/pid.box")"
	wpctl set-mute @DEFAULT_AUDIO_SINK@ 1; hoert "Messprobe, Ausgang stumm" nichts; wpctl set-mute @DEFAULT_AUDIO_SINK@ 0
	kill -CONT "$(cat "${W}/pid.box")"
	stopp; strom_weg
	pw_an && wp_an || aufhoeren "PipeWire startet nicht"
	# (noch ohne die Box: Was ein Abspieler jetzt ausgäbe, ist so laut, wie WirePlumber den Ausgang anlegt)
	setsid mpv --no-config --no-video --really-quiet --no-terminal --ao=pipewire "${ZEPOBOX_TON_TOENE}/podcast.mp3" > /dev/null 2>&1 & local m=$!; disown
	sleep 1.5; hoert "Neustart, bevor die Box stellt" podcast
	local ist; ist=$(sed -n 's/.*podcast:\([0-9]*\).*/\1/p' <<< "${GEHOERT}")
	[ -n "${ist}" ] && [ "${ist}" -le $((${soll:-0} * 12 / 10 + 2)) ] && echo "ok: nicht lauter als vorher (${ist}, vorher ${soll})" || schlecht "Der Ausgang ist nach dem Neustart lauter: ${ist} statt ${soll}"
	kill -9 "${m}" 2> /dev/null || true
	box_an
	steuern '{"action":"volume","value":100}'
	podcast; spielt Podcast; sleep 1; hoert "100 % verlangt, 63 % erlaubt" podcast
	ist=$(sed -n 's/.*podcast:\([0-9]*\).*/\1/p' <<< "${GEHOERT}")
	# (der Ton hat einen Pegel von 11314; 0,63 hoch 3 davon sind 2829. Aus einer Spur macht mpv zwei leisere)
	[ -n "${ist}" ] && [ "${ist}" -gt 1400 ] && [ "${ist}" -le 2950 ] && echo "ok: Hörschutz gilt (${ist})" || schlecht "Hörschutz: ${ist}, erlaubt höchstens 2829"
	album album2; spielt Spotify; sleep 1; hoert "Spotify, auch höchstens 63 %" lied0
	ist=$(sed -n 's/.*lied0:\([0-9]*\).*/\1/p' <<< "${GEHOERT}")
	[ -n "${ist}" ] && [ "${ist}" -le 2950 ] || schlecht "Hörschutz bei Spotify: ${ist}"
}

vorbereiten
"$1"
if [ "${ERFOLG}" = 0 ]; then
	echo "-- Protokoll der Box:"
	grep -ahE ' (WARN|ERROR) |Ausgang|bestätigt|panicked|Ansage|Durchsage' "${W}"/protokoll/box* | cut -c1-200 | tail -25
	exit 1
fi
