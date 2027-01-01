# Konzept: Diagnose für die ZePoBox

**Status: gebaut** (25.12.2026). Flugschreiber, Befunde, die Seite in der Eltern-App, das Auswerten am PC und das
verschlüsselte Senden gibt es (`src/diagnose/`). **Noch Plan** sind die Sensoren für Home Assistant (Abschnitt 8). Geschrieben
wurde das Konzept am 21.12.2026 vor dem Bau; an manchen Stellen klingt es deshalb noch nach Vorhaben.

## 0. Ziel

Heute läuft die Fehlersuche so: Auf der Box hakt etwas (meist Spotify), das Protokoll wird kopiert und von Hand
ausgewertet. Das ist mühsam, und im Protokoll stehen Dinge, die die Box nicht verlassen sollen.

**Ziel:** Die Box schreibt selbst eine **Diagnose-Datei**, die alles enthält, was man zur Fehlersuche braucht, aber
nichts über die Familie, das Kind oder die gehörten Inhalte. Mit dieser Datei soll man:

1. **jedes Problem bemerken**, auch solche, an die beim Programmieren niemand gedacht hat,
2. **die Ursache erkennen**, ohne das Protokoll zu lesen (Ablauf, Zeiten, Exit-Codes, Zustand von Netz, Speicher,
   Ton),
3. **die Software automatisch verbessern**: Die Datei wird maschinell ausgewertet, bekannte Fehler heilt die Box
   selbst, und aus einem Fehlerablauf wird ein Testfall.

Diese Datei soll die Protokolle bei der Fehlersuche ersetzen. Sie kann ohne Bedenken weitergegeben werden, auch zur
Auswertung mit einer KI, weil nichts Persönliches darin steht.

## 1. Grundsätze

| Grundsatz | Bedeutung |
|---|---|
| **Kein Fernzugang** | Kein SSH, kein Tunnel, keine Befehle von außen. Die Diagnose ist eine Einbahnstraße. |
| **Datenschutz zuerst** | Im Zweifel wird ein Wert **nicht** erhoben. |
| **Nur festgelegte Werte** | Jeder Eintrag besteht aus Codes und Zahlen, die im Programm fest definiert sind. **Kein Protokolltext**, keine Meldungen von Soloist/mpv im Wortlaut (Ausnahme mit Wortliste: Abschnitt 5). |
| **Keine Kennung** | Kein Name, keine Geräte-Nummer, keine IP, kein WLAN-Name, keine MAC, keine Uhrzeit, kein Datum. |
| **Nichts über Inhalte** | Keine Titel, Sender, Podcasts, Spotify-Kennungen, Kacheln, Suchbegriffe. Nur die **Art** („Spotify-Album“, „Podcast“, „Radio“). |
| **Eltern entscheiden** | Die Datei bleibt auf der Box. Senden ist ab Werk an, die Eltern werden bei der Einrichtung **einmal ausdrücklich gefragt** und können es jederzeit abschalten (Abschnitt 8). |

### Warum keine Protokolle

Im Protokoll stehen schon heute: jede Zeile, die Soloist ausgibt, im Wortlaut (`soloist: …`, darin z. B. der
Gerätename der Box, oft mit dem Namen des Kindes), Fehlermeldungen von Soloist (`Soloist meldet: …`), Namen der
Home-Assistant-Geräte, Adressen von Feeds und Streams. Ein Filter für freien Text ist nie vollständig. Deshalb
verlässt Protokolltext die Box nie. Die Diagnose misst **zusätzlich** an denselben Stellen, aber in festen Feldern.

## 2. Bausteine

```
 Programmteile (Soloist, mpv, Ton, Netz, Oberfläche …)
        │  diagnose::ereignis(…)        nur Codes + Zahlen
        ▼
 ┌────────────────────────────────────────────────────────────┐
 │ Flugschreiber   Ringpuffer: Ereignisse mit Zeit seit Start  │
 │ Zustand         Netz · Speicher · Temperatur · Strom · Ton  │◄── alle 10 s gemessen
 │ Befund-Regeln   erkennen Fehlerbilder + vermutliche Ursache │
 │ Selbstheilung   bekannte Fehler beheben, Erfolg messen      │
 └────────────────────────────────────────────────────────────┘
        │
        ▼
 Diagnose-Datei (/var/lib/zepobox/diagnose/*.jsonl, max. 7 Tage, max. 2 MB)
        │
        ├──► Eltern-App „Zustand“ (Ampel, Klartext, Herunterladen)
        ├──► Home Assistant (Sensoren, nur im Heimnetz)
        └──► Auswerte-Werkzeug (am PC): Bericht, Ursachen, Testfälle
```

### 2.1 Flugschreiber (Ereignisse)

Jedes Ereignis ist eine Zeile mit:

- `t`: Millisekunden seit Programmstart, `lauf`: Nummer des Programmstarts (zählt hoch, damit man Neustarts sieht),
- `e`: Ereignis-Code aus einer festen Liste (`enum` im Code),
- Zusatzfelder, ausschließlich **Zahlen, Ja/Nein oder Werte aus festen Listen**.

Erfasst wird **der Ablauf**, nicht nur das Ergebnis: Befehl gegeben → Antwort nach x ms → Zustand gewechselt →
Verbindung weg → Prozess beendet mit Code/Signal. Genau das, was man heute im Protokoll von Hand nachverfolgt.

Beispiele für Ereignisse (Auswahl, vollständige Liste im Code):

