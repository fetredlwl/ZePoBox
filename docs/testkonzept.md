# Testkonzept ZePoBox

**Status: aktueller Stand** (25.12.2026)

Ziel: Jede Änderung wird automatisch so weit geprüft, dass nichts unbemerkt kaputtgeht –
weder am Display noch in der Eltern-App, weder bei der Sicherheit noch beim Datenschutz. Was sich nur auf
einer echten Box prüfen lässt, prüft ein Mensch: kurz bei jeder Version, gründlich nach Änderungen am jeweiligen Teil
(Ebene 7).

## Grundsätze

1. **Automatisch vor Hand.** Was ein Programm prüfen kann, prüft es bei jedem Push (GitHub Actions). Schlägt eine
   Prüfung fehl, entsteht keine neue Version „dev“ und kein SD-Karten-Abbild.
2. **Nur erfundene Daten.** Tests benutzen `fixtures/media.json` (erfundene Einträge), erfundene Schlüssel
   (`0123456789abcdef…`) und Konten („Familie Beispiel“). Nie echte Zugangsdaten, nie echte Dokumente.
   Der Simulationsmodus sendet nie Fehlerberichte (auch nicht „Problem jetzt melden“).
3. **Jede Schnittstelle hat einen Schutztest.** Neue Adressen der Eltern-App: ohne Anmeldung 401, ohne
   CSRF-Token 403, schlechte Eingaben 400, Geheimnisse kommen nie zurück und nie ins Backup.
4. **Neue Seiten prüfen sich selbst mit.** Der Browser-Test liest die Seitenliste aus `web/app.js`; eine neue
   Seite wird ohne Änderung am Test geöffnet und auf Fehler geprüft.
5. **Ein Fehler wird zuerst ein Test.** Wird ein Fehler gefunden (auf der Box, im Diagnose-Bericht), kommt zuerst
   ein Test dazu, der ihn zeigt, dann die Korrektur.
6. **Gegenprobe.** Ein Test für einen Fehler muss scheitern, wenn man die Korrektur zurücknimmt. Erst dann ist
   sicher, dass er den Fehler wirklich bemerkt (siehe „Behobene Fehler und ihre Tests“).

## Ebenen

| Ebene | Was | Wo | Wann |
|---|---|---|---|
| 1 Statisch | Clippy mit `-D warnings`, `node --check` für die Skripte der Eltern-App und den Browser-Test, `bash -n` für alle Shell-Skripte | GitHub Actions, am PC | jeder Push |
| 2 Einheiten | `cargo test`: Regeln, Grenzen, Umwandlungen (siehe unten) | GitHub Actions (aarch64), am PC | jeder Push |
| 3 Schnittstellen | `cargo test`: die ganze Eltern-App von außen (axum ohne Netz), Home Assistant über echtes TLS | GitHub Actions, am PC | jeder Push |
| 4 Display | `zepobox --screenshots`: alle Seiten in 800×480 und 1024×600 als Bilder (als Artefakt nur, wenn der Lauf fehlschlägt) | GitHub Actions | jeder Push |
| 5 Eltern-App im Browser | `tests/e2e/eltern.mjs` (Playwright, Chromium) gegen eine Box ohne Display | GitHub Actions | jeder Push |
| 6 Paket und Abbild | Paket bauen; SD-Karten-Abbild (Raspberry Pi OS Lite + ZePoBox) | GitHub Actions (nur `main`) | Paket: jeder Push auf `main`; Abbild: nach Änderungen in `packaging/`, montags, von Hand |
| 7 Echte Box | 7a Kurzprobe, 7b Prüfung des geänderten Teils | echte Box (Pi 3B+, Waveshare 4,3″, MuPiHAT) | 7a: jede Version, gleich nach dem Update; 7b: nur nach Änderung an diesem Teil |

### Ebene 2: Einheiten (Auswahl, was abgedeckt ist)