| Bereich | Ereignisse |
|---|---|
| Bedienung | `KACHEL_GETIPPT` (Art: Spotify-Album/Playlist/Künstler/Podcast/ARD/Radio), `TASTE` (Play/Pause/Weiter/Zurück), `MEHRFACH_GETIPPT` (gleiche Kachel ≥ 3× in 10 s – Hinweis auf „nichts passiert“) |
| Wiedergabe | `WIEDERGABE_ANGEFORDERT`, `WIEDERGABE_LAEUFT` (+ ms seit Anforderung), `WIEDERGABE_PAUSE`, `WIEDERGABE_ENDE` (Grund: Ende des Inhalts / Benutzer / Schlaftimer / Spielzeit / Ausschalten / anderes Gerät / Ansage der Box / **unerwartet**) |
| Soloist | `SOLOIST_START`, `SOLOIST_WS_ADRESSE` (+ ms), `SOLOIST_WS_VERBUNDEN`, `SOLOIST_WS_GETRENNT` (Art: Close / Fehler / Ende), `SOLOIST_ANMELDUNG` (angemeldet ja/nein), `SOLOIST_MELDUNG` (Muster-Nummer, siehe 5), `SOLOIST_ENDE` (Exit-Code **oder Signal**, Laufzeit), `SOLOIST_LADEN` (Ergebnis), `SOLOIST_ABGELAUFEN`, `SOLOIST_GEWECHSELT` (seit Format 16: Beim Einschalten lag ein neuer Soloist bereit, übernommen ja/nein; die Auswertung zählt Abstürze danach), `SOLOIST_STOPP` (Status aus fester Liste, beim letzten Titel ja/nein, höchstens 5 s vor dem Ende des Titels ja/nein), `SOLOIST_START_HAENGT` (14 s nach „play“ ist nichts zu hören: letzter Status aus fester Liste, Titelwechsel gekommen ja/nein, wartet auf Weiterhören ja/nein, Anzahl Titel, die beim Vorspulen fehlen), `VOM_HANDY` (seit Format 14: Es läuft etwas, das am Handy gestartet wurde; ob Soloist nennt, was es ist, und ob es zu einem Eintrag der Box gehört, beides ja/nein) |
| mpv | `MPV_START`, `MPV_BEREIT`, `MPV_ENDE` (Code/Signal), `STREAM_PUFFERT` (+ Dauer), `STREAM_FEHLER` (Art: Netz / HTTP-Status-Klasse / Format) |
| Ton | `AUSGANG` (Lautsprecher/Bluetooth), `LAUTSTAERKE_UNLESBAR` (seit Format 8: 5-mal hintereinander nicht zu lesen, während Ton lief; der Ton wird nicht gesperrt), `START_ZU_LAUT` (seit Format 12: Nach dem Start war der Ausgang lauter als eingestellt oder nicht rechtzeitig zu lesen; etwas (bis 10 Prozentpunkte), deutlich (bis 25) oder viel zu laut, nie die Lautstärke selbst; Millisekunden bis es stimmte, ab 60 000 stimmte es immer noch nicht; ob der Ton da schon frei war), `ABSPIELER_STUMM` (seit Format 13: Die Box zeigte „spielt“, aber der Abspieler stand auf 0; wo: Soloist, Stream bei Spotify oder Stream bei Podcast und Radio. Die Box hat ihn selbst wieder aufgedreht), `PW_KNOTEN_FEHLT`, `TON_STILL` (Wiedergabe läuft, aber kein Signal) |
| Spotify | `SOLOIST_SPRUNG` (seit Format 15: Zu einem anderen Titel vorgespult, durch einen Tipp in der Titelliste oder beim Weiterhören; Weite nur als Klasse NAH (1–9 Titel), MITTEL (10–29) oder WEIT (ab 30); Millisekunden bis zum Ton. seit Format 16 auch `neustart`: Der Sprung kam nicht an, und die Playlist begann dafür neu, ja/nein. Nie Titel oder Nummer; was die Box von selbst neu lädt, zählt nicht). Daran entscheidet sich, ob sich ein direkter Sprung lohnt. `SOLOIST_SPRUNG_ENDE` (seit Format 18: Wie ein Sprung ausging: LIED oder NUMMER = angekommen, ZU_LANGE, FEHLT oder KAM_NICHT_AN = aufgegeben; dazu die Nummer des Ziels, die von der Box gezählte Nummer und wie viele vorige und kommende Titel Soloist dort nennt. Zeigt, ob er die Liste kürzt. Nie Titel, Adressen oder Kennungen). `TITEL_LISTE` (seit Format 16, wenn eine lange fremde Playlist zu Ende ist: Nennt Soloist je Lied eine Kennung ja/nein, nennt die öffentliche Seite eine ja/nein, an wie vielen Plätzen widersprachen sich die Namen). Nie Titel, Adressen oder Kennungen |
| Bluetooth | `BT_SUCHE` (seit Format 14, nur Anzahlen: Suche ließ sich nicht starten ja/nein, Geräte in der Nähe, davon kein Tongerät, davon gezeigt ohne Namen; `entferntes`: das zuletzt entfernte Gerät nicht gesehen / aussortiert / ohne Namen gezeigt / gezeigt). `BT_EINSCHALTEN` (seit Format 17: Bluetooth ließ sich nicht einschalten; Grund `GESPERRT` / `KEINE_ANTWORT` / `ABGELEHNT` / `KEIN_CHIP`, dazu ob der Strom seit dem Start einmal zu schwach war). Zähler `bt_von_allein` (seit Format 17): ein Kopfhörer war verbunden, ohne dass die Box ihn rief. Nie Namen oder Adressen; welches Gerät entfernt wurde, bleibt im Speicher der Box |
| Start | `START_ZEITEN` (seit Format 14, einmal je Hochfahren: Millisekunden seit dem Start des Systems bis Programm, Fenster, erstes Bild mit der Startseite, Ton frei, Spotify angemeldet, alles zusammen; was nach zwei Minuten fehlt, steht nicht da). Keine Uhrzeit |
| Netz | `WLAN_WEG`, `WLAN_DA` (+ Signalstufe), `INTERNET_WEG`, `DNS_FEHLER`, `INTERNET_DA` |
| System | `UNTERSPANNUNG`, `DROSSELUNG`, `SPEICHER_KNAPP`, `OOM_KILL` (welcher Prozess: ZePoBox/Soloist/mpv), `SD_FEHLER` (Datei-Art), `APP_START` (vorher sauber beendet; nach „unsauber“: `hochgefahren` ja/nein, also Strom weg oder nur das Programm), `APP_ABSTURZ` (Code-Stelle), `UI_HAENGT` (+ ms; `bei`: längste einzelne Arbeit der Oberfläche aus fester Liste, `bei_ms`: ihre Dauer; `stelle`: Meldung, Zeichnen, Ausgabe ans Display oder Sonstiges; `faden`: rechnet, wartet oder hängt im System; `nachgeladen`: Zahl der von der Karte nachgeladenen Speicherseiten; `system_ms`: so lange stand das ganze System); seit Format 8: `UI_STEHT` (steht seit 10 s und steht noch, sofort auf der Karte), `KERN_STEHT` (15 s ohne Lebenszeichen des Kerns), `KERN_HAENGT` (lebt wieder, + ms), `IM_STILLSTAND_AUS` (der Lauf davor endete, während Display, Kern oder beide standen) |
| WLAN | `WLAN_VERBINDEN` (Ergebnis: ok / Passwort / nicht gefunden / Adresse / kein Empfänger / gesperrt / Zeit), `WPS` (Ergebnis) |
| Dienste | `DIENST_FEHLER` (welcher Dienst: Spotify, Google-Stimme, Apple, ARD, Radio-Verzeichnis, Podcast, Cover-Suche, GitHub; Art: kein Netz / Zeit / Status + Nummer / Antwort) – nie, wonach gefragt wurde |
| Spotify bremst | `SPOTIFY_BREMST` (seit Format 7: Dauer der Pause in Minuten, dazu die Anfragen der 24 Stunden davor als Anzahl je Art – Künstler-Alben, Suche, Playlists, Album, Konto, Sonstiges – und Anlass – Abgleich, Vorrat, Wunsch; seit Format 9 auch `genau`: Art, Anlass und Seite der auslösenden Anfrage, Grund laut Spotify – Kontingent, anderer, keiner –, Anfragen in den 30 s, 5 min, 60 min und 24 h davor, Zahl der verschiedenen Künstler), `SPOTIFY_PAUSE_ENDE` (seit Format 9, mit der ersten Anfrage danach: wie oft das Display ein Kind deswegen abwies), `SPOTIFY_TROTZ_PAUSE` (seit Format 10, einmal je Pause: dieser Bereich ruht, jener antwortet) – nie, wonach gefragt wurde |
| Absagen am Display | `ABSAGE` (seit Format 11): wo (Suche, Künstler in der Suche, Titel eines Treffers, Wunsch, Künstler-Kachel, Folgen, Abspielen, Weiterblättern, Sortieren, Kopfhörer, Ausschalten) und Grund (Spotify-Pause, Spotify startet noch, Spotify geht nicht, kein Konto, nicht eingerichtet, noch nicht da, ging nicht, leer, lädt noch, Update läuft; von den Eltern gewollt: Spielzeit, Grenze, nicht für Kinder). Nie, was das Kind wollte: kein Name, kein Suchwort |
| Startseite geändert | `STARTSEITE`, `STARTSEITE_VIELE` (seit Format 12): Ein Eintrag oder Künstler-Abo kam dazu oder verschwand. Auslöser (Display, Eltern-App, Wunsch, Abgleich mit Spotify, Backup, Sicherungskopie eingesprungen, MuPiBox-Import, Zurücksetzen, erste Aufnahme, unbekannt), Art, Rubrik als Nummer, „vom Kind“, Alter des Datums (heute, 1–7 Tage, älter, unklar), war es schon einmal da und entfernt, erster Start nach einem Update. Die Zeit seit dem Programmstart steht wie bei jedem Ereignis dabei. Mehr als 8 auf einmal: eine Zeile mit Anzahl. Höchstens 40 am Tag, dazu 40 für Ungeklärtes. Nie welcher Eintrag |
| Vom Kind geholt | `VOM_KIND` (seit Format 12): Ein Eintrag kam als „vom Kind“ auf die Startseite. Weg (Vorrat, Podcast oder Radio für Kinder, eigene Playlist, freigegebener Wunsch, Backup), Art der Quelle, Rubrik als Nummer; am Display dazu: Millisekunden seit dem Seitenwechsel und seit dem Tipp davor, Zahl der Tipps in 10 s, ob das Display kurz davor dunkel war. Aus einem Backup höchstens 20. Nie welcher Eintrag |
| Stocken | `STOCKUNG` (seit Format 11): mitten im Titel war es mindestens eine halbe Sekunde still, ohne dass jemand angehalten hat (gleich nach einer Bedienung zählt es erst ab 3 s). Dauer, Art der Quelle, wer zuletzt bedient hat und wie viele Sekunden davor, ob das Netz weg war, ob der Ton den Ausgang wechselte, ob es von selbst weiterging. Höchstens 60 je Stunde. Nie der Titel |
| Ansagen | `ANSAGE_STUMM` (der Ton ließ sich nicht abspielen) |
| Eltern-App | `SEITE_FEHLER` (Datei aus fester Liste, Zeile) – nie die Meldung selbst |
| Wartung | `UPDATE_GESTARTET`, `UPDATE_ERGEBNIS` (ok / laden / einspielen / zurück zur vorigen Version), `SYSTEM_UPDATE`, `SYSTEM_STAND` (seit Format 19, einmal je Start und nach jedem Lauf: Alter des letzten Erfolgs als nie / bis 7 / bis 30 / bis 90 Tage / älter, Ergebnis ok / Uhr / Platz / Netz / Paket / belegt / Testmodus, wartende heikle Pakete keine / bis 5 / bis 20 / mehr) |

**Erfasst wird der Auslöser**, nie welche Person: Display, Eltern-App oder von selbst, bei Einträgen auf der Startseite auch
„vom Kind geholt“ (am Display oder über einen Wunsch).

**Nicht erfasst:** Uhrzeiten, genaues Datum, Titel, Kachel-Nummer, eingestellte Lautstärke, Spielzeit-Regeln.

**Poweruser-Modus (seit Format 3, nur die Box des Entwicklers):** `TEST_START`, `TEST` (welcher Test aus fester Liste,
Ergebnis, Zeile im Quellcode, Dauer), `TEST_TON` (Schritt und Ergebnis aus festen Listen, lautester Pegel in dB,
Millisekunden bis zum Ton; keine Aufnahme) und `TEST_RUNDE` (Zähler). Im Kopf steht dann `poweruser: true`; die Auswertung
trennt diese Box damit von den anderen. Konzept: [poweruser-konzept.md](poweruser-konzept.md).

### 2.2 Zustand (Schnappschuss)

Alle 10 s misst die Box einige Werte und hängt sie **an jeden Befund** an (Abschnitt 3). Damit sieht man bei jedem
Fehler sofort die Umstände:

| Feld | Werte |
|---|---|
| `netz` | WLAN verbunden, Signalstufe (gut/mittel/schwach), DNS ok, letzter erfolgreicher Internet-Test vor x s |
| `system` | Temperatur (5-°C-Stufen), freier Arbeitsspeicher (25-MB-Stufen), Last, Unterspannung jetzt/seit Start, gedrosselt |
| `ton` | Ausgang, PipeWire-Knoten von Soloist/mpv vorhanden, Signal fließt ja/nein |
| `spotify` | Zustand (kein Schlüssel / startet / nicht gekoppelt / bereit / defekt), Alter des Soloist-Builds in Tagen, Soloist läuft seit x s, WebSocket verbunden seit x s |
| `wiedergabe` | Quelle (Art), Status, Position läuft ja/nein |

Quellen auf der Box: `/sys/class/thermal`, `vcgencmd get_throttled`, `/proc/meminfo`, `memory.events` der
eigenen cgroup (`oom_kill`-Zähler), `wpctl status`/PipeWire, NetworkManager, eigener Zustand.

### 2.3 Gerät (seit Format 2)

Eine Zeile `geraet`, bei Änderung und einmal am Tag. Den größten Teil darf nur root lesen: `packaging/bericht.sh`
misst alle fünf Minuten und legt Zahlen und feste Wörter in `/run/zepobox-geraet` ab; die Box prüft sie gegen feste
Listen (`src/diagnose/geraet.rs`).

| Feld | Werte |
|---|---|
| `breite`, `hoehe`, `hz`, `takt_khz` | Bildmodus, wie er wirklich läuft |
| `zeichnet` | Grafikeinheit oder Prozessor |
| `licht`, `licht_max` | Helligkeit in Stufen des Displays |
| `overlay`, `auto_erkennung` | welches Display-Overlay eingetragen ist; ob das System das Display selbst sucht |
| `dsi_fehler`, `grafik_fehler`, `usb_getrennt`, `firmware_fehlt`, `karte_fehler` | Anzahl der Kernel-Meldungen dieser Art seit dem Hochfahren |
| `wlan_empfaenger`, `wlan_treiber`, `wlan_anschluss`, `funk_gesperrt` | Anzahl, Bauart (feste Liste), USB oder eingebaut |
| `wlan_abgelehnt`, `wlan_abbrueche`, `dienst_neustarts` | Anzahl seit dem Hochfahren |