| Bereich | Tests prüfen |
|---|---|
| Medienliste, Import | Kategorien, Künstler-Gruppen, Übernahme einer MuPiBox-`data.json` (doppelt, kaputt, fremde Arten) |
| Spielzeit | Tageslimit, Ruhezeiten auch über Mitternacht, Nachlauf, Bonus, Ruhe sofort, Zähler über Neustart |
| Suche | Apple/radio-browser/ARD/Spotify-Antworten, Kinderfilter, Vorschläge, kaputte Antworten |
| Spotify-Konto | nur Heimnetz-Adressen im Rücksprung, `state` gilt einmal und 15 Minuten, Adresse einfügen |
| Smart-Sync | Rubrik aus dem Namen, Alben/Podcasts aus Playlists, Künstler-Abo von–bis, Löschen der Eltern bleibt gelöscht, unvollständiger Abgleich löscht nichts, Höchstzahl |
| Display-Einstellungen | Helligkeit, abends dunkler (auch über Mitternacht), Grenzen, nie alle Rubriken ausgeblendet |
| Netz | eingebautes WLAN nur aus, solange ein USB-Stick steckt |
| HTTPS | Zertifikat der Box gilt nur im Heimnetz, eigenes Zertifikat (passt, passt nicht, abgelaufen), echte TLS-Verbindung |
| Sprache | lange Texte teilen, gemerkte Ansagen ohne Internet, Platz begrenzt, Fehlerseiten sind keine Ansage |
| Diagnose | Format jeder Zeile, keine Namen/Inhalte, Verschlüsselung, Auswertung |
| Konfiguration | Teil-Dateien behalten Vorgaben, eigener Datenordner nimmt die Spotify-Dateien mit, Anzeige-Schalter nur erlaubte Schlüssel |
| Cover | große Bilder werden klein gerechnet, eigene Cover nur mit gültigem Namen; Bilder überstehen einen Neustart, sichtbare zuerst, die ältesten gehen zuerst; Bedienung mit 300 Einträgen, während ständig Bilder ankommen (jeder Tipp zählt, auch „Zurück“); beim Zurückblättern kommt kein Bild neu aus dem Netz |
| Künstler-Kachel | öffnet die Alben statt loszuspielen, Titel wählen, Weiterhören je Album (auch nach Neustart), Auswahl der Eltern, gemerkte Liste wird mit einer Anfrage aufgefrischt |
| Suche am Display | Song und Album sind zu unterscheiden, eine Single mit einem Titel bleibt vor und nach der Freigabe ein Song und steht nur einmal da, Wünsche brauchen eine Freigabe, Vorrat, Playlists und Songs, Sortieren, ausgeschaltet heißt aus |
| Speicher | Soloist landet Stück für Stück auf der Karte, mpv startet ohne seine Skripte und notfalls mit ihnen; die Einstellung der glibc wirkt nur auf der Box und zeigt sich in der Diagnose |
| Eigene Playlists sortieren | Finger zieht ein Lied (auch am Rand), Spotify bekommt dieselbe Stelle, das laufende Lied spielt zu Ende und danach gilt die neue Reihenfolge, misslungen heißt zurück, Hinweis bei Podcasts, Alben, fremden Playlists und Zufall |
| Einfache Ansicht | aus: jedes Bild wie vorher, an und wieder aus: ebenso; ein Finger tippt jede Seite ab und misst die Knöpfe (mindestens 88 × 80, 12 Abstand); dreimal tippen startet einmal; langes Drücken tut nichts; Vorlesen nur wie eingestellt; Suche und Sortieren ruhen, alle Einstellungen bleiben |
| Ansagen | Musik leiser/angehalten/unverändert, mehrere Ansagen nacheinander, nichts startet gegen den Willen des Kindes |
| Podcasts | neue Folgen, Stelle merken mit Frist, Hörstand, Auswahl und Reihenfolge |
| Bluetooth | verbindet von selbst, aber nicht nach Trennen von Hand |

### Ebene 3: Schnittstellen der Eltern-App

Jeder Test startet eine eigene Box im Speicher (eigener Ordner, Simulationsmodus) und spricht sie über HTTP an.

- **Anmeldung:** Seite ohne Anmeldung gesperrt; Einmal-Link und 6-stelliger Code gelten einmal; falsche Codes
  bremsen; Abmelden beendet die Sitzung; Cookie `HttpOnly; SameSite=Strict`.
- **Änderungen:** nur mit CSRF-Token; unbekannte Befehle 400; zu große Anfragen 413; fremder Host 421.
- **Medienliste:** schlechte Links (`file://`, Steuerzeichen, fremde Herkunft) abgewiesen; Speichern auf altem
  Stand 409 (damit der Spotify-Abgleich nichts überschreibt).
- **Geheimnisse:** Soloist-Schlüssel, Client Secret, dauerhafter Spotify-Zugang kommen nie in eine Antwort und nie
  ins Backup; Dateien 0600.
- **Spotify:** Verbinden nur mit Zugangsdaten und Heimnetz-Adresse; Abbruch, fehlender Code, fremder `state`
  abgewiesen; neue Client ID trennt das Konto; Smart-Sync-Einstellungen begrenzt; Künstler-Abos geprüft.
- **Spielzeit, Verlauf, Einstellungen, Themes, Backup/Einspielen, Home Assistant:** je eigene Tests.
- **Umzug MuPiBox ↔ ZePoBox:** Backup hin und zurück ergibt dieselben Einträge und Einstellungen, Unbekanntes bleibt
  erhalten; fremde Pfade im ZIP werden nicht gelesen; ohne Anmeldung kein Backup; der Spotify-Zugang der Box bleibt ihrer.