### 2.4 Leistung (seit Format 4)

Jede Viertelstunde eine Zeile `leistung` mit Höchst- und Tiefstwerten. Sie soll zeigen, ob ein Pi Zero 2 W (512 MB)
reicht. Die Box **liest nur mit**, was das System ohnehin zählt: kein Ton, kein Neustart, keine Bremse, also nichts,
was beim Hören stört.

| Feld | Werte |
|---|---|
| `messungen`, `wiedergabe` | Anzahl der Messungen (alle 10 s); ob in dieser Zeit etwas lief (nur ja/nein) |
| `ram_gesamt_mb`, `ram_frei_min_mb`, `ram_frei_mittel_mb` | Arbeitsspeicher |
| `swap_gesamt_mb`, `ausgelagert_max_mb`, `zram` | ausgelagerter Speicher; gepackt im Speicher statt auf der SD-Karte |
| `cpu_mittel`, `cpu_max`, `last100_max`, `temp_max_c` | Prozessor in % aller Kerne, Last × 100, °C |
| `zepobox_max_mb`, `spotify_max_mb`, `mpv_max_mb` | Verbrauch der drei eigenen Programme, alle 5 Minuten gemessen; andere Programme werden nicht vermerkt |

Die Auswertung fasst das im Abschnitt „Leistung“ zusammen und schätzt, ob der Speicher eines Zero reicht.

**Abgleich vom 22.12.2026:** Die letzten Display- und WLAN-Probleme ließen sich nur mit der Textdatei von der
SD-Karte (`zepobox-bericht.txt`) klären; in der Diagnose stand davon fast nichts. Diese Zeile schließt die Lücke. Was
sie weiterhin nicht sieht: ob das Bild für das Auge flackert. Dafür gibt es „Problem jetzt melden“ › Display. Und ohne
WLAN kann die Box nichts senden; bis dahin hilft die Textdatei auf der Karte.

## 3. Befunde: Probleme erkennen und Ursachen zuordnen

Ein **Befund** ist ein erkanntes Fehlerbild. Regeln im Programm werten den Flugschreiber aus und schreiben einen
Befund mit vermutlicher **Ursache**, **Sicherheit** (hoch/mittel/unklar), den **letzten Ereignissen davor**
(Verweis), dem **Zustand** und der **Selbstheilung** samt Ergebnis.

### 3.1 Der Fang für alles Unbekannte

Damit **jedes** Problem auffällt, nicht nur die vorhergesehenen, gibt es zwei allgemeine Regeln:

- **`STOPP_UNERWARTET`**: Wiedergabe lief und endet, ohne dass ein bekannter Grund vorliegt (Ende des Inhalts,
  Benutzer, Schlaftimer, Spielzeit, Ausschalten, anderes Gerät). Das ist aus Sicht des Kindes „es hört einfach auf“.
- **`START_OHNE_TON`**: Wiedergabe angefordert, aber nach 10 s läuft nichts (oder läuft ohne Ton).

Findet keine speziellere Regel eine Ursache, bleibt der Befund mit Ursache **`UNKLAR`** stehen. Der Anteil
`UNKLAR` ist die wichtigste Kennzahl: Er zeigt, wo noch Messpunkte fehlen (Abschnitt 7.3).

### 3.2 Spotify (erster Schwerpunkt)

Messpunkte im heutigen Code (`src/soloist.rs`): `supervise` (Laden, Start, Neustart mit Wartezeit), `run_once`
(Prozess, WebSocket-Adresse, Verbindung, Ende), `Session::on_message` (`auth_state`, `playback_state`,
`device_changed`, `error`), `on_tick` (Weiterhören).

**Lücke heute:** `status.code()` ist `None`, wenn Soloist durch ein Signal beendet wurde (z. B. vom Kernel wegen
Speichermangel). Im Protokoll steht dann nur „Code None“. Die Diagnose speichert zusätzlich das Signal
(`ExitStatusExt::signal`) und vergleicht den `oom_kill`-Zähler der cgroup vorher/nachher.

| Befund | Erkennung | Mögliche Ursachen (automatisch geprüft) | Selbstheilung |
|---|---|---|---|
| `SPOTIFY_STARTET_NICHT` | Soloist endet, bevor die WebSocket-Adresse da ist, oder 20 s keine Adresse | Exit-Code 10 → abgelaufen · Meldungs-Muster „Schlüssel“ → Schlüssel · kein Internet · Datei fehlt/kaputt | neu laden (abgelaufen/kaputt), sonst Neustart mit Wartezeit |
| `SPOTIFY_ABSTURZ` | Soloist endet, während die Box läuft (nicht beim Ausschalten: `APP_ENDE` davor oder Signal 15; ebenso `MPV_ABSTURZ`) | Signal 9 + `oom_kill` gestiegen → **Speicher** · Signal 11 → Absturz in Soloist · Exit-Code ≠ 0 + Muster | Neustart; bei Speicher: Cover-Cache leeren, Befund „Speicher“ |
| `SPOTIFY_WS_ABBRUCH` | WebSocket weg, Prozess lebt | Last/Speicher hoch · Soloist hängt (keine Antwort auf Ping) | neu verbinden (gibt es), nach 3 Fehlschlägen Soloist neu starten |
| `SPOTIFY_NICHT_ANGEMELDET` | `auth_state logged_in=false` oder Meldung „authentic…“ | Kopplung verloren · Schlüssel widerrufen | Eltern-Hinweis „neu koppeln“ |
| `SPOTIFY_BEFEHL_OHNE_ANTWORT` | `play` gesendet, nach 10 s kein `playback_state`/`track_changed` | Netz (DNS/Internet-Test) · Soloist hängt | Befehl einmal wiederholen, dann Soloist neu starten |
| `SPOTIFY_POSITION_STEHT` | Status „spielt“, Position bewegt sich > 10 s nicht | Netz schwach/weg · Puffer | 30 s abwarten, dann `play` erneut ab aktueller Stelle |
| `SPOTIFY_SPIELT_STUMM` | Status „spielt“, Position läuft, aber PipeWire-Knoten fehlt oder kein Signal | falscher Ausgang · Bluetooth getrennt · PipeWire neu gestartet | Ausgang neu setzen, sonst Soloist neu starten |
| `SPOTIFY_ANDERES_GERAET` | `device_changed is_active=false` | jemand hat Spotify auf ein anderes Gerät geholt (kein Fehler, aber wichtig zur Abgrenzung) | keine |
| `SPOTIFY_WEITERHOEREN_HING` | `on_tick` gibt auf | Titel nicht gefunden · Soloist langsam | ab aktueller Stelle spielen (gibt es) |
| `SPOTIFY_ERNEUERN_FEHLER` | Laden des neuen Builds misslingt | Netz · Platz · Prüfung | später erneut, Eltern-Hinweis bei Ablauf |

Jede Selbstheilung wird als Ereignis `HEILUNG` mit Ergebnis (`geholfen` ja/nein, Dauer) gespeichert. So sieht man,
welche Maßnahmen wirken, und kann unwirksame ersetzen.

### 3.3 Weitere Bereiche

Seit Format 2 dazu: `ANZEIGE_FEHLER` (der Kernel meldet Fehler am Display), `WLAN_VERBINDEN_FEHLER`,
`DIENST_GESTOERT` (derselbe Dienst versagt dreimal in 30 Minuten, obwohl das Internet geht), `ANSAGE_STUMM`,
`SEITE_FEHLER`, `UPDATE_FEHLER`.

Seit Format 8: `KERN_HAENGT` (nur gemeldet, die Box greift nicht ein). `UI_HAENGT` kommt bei langem Stillstand schon nach
10 s und nicht erst, wenn das Display wieder lebt. Ging die Box im Stillstand aus, gilt nicht „Strom weg“ als Ursache.

Seit Format 11: `KIND_KOMMT_NICHT_WEITER`, wenn ein Kind am Display dreimal in 60 Minuten aus demselben Grund eine Absage
bekam. Tippen innerhalb von 10 s zählt als ein Versuch; Spielzeit, Grenzen der Eltern und „nicht für Kinder“ zählen nie,
ebenso nichts gefunden, Tippen beim Laden und Ausschalten während eines Updates.
Die Auswertung beginnt mit „Was ging für die Kinder nicht?“: was, warum, wie oft, wie lange, das Häufigste zuerst.
Seit Format 12 steht dort auch, was hastig (weniger als 1,5 s nach dem Tipp davor) oder wild (mehr als 10 Tipps in 10 s)
auf die Startseite geholt wurde.

**Startseite von selbst geändert** (seit Format 12): Die Box merkt sich in `startseite-stand.json`, was in Bibliothek und
Abos steht. Die Datei enthält nur Prüfsummen und bleibt auf der Box. Verglichen wird beim Start, nach jedem Schreiben und
nach jedem Neuladen; geschrieben nur, wenn sich etwas geändert hat. Wer schreibt, meldet sich vorher als Auslöser an; hat
sich ohne ihn etwas geändert, heißt der Auslöser „unbekannt“. „Unbekannt“, „Sicherungskopie“ und „entfernt und ohne Tippen
zurück“ stehen als Befund ganz oben in der Auswertung. „War schon einmal da“ weiß die Box nur, seit sie mitschreibt.

Dazu `SPOTIFY_HAENGT` (Soloist antwortet nicht oder ein Titel steht; die Box startet ihn neu und spielt weiter) und die
Ereignisse `wlanwaechter` (neu verbunden, geholfen ja/nein) und `systemupdate` (geklappt ja/nein).

Nach demselben Muster, später: Podcasts/ARD/Radio (mpv: Start, Puffern, Abbruch, HTTP-Klasse), Bluetooth (Trennung,
Lautstärke gekappt), WLAN (Abbrüche, Signal), Oberfläche (hängt, Startzeit), Updates, Home Assistant.

**Startzeit (seit Format 19):** `StartZeiten` nennt auch, wann Soloist gestartet und geladen war. Dazu einmal je
Hochfahren `ERSTES_LIED` (seit dem Einschalten, seit dem letzten Antippen, Art der Quelle, nie der Titel; ohne Antippen
fehlt `nach_tipp`) und `VOR_DEM_PROGRAMM` (Kernel und Dienste laut `systemctl show`, nur Zahlen).

**Anfragen an Spotify (seit Format 19):** `SPOTIFY_TAG` nennt einmal je Tag Art, Anlass und Anzahl der Anfragen vom
vorigen Tag, ohne Datum.

## 4. Die Diagnose-Datei

- Format **JSON Lines** (eine Zeile je Eintrag), eine Datei je Tag, `diagnose/tag-0.jsonl` (heute) bis
  `tag-6.jsonl`; danach gelöscht. Höchstens 2 MB insgesamt, sonst werden die ältesten Ereignisse verworfen (Befunde
  bleiben).
- Zeilenarten: `kopf` (einmal je Programmstart), `ereignis`, `zustand` (nur bei Änderung), `befund`, `leistung`
  (jede Viertelstunde), `zaehler` (Tagessummen; seit Format 11 auch: Versuche, einen Kopfhörer von selbst zu verbinden, und
  Bilder, die sich nicht laden ließen; nur Anzahlen).
- Kein Datum: Die Datei heißt „Tag 0, −1, …“, die Zeit ist „ms seit Programmstart“.
- Format mit Versionsnummer (`v`), beschrieben als JSON-Schema im Repository (`docs/diagnose-schema.json`).

Beispiel (erfundene Werte): Spotify hört auf, Ursache Speicher.

```json
{"art":"kopf","v":1,"lauf":4,"version":"c392d72","board":"pi3","display":"ws-43","mupihat":true,"soloist_alter_tage":12}
{"art":"ereignis","lauf":4,"t":5120,"e":"SOLOIST_START"}
{"art":"ereignis","lauf":4,"t":6890,"e":"SOLOIST_WS_ADRESSE","ms":1770}
{"art":"ereignis","lauf":4,"t":7010,"e":"SOLOIST_ANMELDUNG","angemeldet":true}
{"art":"ereignis","lauf":4,"t":912400,"e":"KACHEL_GETIPPT","quelle":"spotify_album"}
{"art":"ereignis","lauf":4,"t":913950,"e":"WIEDERGABE_LAEUFT","ms":1550}
{"art":"zustand","lauf":4,"t":2410000,"system":{"temp_c":60,"ram_frei_mb":50,"unterspannung":false},"netz":{"signal":"mittel","dns_ok":true}}
{"art":"ereignis","lauf":4,"t":2433120,"e":"SOLOIST_WS_GETRENNT","wie":"ende"}
{"art":"ereignis","lauf":4,"t":2433180,"e":"SOLOIST_ENDE","code":null,"signal":9,"laufzeit_s":2428}
{"art":"ereignis","lauf":4,"t":2433190,"e":"OOM_KILL","prozess":"soloist"}
{"art":"befund","lauf":4,"t":2433200,"b":"SPOTIFY_ABSTURZ","ursache":"SPEICHER","sicher":"hoch","vorher_ab_t":2410000,"heilung":"SOLOIST_NEUSTART"}
{"art":"ereignis","lauf":4,"t":2441900,"e":"HEILUNG","fuer":"SPOTIFY_ABSTURZ","geholfen":true,"ms":8700}
```

## 5. Meldungen von Soloist und mpv (Muster mit Wortliste)