- **Spotify-Anmeldung, Konflikte, WLAN:** Erinnerung 14 und 3 Tage vorher, Konflikt übergeben, verstecktes Netz, neu starten.
- **Sprachausgabe, eigene Cover, Geräteliste, „Anmeldung verlangen“, Zurücksetzen:** leere Texte und fremde
  Pfade abgewiesen, ohne „Verstanden“ bleibt die Anmeldung an, wieder an heißt: Gäste sind sofort draußen.
- **Gäste** („Anmeldung verlangen“ aus): Jede ändernde Adresse ist als „darf ein Gast“ oder „nur angemeldet“
  eingeordnet, sonst schlägt der Test fehl. Abgelehnt heißt auch: Keine Datei hat sich geändert.
- **Karte voll oder defekt:** Nicht Gespeichertes meldet keinen Erfolg. Beschädigte Dateien ersetzt ihre Kopie, gültige
  nie; der Spotify-Abgleich löscht dadurch keine Einträge; „Zurücksetzen“ löscht auch die Kopien.

### Ebene 5: Eltern-App im Browser

`tests/e2e/eltern.mjs` startet nichts selbst, sondern prüft eine laufende Box (`zepobox --ohne-display`):

1. ohne Anmeldung nur die Anmeldeseite;
2. Anmelden mit dem Einmal-Link, neue Box landet in der Einrichtung;
3. **jede Seite** aus `PAGES` öffnen: zeigt Inhalt, keine Fehlermeldung, kein JavaScript-Fehler, keine Antwort 5xx;
4. Abläufe: Eintrag umbenennen und zurück (Speichern mit Stand), Helligkeit speichern, +15 min, Durchsage,
   Spotify-Einrichtung sichtbar, **Hinzufügen über Spotify** mit erfundenen Antworten (Suche einrichten, Album, Playlist im Ordner,
   Künstler öffnen, filtern, abonnieren, Bereich ändern, Abo beenden, „Nur in der Suche“), Wünsche freigeben/ablehnen/widerrufen, Ansicht, Displaytexte, Sprachausgabe, Verschlüsselung (unpassendes Zertifikat, Adresse für Links),
   eigenes Cover, Auswahl der Folgen, Suche in den Einstellungen, Geräteliste, „Startet mit“, Startbilder (Auswahl, Foto),
   Spotify neu starten, Hinweis auf eine neue Version, Lampe im Schalter, verstecktes WLAN,
   Handbuch (auch ohne Anmeldung), Backup für die MuPiBox laden und wieder einspielen;
5. Schutz: ohne CSRF 403, zu groß abgewiesen, ohne Anmeldung 401, fremder Host 421;
6. Abmelden, danach gilt die Sitzung nicht mehr.

`tests/e2e/befunde.mjs` prüft gegen eine zweite, frische Box die behobenen Fehler der Eltern-App (Lautstärkeregler,
Minutenfeld, zwei Handys, „Zurück“, Hell/Dunkel, Link kopieren, Update-Seite, 320 px). `tests/e2e/lauf.sh` startet
sie nacheinander, dazu `tests/e2e/usability.mjs` (Punkte aus dem Usability-Report); `NUR=befunde.mjs` nur eines.

### Kommt wirklich Ton heraus? (Linux)

`bash tests/ton.sh ./target/debug/zepobox` startet die Box ohne Display mit echtem PipeWire, WirePlumber und mpv, der
WirePlumber-Einrichtung aus `packaging/install.sh` und einem Ersatz für Soloist (`tests/ton/ersatz.py`). Der Ausgang ist stumm und
wird aufgenommen: Podcast, Ansage und jedes Lied haben einen eigenen Ton. Die Tonanlage des Rechners bleibt unberührt.

- **Nacheinander und Abbruch:** nach dem stummen Vorspulen, einem abgebrochenen Vorspulen, einem Absturz des Spotify-Players und
  einem verlorenen „lauter“ ist wieder jeder Abspieler zu hören.
- **Anfang einer Liste:** Es ist still, bis Soloist sagt, ob er mischt. Sagt er es nie, reißt die Verbindung ab, übernimmt das Handy
  oder ist der Strom weg, kommt der Ton trotzdem wieder.
- **Strom weg** mitten im Vorspulen: nach dem Neustart ist alles zu hören.
- **Schon stumme Box:** erst die Gegenprobe (sie ist stumm), nach dem Update ist alles zu hören.
- **Selbst geheilt:** Steht ein Abspieler auf 0, dreht ihn die Box beim nächsten Anlass auf (Beginn, Weiter nach Pause, Sprung,
  Titelwechsel, Ansage, neuer Ausgang) und schreibt es in die Diagnose. Sie sieht nicht im Takt nach: Eine 0 mitten im Lied fällt
  erst beim nächsten Anlass auf. Ein Auslöser dafür ist auf der Box nicht bekannt, der Test stellt sie von Hand.