Soloist und mpv geben freien Text aus (`stderr`, WebSocket-`error`). Darin steckt oft die eigentliche Ursache, aber
auch Gerätename, Adressen, Titel. Lösung, auf der Box:

1. **Bekannte Meldungen** werden über Muster einer **Muster-Nummer** zugeordnet (`SOLOIST_MELDUNG muster=17`
   = „Schlüssel ungültig“). Die Muster stehen im Code.
2. **Unbekannte Meldungen** werden zu einem **Abdruck** gemacht: Jedes Wort, das **nicht** in einer festen,
   geprüften Liste technischer Wörter steht (`error`, `failed`, `timeout`, `websocket`, `pipewire`, `session`,
   `token`, `expired`, …, ca. 300 Wörter), wird durch `‹›` ersetzt, Zahlen durch `#`, Adressen und Pfade ganz
   entfernt. Beispiel:
   `error audio: pipewire stream error: no target node ‹›` – der Name des Geräts ist weg, die Ursache bleibt lesbar.
3. Ein Abdruck wird nur gespeichert, wenn er höchstens 20 Wörter hat; gleiche Abdrücke werden gezählt.

So bleibt die Wortliste die einzige Quelle für Text in der Datei, und neue Fehlerarten fallen trotzdem auf.
Erscheint ein neuer Abdruck öfter, wird daraus beim nächsten Update ein Muster mit eigener Nummer.

## 6. Auswertung und Automatisierung

### 6.1 Auswerte-Werkzeug (am PC)

Ein kleines Programm im Repository (`zepobox --diagnose-auswerten <ordner>` oder eigenes Werkzeug unter `tools/`)
liest eine oder mehrere Diagnose-Dateien und schreibt einen Bericht:

- **Befunde nach Häufigkeit**, je Version und Board,
- **typische Abläufe** vor jedem Befund (welche Ereignisse kamen in den 60 s davor, wie oft),
- **Zusammenhänge**: Befund vs. WLAN-Signal, Unterspannung, freier Speicher, Temperatur, Alter des Soloist-Builds,
- **Selbstheilung**: Erfolgsquote je Maßnahme,
- **Lücken**: Anteil `UNKLAR`, neue Abdrücke von Soloist/mpv,
- **Vergleich vorher/nachher** nach einem Update: Zu jeder Version stehen Datum und Abstand zum aktuellen Stand (aus Git
  am PC). Was in neueren Versionen nicht mehr vorkam, steht extra unter „Vielleicht schon behoben“.

**Jeden Tag von selbst:** `tools/diagnose-abholen.ps1 -Automatisch` holt neue Berichte ab, wertet sie ohne Nachfrage aus
und schreibt den Bericht nach `dev-data/diagnose-berichte/` (nicht im Repository). Vorher einmal `-Einrichten`: Der
FTP-Zugang und das Passwort des privaten Schlüssels werden dabei nur für dieses Windows-Konto verschlüsselt (DPAPI)
gespeichert. Ausgewertete Berichte liegen danach 90 Tage in `$HOME\.zepobox-diagnose\archiv`.

### 6.2 Ablauf bei einem Problem

```
 Box hakt ─► Eltern-App „Zustand“ zeigt Befund ─► Diagnose-Datei herunterladen
     ▲                                                        │
     │                                                        ▼
 Update mit Fix ◄── Testfall + Fix im Code ◄── Auswertung (Werkzeug, gern mit KI)
```

1. Statt Protokolle zu kopieren, wird **die Diagnose-Datei** weitergegeben. Sie kann ohne Bedenken zur Auswertung
   an eine KI gehen, weil nichts Persönliches darin steht.
2. Aus dem Ablauf vor einem Befund wird ein **Testfall**: Das Werkzeug schneidet die Ereignisse aus, und der
   Ersatz-Abspieler (`src/sim.rs`) bzw. die `Session`-Tests in `src/soloist.rs` spielen sie mit erfundenen Titeln
   nach. Der Test schlägt fehl, bis der Fix da ist, und schützt danach vor Rückfällen.
3. Nach dem Update zeigt die Auswertung, ob der Befund seltener wird und ob die Selbstheilung greift.

### 6.3 Neue Regeln ohne Protokoll

Wenn `UNKLAR` häufig auftritt: Das Werkzeug zeigt die Ereignisse davor. Fehlt dort die entscheidende Information,
kommt ein neuer Messpunkt oder eine neue Regel dazu. Die Diagnose wird so Schritt für Schritt vollständiger.

## 7. Einführung: Abgleich mit den Protokollen

Damit die Diagnose die Protokolle wirklich ersetzt, gibt es eine **Abgleich-Phase** auf den eigenen Boxen:

1. Flugschreiber, Zustand und Spotify-Regeln bauen (Abschnitte 2–3.2).
2. Wie bisher: Wenn Spotify hakt, wird das Protokoll lokal ausgewertet. **Zusätzlich** wird geprüft: Hat die
   Diagnose-Datei denselben Befund mit derselben Ursache gefunden?
3. Wenn nein → Lücke. Messpunkt oder Regel ergänzen, Testfall schreiben.
4. **Ziel:** Jedes Problem aus dem Protokoll steht auch in der Diagnose-Datei, und der Anteil `UNKLAR` liegt unter
   10 %. Danach werden Protokolle nur noch im Ausnahmefall lokal angesehen.

Gleichzeitig wird das Protokoll selbst sparsamer: Soloist-Ausgaben im Wortlaut nur noch auf Stufe `debug`, nicht
mehr bei `info`.

## 8. Wohin die Datei geht

| Weg | Wer sieht es | Wann |
|---|---|---|
| **Eltern-App „Zustand“** | Eltern, im Heimnetz | sofort: Ampel je Baustein, Befunde der letzten 7 Tage im Klartext mit **einem Satz und einem Knopf, der hilft** („Die Box bekommt zu wenig Strom. Bitte ein Netzteil mit mind. 2,5 A verwenden.“), Selbsttest, Knopf „Diagnose-Datei herunterladen“ |
| **Home Assistant** | du, im Heimnetz | Sensoren über `/api/ha/v1`: `zustand`, `befunde_heute`, letzter Befund + Ursache, Temperatur, Unterspannung. Neues Recht `diagnose:lesen`. So siehst du alle eigenen Boxen auf einen Blick und kannst Benachrichtigungen bauen. |
| **Datei weitergeben** | wem die Eltern sie schicken | Eltern laden sie herunter und schicken sie selbst. Die Box sendet nichts. |
| **Problem jetzt melden** | nur du | Knopf in der Eltern-App (Zustand & Fehlerberichte), wenn gerade etwas hakt: Die Eltern wählen, wo es hakt (Spotify, Hörspiele/Podcasts/ARD, Radio, Display, Ton, Bluetooth, WLAN, Sonstiges – Auswahl, kein Freitext). Die Box vermerkt `PROBLEM_GEMELDET {bereich}` und sendet die Datei von gestern und heute **einmal sofort**, verschlüsselt, auch wenn das automatische Senden aus ist; die Einstellung bleibt unverändert. Nichts wird vorgemerkt oder wiederholt; höchstens alle 2 Minuten. Die Auswertung zeigt solche Meldungen mit den 5 Minuten davor. |
| **Automatisch senden** | nur du | Vorgabe **an**; bei der Einrichtung fragt die Eltern-App einmal („Ja, senden“ / „Nein“), bereits eingerichtete Boxen zeigen dafür einen Hinweis auf der Startseite, bis die Eltern gewählt haben. Jederzeit abschaltbar unter Einstellungen › Problem melden; Ausschalten löscht noch nicht gesendete Berichte sofort. Einmal am Tag die Datei des Vortags, **verschlüsselt**, an deinen **eigenen Webspace** (Abschnitt 8.1). Zieladresse fest im Programm, nur HTTPS, kein Rückkanal, keine Kennung, keine Zugangsdaten auf der Box. |

Die Eltern-App erklärt, was gesendet wird und was nie („Was wird gesendet?“), und bietet die Datei genau so zum
Herunterladen an, wie sie gesendet würde.

### 8.1 Empfang auf dem eigenen Webspace

Grundidee: Der Webspace ist ein **Briefkasten mit Einwurfschlitz**. Jeder kann einwerfen, niemand kann über das
Internet herausnehmen, und die Briefe sind so verschlüsselt, dass nur du sie öffnen kannst.

```
 Box                                   Webspace                                 dein PC
 ┌──────────────────────┐  HTTPS POST  ┌─────────────────────────────┐         ┌────────────────────────┐
 │ Bericht (JSON)       │ ───────────► │ empfang.php                 │ ◄─FTPS─ │ abholen, danach löschen│
 │ verschlüsseln mit    │              │ prüft Größe + Format,       │         │ entschlüsseln mit dem  │
 │ ÖFFENTLICHEM Schlüssel│             │ speichert außerhalb des     │         │ PRIVATEN Schlüssel     │
 │ (steht im Programm)  │              │ Web-Ordners, Antwort: 204   │         │ (nur hier, mit Passwort)│
 └──────────────────────┘              └─────────────────────────────┘         └────────────────────────┘
   kein Passwort, kein Konto             kein Lesezugriff übers Web,             Auswerte-Werkzeug
                                         keine Passwörter im Skript
```

**Keine Zugangsdaten auf der Box.** Die Box kennt nur die Adresse `https://…/empfang.php` und den öffentlichen
Schlüssel. Kein FTP-, Datenbank- oder Konto-Passwort, kein Token. Das Programm ist ohnehin öffentlich (Quellcode auf
GitHub); Reverse Engineering findet darin nichts, was nicht schon im Quellcode steht. Das Empfangsskript braucht
ebenfalls kein Passwort (es schreibt nur Dateien, keine Datenbank). Die Zugangsdaten deines Kontos bleiben nur bei
dir und im Panel deines Anbieters und kommen nie ins Repository.

**Niemand kann fremde Berichte lesen** – drei Schichten, jede für sich ausreichend:

1. **Verschlüsselt mit deinem öffentlichen Schlüssel** (Format [age](https://age-encryption.org), hybrid
   post-quanten-sicher ML-KEM-768 + X25519, ChaCha20-Poly1305; in Rust die Bibliothek `age`, `age::pq`). Mit dem öffentlichen Schlüssel kann man nur verschlüsseln, nicht
   entschlüsseln. Der private Schlüssel liegt **nur auf deinem PC**, nie auf dem Webspace. Selbst wer den Webspace
   übernimmt (Fehlkonfiguration, Einbruch beim Anbieter), bekommt nur Datensalat.
2. **Speicherort außerhalb des Web-Ordners** (z. B. `~/zepobox-eingang/` neben `~/public_html/`). Dateien dort
   lassen sich über den Webserver gar nicht abrufen. Geht das beim Anbieter nicht: Ordner mit „alles verbieten“
   (`.htaccess` `Require all denied`) **und** vorher prüfen, dass der Server sie beachtet (Abruf muss 403 liefern).
3. **Kein Lese-Weg im Skript:** `empfang.php` nimmt nur `POST` an, antwortet immer mit leerem `204`, listet nichts,
   gibt nichts zurück. Dateinamen sind zufällig (`random_bytes`), nicht erratbar. Abholen geht nur über **FTPS mit
   einem eigenen Zugang, der nur den Eingang sieht**.

**Was das Skript prüft** (gegen Müll und Missbrauch, denn einwerfen kann jeder):

- nur `POST`, Größe höchstens 256 KB (die Box kürzt vorher auf 240 KB), Inhalt muss mit der age-Kennung beginnen,
- Gesamtgröße des Eingangs höchstens z. B. 200 MB, darüber werden neue Berichte abgewiesen,
- Begrenzung pro Absender: höchstens 5 Berichte am Tag. Dazu wird die IP nur als Hash mit täglich neuem Zufallswert
  in `eingang/.grenzen/` gehalten und beim ersten Einwurf des nächsten Tages gelöscht, nie in die Berichte geschrieben,
- Berichte älter als 90 Tage löscht das Skript selbst (bei jedem Einwurf).

Gefälschte Berichte lassen sich nicht ganz verhindern: Ein Geheimnis, das in jeder Box steckt, wäre nicht geheim, und
eine Kennung pro Box wollen wir nicht. Das Auswerte-Werkzeug prüft deshalb nach dem Entschlüsseln das Schema und
verwirft alles, was nicht passt; Auswertungen zählen Gruppen erst ab mehreren Berichten.

**Schlüssel:**

- Einmal am PC erzeugen: `zepobox --diagnose-schluessel DATEI`. Das Werkzeug fragt zweimal nach einer Passphrase
  (mind. 12 Zeichen), speichert den privaten Schlüssel damit verschlüsselt (age/scrypt) und gibt den öffentlichen
  Schlüssel (`age1pq1…`) aus. Der kommt in `src/diagnose/senden.rs` (`SCHLUESSEL`), die Adresse von `empfang.php`
  in `ZIEL`. Sind beide leer, sendet die Box nichts, und die Eltern-App sagt das.
- Eine Sicherung des privaten Schlüssels offline ablegen (USB-Stick).
- Geht der private Schlüssel verloren, sind alte Berichte nicht mehr lesbar – das ist hinnehmbar. Neuer Schlüssel
  = neue Programmversion.
- Der private Schlüssel kommt nie ins Repository, nie auf den Webspace, nie auf eine Box.

**Vorher beim Anbieter prüfen** (im Kunden-Panel, nicht in der Box):

- PHP verfügbar, HTTPS mit gültigem Zertifikat (z. B. Let's Encrypt) für die Adresse,
- Ordner außerhalb des Web-Ordners möglich,
- Zugriffsprotokolle: abschaltbar oder IP-Adressen gekürzt/nach wenigen Tagen gelöscht. Die Berichte selbst sind
  verschlüsselt und ohne Kennung; im Zugriffsprotokoll stünde höchstens „eine IP hat um x Uhr etwas eingeworfen“.
  Das gehört trotzdem in den Datenschutzhinweis, wenn es sich nicht abschalten lässt.

Die Box folgt keinen Weiterleitungen, prüft das Zertifikat und sendet nur an diese eine, fest eingebaute Adresse.

### 8.2 Umsetzung bei all-inkl (geprüft: PHP ja, HTTPS ja)

**Eigene Subdomain nur für den Empfang**, z. B. `diagnose.<deine-domain>`. Im KAS bekommt jede (Sub-)Domain ein
eigenes Zielverzeichnis im Konto. Damit liegt der Eingang automatisch außerhalb des Web-Ordners:

```
 /zepobox-diagnose/
 ├── web/          ← Zielverzeichnis der Subdomain: nur empfang.php (+ index.html leer)
 └── eingang/      ← verschlüsselte Berichte; vom Web aus nicht erreichbar
```

- Die Subdomain ist von der übrigen Webseite getrennt (eigene Protokoll-Einstellung, eigenes Verzeichnis, kein
  Einfluss auf die Hauptseite).
- **Vorab testen** (ein Test-Skript, danach löschen): Darf PHP nach `../eingang/` schreiben (`open_basedir`)?
  Liefert `https://diagnose…/../eingang/` bzw. jeder direkte Aufruf eine Fehlermeldung? Falls PHP nicht außerhalb
  schreiben darf: Eingang als Unterordner von `web/` mit `.htaccess` `Require all denied` und Test, dass der Abruf
  403 liefert.
- **Zugriffsprotokoll:** Im KAS gibt es laut Berichten eine Einstellung für die Logfiles (keine Logs / IP als
  `0.0.0.0` / IP gekürzt). Für die Subdomain „keine Logs“ oder `0.0.0.0` wählen. Beim Support nachfragen, ob
  darüber hinaus Rohdaten mit voller IP eine Zeit lang aufbewahrt werden; die Antwort kommt in den
  Datenschutzhinweis.
- **Abholen mit eigenem, eingeschränktem Zugang:** Im KAS einen zusätzlichen FTP-Benutzer anlegen, der **nur** den
  Ordner `eingang/` sieht (verschlüsselte Verbindung, FTPS/SFTP je nach Tarif). Das Abhol-Werkzeug am PC nutzt
  diesen Zugang, nie die Hauptzugangsdaten des Kontos. Das Passwort steht nur in der Anmeldeverwaltung deines PCs,
  nicht im Repository.
- Die Dateien liegen im Repository unter `server/` (`web/empfang.php`, `web/pruefen.php`, `web/.htaccess`,
  `eingang/.htaccess`), enthalten keine Zugangsdaten und werden von Hand per FTP hochgeladen. Schritt für Schritt:
  `server/README.md`.
- Abholen und Auswerten am PC: `tools/diagnose-abholen.ps1` (FTPS über `curl.exe`, Zugang verschlüsselt für das
  Windows-Konto gespeichert, Berichte nach dem Abholen auf dem Webspace gelöscht), danach
  `zepobox --diagnose-auswerten ORDNER --schluessel DATEI --ausgabe bericht.md`.

### 8.3 Senden auf der Box

- `src/diagnose/senden.rs`: Am Tageswechsel wird die Datei des Vortags als Bericht vorgemerkt
  (`diagnose/ausgang/`), höchstens 240 KB (gekürzt wird zuerst der Ablauf, Kopf/Befunde/Zähler bleiben).
  War die Box da aus, geschieht das beim nächsten Einschalten.
- Erster Versuch 10–40 Minuten nach dem Start (zufällig, damit nicht alle Boxen gleichzeitig senden), dann alle
  15 Minuten. Vor jedem Versuch wird die Einstellung neu gelesen; ist sie aus, wird gelöscht statt gesendet.
- Unverschlüsselt verlässt nichts die Box. Kein Folgen von Weiterleitungen, Zeitlimit 30 s, User-Agent ohne
  Version, keine Cookies, keine Kennung. Nicht zustellbare Berichte werden nach 7 Tagen
  gelöscht; gesendet wird der älteste zuerst.

## 9. Absicherung im Code

1. **Eigenes Modul `diagnose`** ohne Zugriff auf Medienliste, Verlauf, Spielzeit, Spotify-Inhalte. Andere Teile
   rufen nur `diagnose::ereignis(Ereignis::SoloistEnde { code, signal, laufzeit_s })` auf.
2. **Keine Text-Felder:** Alle Ereignisse und Befunde sind `enum`s mit Zahlen/`bool`/`enum`-Feldern. Einzige
   Ausnahme: der Abdruck (Abschnitt 5). Ein Test prüft jede erzeugte Zeile gegen das Schema; beim Abdruck prüft er,
   dass jedes Wort aus der Wortliste stammt.
3. **Schutztest mit Lockvögeln:** Ein Test spielt einen Ablauf mit erfundenen auffälligen Namen (Gerätename,
   Titel, WLAN-Name, Feed-Adresse) durch und prüft, dass keiner davon in der Diagnose-Datei auftaucht.
4. **Wortliste und Ereignis-Liste** ändern sich nur mit Eintrag in dieser Datei.
5. Die Diagnose-Dateien sind **nicht im Backup** und werden beim Zurücksetzen der Box gelöscht.
6. Das Schreiben ist sparsam (gepuffert, höchstens einmal pro Minute auf die SD-Karte, Befunde sofort).

## 10. Reihenfolge

| Schritt | Inhalt | Aufwand |
|---|---|---|
| 1 | Modul `diagnose`: Flugschreiber, Zustand, Datei, Schema, Schutztests | mittel |
| 2 | Spotify-Messpunkte in `src/soloist.rs` (inkl. Signal + `oom_kill`), Spotify-Regeln, `STOPP_UNERWARTET`/`START_OHNE_TON` | mittel |
| 3 | Muster und Abdruck für Soloist-Meldungen | klein |
| 4 | Eltern-App „Zustand“ + Herunterladen; HA-Sensoren | mittel |
| 5 | Auswerte-Werkzeug + Testfall-Erzeugung | mittel |
| 6 | Abgleich-Phase auf den eigenen Boxen (Abschnitt 7) | laufend |
| 7 | Selbstheilung je Befund, Erfolg messen | je Befund klein |
| 8 | Weitere Bereiche (mpv, Bluetooth, WLAN, Oberfläche) | je klein |
| 9 | Automatisches Senden + eigener Server | umgesetzt; wartet auf Adresse und Schlüssel |

## 11. Offene Fragen

- Soll das Protokoll auf der Box flüchtig werden (`journald` nur im RAM, schont die SD-Karte), sobald die
  Diagnose-Datei es ersetzt?
- Reichen 7 Tage auf der Box, oder lieber 14?