- **Leiser Start und Hörschutz:** Der Ausgang ist nach dem Neustart nicht lauter als vorher, und nie lauter als das Maximum.
- **Messprobe:** Ein stumm geschalteter Ausgang muss still sein. Fehlt `monitor.channel-volumes = true`, hört der Test ihn trotzdem.

Gegenprobe vom 29.12.2026 mit dem Stand vor der Reparatur: Alle Szenen sind rot, nur „leise“ ist grün. Nicht neben einem großen Bau
laufen lassen: Auf einem ausgelasteten Rechner stockt mpv, und die Messung ist gestört.

Der Ersatz verhält sich so, wie wir Soloist kennen. Wie der echte die Lautstärke eines neuen Liedes stellt, zeigt nur die Box.

### Digitale Testbox (GitHub, bei jedem Bau)

`tests/testbox/testbox.sh` startet auf einem ARM-Rechner von GitHub ein ganzes Debian Trixie mit eigenem systemd und
spielt das frisch gebaute Paket wie auf einer Box ein: erfundene Familie, stummer Ausgang, eigenes Testradio.
**Ist sie rot, wird nichts veröffentlicht, in keinem Kanal** (`tests/veroeffentlichen.py` bewacht das). Neue Prüfungen laufen erst für sich
und kommen nach fünf grünen Durchgängen dazu. Aktualisiert wird von der Version, die auf den Boxen läuft: Sie steht
in `tests/testbox/version-der-boxen.txt` und wird nach jedem Update der Boxen nachgezogen.

- **Installieren und Radio:** Der Ton wird am Ausgang gemessen (440 Hz), Pause und Stopp sind still.
- **Drei Minuten Betrieb:** kein Neustart, keine unbekannte Warnung im Protokoll.
- **Radio reißt ab, Sender tot, Folge eines Podcasts:** verbindet neu, meldet den Fehler, die Folge behält ihre Stelle.
- **Langsamer Start** (gebremster Prozessor): Radio, angetippt bevor mpv bereit ist, spielt trotzdem.
- **mpv nach Bedarf** (`testbox.sh abspieler`): Nach dem Einschalten läuft keins. Podcast, Weiterhören und Radio, jeweils als Erstes
  angetippt, haben Ton. Nach zehn Minuten Ruhe endet es, vorher nicht, die Diagnose meldet keinen Absturz, und danach spielt es wieder.
- **Update über die Eltern-App,** danach Neustart: Alle Daten sind gleich. Kaputtes Update: Die vorige Version kommt zurück.
- **Erstes Update nach der Installation:** startet die Box nicht neu und lässt die Boot-Einstellungen in Ruhe. Sonst prüfte niemand die
  neue Version, und eine kaputte bliebe drauf.
- **Update während einer Spotify-Sperre:** Sie gilt danach weiter, bis zur selben Sekunde, auch nach einem Neustart.
- **Leiser Start** (`leiser_start`): Nach Installation, Update, Neustart und kaputtem Update läuft WirePlumber, kennt die leise
  Vorgabe für neue Ausgänge, und der Ausgang steht nach höchstens sechs Sekunden auf dem eingestellten Wert, weder lauter noch
  auf 0. Der vorige Start steht mit seinen Werten im Protokoll. `erster_ton` tippt gleich nach dem Einschalten das Radio an und
  misst in Stücken von 50 ms (`verlauf.py`): Der Ton kommt, und kein Stück ist lauter als eingestellt.
- **Startseite:** Nach Update, Neustart, kaputtem Update und Rückweg meldet die Diagnose keine Änderung „von selbst“. Die Auswertung
  versteht jede Zeile, und die vorige Version scheitert nicht an den neuen.
- **Zurück zur vorigen Version,** im Browser auf der Update-Seite angetippt: Alle Daten sind gleich, danach geht es wieder vor.
  Auch was sich die neue Version von Spotify merkt (Pausen, Anfragen, Vorrat der Suche, angefangene Playlist; erfunden), stört die alte nicht.
- **Programme des Systems:** Ein Update lässt sie, wie sie sind, und gelingt ohne Paketquellen. Fehlt etwas Nötiges, bleibt die vorige.
- **Rückkehr von einem kaputten Update** (`testbox.sh rueckkehr`): auch wenn systemd gerade neu startet oder das kaputte Programm
  sich nicht beenden lässt, läuft die vorige Version, und die Diagnose meldet keinen Absturz, den es nicht gab
- **Schutz der Kinder** nach Update, Rückkehr und Absturz: Lautstärke am Ausgang höchstens bis zur Grenze, Tageslimit und Ruhezeit
  lehnen das Radio ab.
- **Absturz mitten im Spielen:** systemd startet neu, der alte Abspieler ist beendet, die Daten sind da.
- **Eigene Diagnose der Box:** Sie muss die beiden Abstürze und das kaputte Update melden und darf sonst nichts Ernstes
  enthalten. Verschickt wird nichts. Steht der Kern oder die Oberfläche (hier mit unsichtbarem Fenster)
  oder ist die Lautstärke am Ausgang nicht zu lesen, ist sie rot. Einen Stillstand im Treiber des Displays kann sie nicht zeigen.
- **Arbeitsspeicher** (`testbox.sh speicher`): Pss von ZePoBox und mpv in Ruhe und nach einem festen Ablauf, bisherige und neue
  Version im selben Lauf, mit denselben Daten. Ab 5 MB mehr (vorläufig) eine Warnung, nie rot. Taugt nur zum Vergleichen: Spotify-Player,
  Grafik am Display und das Betriebssystem der Box fehlen, die Bibliothek ist erfunden (153 Einträge mit Bildern).
- **Gegenproben:** Ein kaputtes Paket und ein Dienst ohne `Restart=` müssen auffallen.

Ungeprüft bleiben dort Soloist (kein Spotify-Schlüssel, auch nicht als Geheimnis), Display, WLAN und Bluetooth.

### Ebene 7: Auf der echten Box

Was nur ein Mensch merkt: ob wirklich Ton aus dem Lautsprecher kommt und ob das Display etwas zeigt. „Spielt“ in der
Eltern-App oder in der Diagnose beweist beides nicht.

**7a Kurzprobe: jede Version**, gleich nach dem Update, etwa 10 Minuten. Sperrt gerade die Ruhezeit, vorher in der
Eltern-App 15 Minuten freigeben.

| Nr. | Tun | Muss passieren |
|---|---|---|
| 1 | Box einschalten | die Startseite kommt, die Bilder sind da |
| 2 | Hörspiel antippen | Ton in etwa 10 Sekunden |
| 3 | Pause, dann weiter | geht an derselben Stelle weiter |
| 4 | lauter, leiser | sofort zu hören |
| 5 | Spotify-Album, zweimal „Weiter“, dann einen Titel aus der Liste | der richtige Titel spielt |
| 6 | Radio antippen | Ton in etwa 15 Sekunden |
| 7 | Kopfhörer an, dann aus | der Ton wechselt hin und zurück |
| 8 | ausschalten, einschalten, „Weiterhören“ | die richtige Stelle; in der Eltern-App stimmt die Spielzeit |

**7b Nur nach Änderung an diesem Teil:** Wer etwas ändert, prüft die Zeile dazu, nicht die ganze Liste. Betrifft eine
Änderung mehrere Teile, gelten alle ihre Zeilen.

| Nr. | Teil | Prüfen |
|---|---|---|
| | **Display und Bedienung** | |
| A1 | Start | Startbild mit dem Namen der Box (jedes Mal ein anderes, kaum schwarz), Startseite in unter 30 s, kein `UiHaengt` im Bericht |
| A2 | Display | kein Flackern bei 100 %, Helligkeit 40 % und zurück, abends dunkler zur eingestellten Stunde, Display aus/an durch Berühren |
| A3 | Bedienung | Reiter, Bühne wischen, Albumliste, Player (Pause, Titel, spulen, lauter/leiser bis zum Maximum), Weiterhören nach Neustart |
| A4 | Bilder | großen Podcast öffnen und sofort „Zurück“ tippen, wischen, während Bilder laden; Box neu starten: die Bilder sind gleich da |
| A5 | Künstler-Kachel | Link eines Künstlers einfügen, auf der Box öffnen, Album wählen, in der Titelliste einen Titel antippen |
| | **Ton** | |
| B1 | Ton | Lautsprecher, Bluetooth-Kopfhörer koppeln, Hörschutz mit Kopfhörer |
| B2 | Kopfhörer | Akkustand im Player und auf der Startseite, eigenes Maximum |
| B3 | Sprachausgabe | Probe anhören, dieselbe Ansage ohne Internet noch einmal, Durchsage bei laufender Musik (leiser bzw. Pause und weiter), Restzeit-Ansage |
| | **Inhalte** | |
| C1 | Spotify | Schlüssel einfügen → grün, Album spielen, Suche einrichten, Konto verbinden (Rücksprung zur Box über https, einmal mit Warnung), Smart-Sync mit einer Playlist „ZePoBox Test“, Künstler-Abo mit von–bis |
| C2 | Hinzufügen | Bibliothek › Hinzufügen › Auf Spotify suchen: ein Album, eine Playlist in einem Ordner, einen Künstler abonnieren; alles erscheint am Display |
| C3 | Podcasts, ARD, Radio | je ein Eintrag spielt, Folgenliste, Fortschritt |
| C4 | Reinhören | Podcast und ARD-Sendung suchen, „Folgen ansehen und reinhören“: spielt am Handy (auch über https), Box bleibt still |
| C5 | Folgen ohne WLAN | drei Folgen speichern, WLAN am Router aus: sie spielen, andere werden nicht gezeigt |
| C6 | Eigene Cover | Foto vom Handy hochladen, erscheint am Display |
| | **Eltern-App** | |
| D1 | Spielzeit | Limit 1 Minute → Sperrbildschirm, +15 min hebt auf, Ruhezeit |
| D2 | Eltern-App | QR-Code, 6-stelliger Code, Durchsage, Backup herunterladen und einspielen |
| D3 | Verschlüsselung | Zertifikat auf dem Handy installieren, Seite über https ohne Warnung, Umleitung an und wieder aus |
| D4 | Home Assistant | koppeln, steuern, Ansage, Kamera zeigt nie Codes |
| D5 | Diagnose | Zustand-Seite grün, „Problem jetzt melden“ kommt an (nur auf der echten Box) |
| | **System** | |
| E1 | WLAN | Netz wählen mit Passwort, WPS-Taste, eingebautes WLAN aus mit USB-Stick, Adresse auf dem Display |
| E2 | Update | Update in der Eltern-App (Wartungsbild bleibt bis zum Neustart stehen), Betriebssystem aktualisieren (`sudo systemctl start zepobox-system-update.service`, nur auf einer eigenen Test-Karte, es gibt keinen Weg zurück), danach läuft die neue Version, Box startet bei geänderten Boot-Einstellungen selbst neu |
| E3 | Update-Kanäle | Von Entwicklung zu einem benannten Stand und zurück; zu einer stabilen Version; danach kommt der Hinweis nur für den gewählten Kanal. Karte „nur stabil“: Seite zeigt nur Stabil |
| E4 | Selbsthilfe | Router kurz aus: WLAN kommt von selbst wieder; „Spotify neu starten“ während ein Album läuft |
| E5 | Strom | Tschüss-Bild; Ausschalten am MupiHAT-Taster, automatisch aus ohne Wiedergabe |
| E6 | Lampe im Taster | blinkt beim Hochfahren, leuchtet bei hellem Display, wird mit ihm dunkler, blinkt beim Ausschalten dreimal; Anschluss ändern und neu starten |
| E7 | Umzug | Backup der Einstellungen einer MuPiBox einspielen; das „Backup für die MuPiBox“ auf einer MuPiBox wiederherstellen |

**Protokoll:** eine Zeile je Prüfung, die neueste oben. Es ist der Nachweis „auf echter Box geprüft“: Steht eine Nummer hier
nicht, gilt der Teil in dieser Version als nicht geprüft. In „Nicht bestanden“ kommt nur die Nummer mit einem Stichwort,
nie Namen, Titel, WLAN oder Adressen.

| Datum | Version | Bestanden | Nicht bestanden | Nicht geprüft |
|---|---|---|---|---|
| *Beispiel: 01.02.2027* | *v1.2* | *1–6, 8, A2* | *–* | *7 (kein Kopfhörer da)* |

Einträge aus der Zeit vor dieser Liste gibt es nicht. Wird Nummer 1, 2 oder 6 nicht bestanden, geht die Version nicht auf
weitere Boxen, bis der Fehler behoben ist.

### Ebene 8: Die Box testet sich selbst (Poweruser-Modus)

Auf der Box des Entwicklers, mit echtem Display, Ton, WLAN und Spotify: 42 Tests je Runde, Ergebnisse in der Diagnose.
Siehe [poweruser-konzept.md](poweruser-konzept.md). Bei jedem Build läuft dazu `tests/poweruser.sh` (Umschalten, exakt
zurück, Stromausfall an jeder Stelle). `tests/e2e/runde.sh` (eine Runde mit Ersatz-Abspielern) läuft vor jedem Release am
PC, nicht bei GitHub (Entscheidung 23.12.2026). Für normale Änderungen reichen clippy, `cargo test` und der Browser-Test
des betroffenen Bereichs; alles zusammen vor einem Release.

### Neue Funktion: Wer merkt, dass ein Test fehlt?

`node tests/uebersicht.mjs` läuft bei jedem Bau und lässt ihn scheitern, wenn

1. eine fertige Funktion in [funktionsliste.md](funktionsliste.md) keinen Test nennt (oder einen, den es nicht gibt),
2. eine Zeile unter „Erledigt“ in [fehlt-gegenueber-mupibox.md](fehlt-gegenueber-mupibox.md) ab dem 23.12.2026 keinen nennt,
3. eine Adresse der Box (`.route`) oder ein Befehl des Displays (`Command`) in keinem Test vorkommt. Bekannte Lücken stehen
   mit Namen im Skript; die Liste darf nur kürzer werden,
4. ein Test des Selbsttests in keiner Zeile der Funktionsliste steht.

Das Update erscheint erst, wenn alle Prüfungen bei GitHub bestanden sind, auch die des Testpakets. Ob ein
Test das Richtige prüft, entscheidet weiter ein Mensch: Darum wird aus jedem Fehler, den jemand findet, ein Test.

## Am PC ausführen

```powershell
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --screenshots screenshots
```

Browser-Test (braucht Node.js; Playwright wird nur im Ordner `tests/e2e` installiert):

```powershell
cd tests/e2e; npm install --no-save playwright@1.66.1; cd ../..
cargo build
$env:BROWSER = "msedge"; bash tests/e2e/lauf.sh ./target/debug/zepobox.exe
```

## Behobene Fehler und ihre Tests

Fehlerbericht und Nachtest vom 23.12.2026 (BUG-01 bis BUG-39). Jeder dieser Tests scheitert, wenn man die Korrektur
zurücknimmt (Gegenprobe vom 23.12.2026). Alle laufen bei jedem Build.

| Fehler | Test |
|---|---|
| 01, 02 Ausschalten (Taster, Schlaftimer, Update) | `src/app/befund.rs` b01_*, b02_*; nach einem Absturz des Kerns: `src/app/taster.rs` taster_* |
| 03 Abriss gilt als gehört | `src/mpv.rs` abriss_verbindet_neu_an_der_stelle, abriss_oder_echtes_ende |
| 04 Folgen nach Datum | befund.rs b10_feed_alte_zuerst, b10_langer_feed_behaelt_die_neueste |
| 05, 06 Bonus, Ausblenden | befund.rs b05_*, b06_* |
| 07 leeres Minutenfeld | befunde.mjs |
| 08 Löschen-Nachfrage | `src/shots.rs` b19_nachfrage_trifft_das_gemeinte_netz |
| 09 mpv-Absturz | mpv.rs absturz_wird_gemeldet, befund.rs b09_* |
| 10 Abspielen vom Handy | befund.rs b13_abspielen_vom_handy_fuer_podcast |
| 11 Zufall | titel_antippen_bei_zufall_bleibt_gemischt |
| 12, 35 Lautstärkeregler | befunde.mjs (3 Prüfungen) |
| 13 +15 min ohne Limit | befund.rs b13_bonus_ohne_tageslimit_abgelehnt, befunde.mjs |
| 14 „Läuft auf der Box“ | befund.rs b14_*, befunde.mjs |
| 15 zwei Handys | `src/web.rs` zwei_handys_ueberschreiben_sich_nicht, einstellungen_werden_eingearbeitet, befunde.mjs |
| 16 späte Antwort der Suche | befund.rs b11_zurueck_waehrend_eine_aktion_laeuft |
| 17 alter Hörstand | befund.rs b03_zurueck_merkt_die_stelle |
| 18 Radio-Lied | befund.rs b21_radio_zeigt_was_laeuft |
| 19 ARD-Links | Einheitentest ard_show_from |
| 20 Hell/Dunkel | befunde.mjs |
| 21 Update-Seite | befunde.mjs |
| 22, 23 Bluetooth/WLAN-Meldungen | befund.rs b22_*, b23_* |
| 24 „Verbinden“ verdeckt | shots.rs b24_verbinden_liegt_ueber_der_tastatur |
| 26 „Zurück“ | befunde.mjs (2 Prüfungen) |
| 27 Link kopieren | befunde.mjs |
| 28 leerer Podcast | befund.rs b28_* |
| 29 Passwort-Gründe | Einheitentest password_problem |
| 30 halbes Backup | web.rs backup_ganz_oder_gar_nicht, backup_ohne_spielzeit_bleibt_ganz_weg |
| 31 WLAN-Name im Protokoll | befund.rs b31_* (Wache über den ganzen Quelltext) |
| 32 Uhrzeit „+1:+2“ | Einheitentest hhmm, befunde.mjs |
| 33 fast fertige Folge | befund.rs b33_* |
| 34 seitlich schieben | befunde.mjs (alle Seiten, 390 und 320 px) |
| 36 Pause beim Neuverbinden | mpv.rs pause_waehrend_des_neuverbindens_bleibt |
| 37 Radio gibt auf | mpv.rs radio_ueber_den_tag_mehrmals_abgerissen, kaputter_sender_gibt_nach_drei_versuchen_auf |
| 38 Browser-Test | ist selbst ein Test (eltern.mjs) |
| 39 Ausschalten nach Update | befund.rs b39_nachgeholtes_ausschalten_wartet_auf_die_pruefung |

Querformat (844×390, alle Seiten) und großer Zoom (260 px, wie ein Handy mit 150 %) prüft befunde.mjs. Reine
Textvergrößerung des Handys (nur die Schrift, nicht die Seite) ist damit nicht abgedeckt, ein Vorleseprogramm auch nicht.

Nicht automatisch: **BUG-25** (Start wartet eventuell auf das WLAN) lässt sich nur auf der echten Box prüfen.

## Usability-Report und seine Tests

Umgesetzt am 23.12.2026 (Entscheidung im Usability-Report). Jeder Test scheitert, wenn man die Änderung
zurücknimmt (Gegenprobe vom 23.12.2026).

| Punkt | Test |
|---|---|
| U-01 Kopfhörer auf der Bluetooth-Seite verbinden | `src/app/usability.rs` u01_*, `src/shots.rs` u01_bluetooth_zeile_verbindet |
| U-02 Warnung vor dem Löschen des verbundenen WLANs | shots.rs u02_warnung_beim_verbundenen_wlan, `tests/e2e/usability.mjs` |
| U-03 Zurück in der Einrichtung | usability.rs u03_*, shots.rs u03_einrichtung_hat_einen_zurueck_pfeil |
| U-09, U-11, U-16, U-17, U-24, F-01, F-02 | `tests/e2e/usability.mjs`; Abgleich in `eltern.mjs`; playtime.rs ruhe_bis_sieben_uhr_frueh |
| U-18, U-20, U-23 Display | Bildvergleich; ui.rs tastatur_hat_umlaute_und_eszett |
| U-04 Einheitliche Wörter | usability.rs u04_einheitliche_woerter (Wache über Display und Eltern-App) |
| U-07 Hinweis mit Bild und Satz | usability.rs u07_*, `src/web.rs` u07_satz_zum_hinweis_im_backup, usability.mjs |
| U-08 „Hören mit“: Tipp öffnet immer das Fenster | usability.rs u08_*, shots.rs u08_hoeren_mit_auswahl |
| U-12 Tageslimit wieder freigeben | usability.mjs (2 Prüfungen) |
| U-13 „Weiterhören“ an der Stelle | usability.rs u13_*, usability.mjs |
| U-14 Anderes WLAN, WPS am Handy | web.rs u14_wps_vom_handy, usability.mjs (2 Prüfungen) |
| U-15 WLAN-Passwort | `src/net.rs` connect_errors, usability.mjs (2 Prüfungen) |
| E-01 bis E-18 Eltern-App (Report vom 24.12.2026) | `tests/e2e/usability.mjs`, je Punkt mindestens eine Prüfung; Wege und Namen: usability.rs e05_*, u04_* |

## Was die Automatik nicht kann (bewusst)

- **Echte Spotify-Konten** (Soloist, Web API mit Anmeldung): dafür bräuchte GitHub echte Zugangsdaten. Die Antworten
  von Spotify werden mit erfundenen Beispielen geprüft; den echten Weg prüft Ebene 7 (Kurzprobe 5, dazu C1).
- **Neustart nach einem Absturz:** Geprüft ist, dass das Programm mit Fehlercode endet und danach alle Daten da sind.
  Dass systemd es wirklich neu startet, zeigt erst ein echtes Gerät.
- **Hardware** (Touch, Hintergrundbeleuchtung, MupiHAT, WLAN-Stick, Bluetooth): nur auf der Box.
- **Aussehen im Detail:** Die Display-Bilder werden gebaut, aber nicht Pixel für Pixel verglichen; sie dienen dem
  Vergleich mit dem Handbuch des Forks von Hand.

## GitHub Actions: Kosten und Grenzen

Das Repository ist öffentlich: Die Standard-Rechner von GitHub (auch `ubuntu-24.04-arm`) sind dafür kostenlos und
ohne Minutenbegrenzung. Grenzen, auf die geachtet wird:

- **Speicher für Artefakte: 500 MB** (frei). Darum entstehen Artefakte nur, wenn sie gebraucht werden
  (Bilder nach einem Fehler, Paket für das Abbild), und nur für 1–2 Tage. Die Boxen laden nie von dort: Paket und
  Abbild liegen in der Vorabversion „dev“ (Dateien bis 2 GiB, Gesamtgröße und Download unbegrenzt).
- **Updates ohne Lücke:** Das neue Paket wird erst vollständig hochgeladen und dann ausgetauscht; vorher müssen alle
  Prüfungen bestanden sein. Das Abbild (700 MB) wird nur nach Änderungen in `packaging/`, montags und von Hand gebaut.
- **Laufzeit:** höchstens 6 Stunden je Job; ein Lauf braucht etwa 15–25 Minuten.
- **Gleichzeitig:** Ein laufender Bau wird nie abgebrochen, der nächste wartet, bis er fertig ist. Änderungen nur an
  Texten (`docs/`, `*.md`) bauen nicht.
