# Funktionsliste: ZePoBox gegenüber dem MuPiBox-Fork

Stand: 23.12.2026. Grundlage: Handbuch des Forks (Inhaltsverzeichnis), die Seiten der Eltern-App (`schema.json`),
die Display-Seiten (`frontend-box`), die Display-Prüfung (`tools/display-check`, Regeln R1–R18) und die
Home-Assistant-Schnittstelle (`ha/ha-api.ts`). Maßstab: **wie bei der MuPiBox**; anders nur, wenn es einfacher,
leichter zu bedienen oder stabiler ist.

Was noch fehlt, steht gesammelt in [fehlt-gegenueber-mupibox.md](fehlt-gegenueber-mupibox.md).

Zeichen: ✅ fertig · 🧩 aufwendig, eigene Stufe (noch offen) · ➖ entfällt (Entscheidung 20.12.2026)

Geprüft am PC: Display-Bilder (`zepobox --screenshots`) neben den Bildern aus dem Handbuch des Forks, Eltern-Seite im Browser
(Ersatz-Abspieler, erfundene Beispiele). Auf der Box selbst noch nicht geprüft: siehe [sd-karte.md](sd-karte.md).

## Display

| Funktion (Fork) | ZePoBox | Bemerkung |
|---|---|---|
| Startseite: Reiter Hörspiele/Musik/Sonstiges, Bühne, Name vorlesen, Leiste | ✅ | Bilder wie Handbuch |
| „Weiterhören“ (Verlauf-Knopf) | ✅ | |
| Albumliste eines Künstlers, Folgen eines Podcasts mit Fortschritt | ✅ | auch für einen ganzen Spotify-Künstler als eine Kachel: seine Alben von A bis Z, gemerkt auf der Karte, höchstens alle 6 Stunden aufgefrischt (braucht die Spotify-Suche; ohne sie spielt die Kachel gleich los) |
| Cover | ✅ | bis zu 2000 auf der SD-Karte wie im Fork, bleiben über Neustart und Update; Laden, Verkleinern und Auspacken laufen neben der Bedienung, zuerst die sichtbaren |
| Player: Cover, Zeit, leiser/Pause/lauter, Titel zurück/vor, spulen | ✅ | spulen ±30 s |
| Zufall-Knopf im Player, Zurück im Player (weiterspielen oder beenden) | ✅ | wie im Fork |
| Podcast-Folgen auf der Box speichern | ✅ | die neuesten von selbst oder einzelne; ohne Netz zeigt der Ordner nur sie. Nur Podcasts und ARD-Folgen, die das Speichern erlauben |
| Titelliste („3 / 8“) | ✅ | Namen aus Soloists Warteschlange, auf der Box zu prüfen |
| „Läuft gerade“ mit Stopp | ✅ | |
| Einstellungen (lange auf WLAN drücken): Netzwerk, Bluetooth, Neustart/Ausschalten, Eltern-WebApp | ✅ | Kacheln pixelgleich zum Handbuch-Bild |
| WLAN: Netze in Reichweite, verbinden mit Passwort (Bildschirmtastatur), gespeicherte löschen, Adresse der Box | ✅ | über NetworkManager (`nmcli`); feste IP/zwei Adapter/LAN entfallen (die neue Box hat nur WLAN) |
| WLAN per WPS-Taste am Router | ✅ | neu: Knopf „WPS“ auf der WLAN-Seite und im Einrichtungsassistenten, 2 Minuten warten; nur Push-Button (keine PIN); geht nicht mit reinem WPA3; auf der Box noch zu prüfen |
| Bluetooth: an/aus, gekoppelte Geräte, suchen, koppeln, entfernen | ✅ | über BlueZ (`bluetoothctl`) |
| „Hören mit“: Lautsprecher oder Kopfhörer | ✅ | Feld im Player wie im Fork, abschaltbar; mit Akkustand, wenn der Kopfhörer ihn meldet; mit Kopfhörer gilt der Hörschutz (Maximum, auf Wunsch ein eigenes) alle 3 s |
| Eltern-WebApp: Adresse und QR-Code am Display | ✅ | QR-Code öffnet die Eltern-Seite mit Einmal-Anmeldung (besser als Abtippen); für Handys ohne QR-Scanner Adresse und 6-stelliger Code (gilt einmal, 3 Minuten, Bremse wie beim Passwort) |
| Popups nur bei echtem Problem (R1), ein Zurück (R4) | ✅ | |
| Name der Box: einmal vergeben, überall genutzt (Spotify, Display bei Update/Neustart/Ausschalten, Eltern-Seite, Home Assistant) | ✅ | wie im Fork; änderbar unter Einstellungen › Über die Box; steht auch in den Startbildern |
| Start- und Wartungsbilder | ✅ | 24 eigene Szenen im Stil der MuPiBox (gezeichnet von `tools/startbilder.py`), ab Werk jedes Mal eine andere; dazu Update, Neustart und Ausschalten; eigenes Foto möglich. Das Bild fürs nächste Hochfahren malt die Box vorher; auf der Box noch zu prüfen |
| „Startet mit“: Reiter nach dem Einschalten | ✅ | wie im Fork |
| Spotify hängt: die Box startet es neu und spielt an derselben Stelle weiter | ✅ | höchstens alle 5 Minuten; auf der Box noch zu prüfen |
| WLAN-Wächter, Betriebssystem aktualisieren | ✅ | wie im Fork; auf der Box noch zu prüfen |
| Einrichtungsassistent einer neuen Box: Willkommen, WLAN, Name, Update, Handy (QR-Code), Fertig | ✅ | neu (gibt es im Fork nicht): keine Installationsdatei, kein SSH; Stand bleibt über Neustarts erhalten |
| Sortieren durch langes Drücken (R18) | ✅ | wie im Fork ein Schalter, ab Werk aus; Ziehen mit dem Finger oder Pfeile links/rechts |
| Spielzeit: Sperrbildschirm, Restzeit-Chip | ✅ | wie im Fork (km-Theme): schlafendes Maskottchen, Sanduhr bzw. „Zzz“, Uhrzeit links oben (mit „Uhrzeit nicht abgeglichen“), WLAN-Zeichen hält zu den Einstellungen; Restzeit oben rechts ab 10 min farbig |
| Suche am Display (Spotify, Podcasts, ARD, Radio, Wünsche, Playlists) | ✅ | wie im Fork: ab Werk aus, die Eltern schalten jeden Teil einzeln ein; Wünsche aus Spotify erst nach Freigabe, „Vorrat“ sofort; eigene Playlists und einzelne Songs |
| Themes | ✅ | 19 Themes: Sonnenhof (ab Werk), die 17 Farb-Themes der MuPiBox im km-Aufbau (Blau, Schokolade, Kino, Signalgelb, Dunkel, Dunkelrot, Tiefblau, Grün, Hell, Mint, Orange, Rosa, Lila, Rot, Vintage, Holz, Weihnachten; ohne Hintergrundbild, mit Leiste oben und Fläche hinter den Player-Knöpfen wie im Fork) und die Weltkugel mit eigenem Hintergrundbild (das Foto im Fork darf nicht weitergegeben werden). Bild-Themes mit Figuren (Dinoland, Weltraum …) und Themes mit geschützten Figuren (Spider-Man, Pikachu …) bewusst nicht |
| Display aus, Ausschalten ohne Wiedergabe, Schlaftimer | ✅ | Schlaftimer wie im Fork aus Eltern-Seite/HA |
| Ansicht: Bühne oder drei gleich große Cover, Scrollleiste, Kopfband, Fläche im Player | ✅ | Band und Fläche nur bei Farb-Themes; „Vollbild per Wischgeste“ und „Namen anzeigen“ gehören im Fork zum Theme „coverflow“, das es hier nicht gibt |
| Eigene Texte (Limit erreicht, Ruhezeit, QR-Code für Eltern) | ✅ | |
| Podcasts: an der letzten Stelle weiter, neue Folgen markieren, Hörstand | ✅ | Fristen wie im Fork |
| Ansagen: Restzeit, Ruhezeit, Ende des Schlaftimers; Musik dabei leiser, angehalten oder unverändert | ✅ | Stimme von Google; jede Ansage wird einmal geholt und bleibt auf der Box |
| Akku-Anzeige | ➖ | neue Box hat keinen Akku |

## Eltern-App (Aussehen wie die MuPiBox-App)

| Seite (Fork) | ZePoBox | Bemerkung |
|---|---|---|
| Einstellungen › Aussehen (Theme wählen) | ✅ | Kacheln mit Vorschau; ein Tipp stellt das Display sofort um |
| Anmeldung mit Passwort | ✅ | einfacher: QR-Code vom Display meldet an (kein Standard-Passwort); Passwort freiwillig für den PC |
| Start (Läuft gerade, Sofort-Aktionen) | ✅ | Pause, Stopp, Titel, Lautstärke, Schlaftimer, Status-Kacheln |
| Hören › Hör-Verlauf | ✅ | wie im Fork: Heute, letzte 7 Tage, meistgehört, Top-Titel; zählt nur echte Wiedergabe, 30 Tage, bleibt auf der Box |
| Bibliothek: Inhalte verwalten (Liste, ändern, löschen, abspielen) | ✅ | wie im Fork: eine Zeile je Künstler, Suche, Filter nach Kategorie und Quelle, Abo-Bereich direkt beim Künstler, „Alle entfernen“ |
| Bibliothek: Link einfügen (Spotify-Album/-Playlist, Podcast-Feed, ARD-Sendung, Radio) | ✅ | erkennt die Art am Link, holt Name und Cover |
| Bibliothek: Podcasts suchen, ARD-Sendungen suchen, Radiosender suchen | ✅ | eigene Seiten unter „Hinzufügen“, mit Vorschlägen für Kinder; Podcasts und ARD in einer Suche; Quellen wie im Fork: Apple-Verzeichnis (DE), ARD-Audiothek-Suche, radio-browser.info nur mit geprüften Sendern, die die Box spielt |
| Bibliothek: Auf Spotify suchen | ✅ | wie im Fork: Alle, Künstler, Alben, Titel, Playlists; ein Künstler öffnet seine Alben (je 10, filtern, sortieren) oder wird ganz abonniert; „Meine Playlists“; Playlist als eigene Kachel oder in einem Ordner; zeigt, was schon da ist; Spotify-Podcasts wie im Fork nur über den Link; eigene „App“ bei Spotify mit Schritt-für-Schritt-Einrichtung und Kopier-Knöpfen |
| Bibliothek: Eintrag bearbeiten | ✅ | Cover suchen (iTunes, Deezer, Spotify) oder eigenes vom Handy, Bild des Künstlers, Reihenfolge, Zufall (Spotify), welche Folgen bzw. Alben das Display zeigt; bei einem ganzen Künstler die Liste seiner Alben |
| Wünsche des Kindes, Vorrat | ✅ | freigeben, ablehnen, widerrufen |
| Spotify: Konto verbinden, Smart-Sync | ✅ | wie im Fork: Playlists mit Präfix (ab Werk „ZePoBox“) landen als Kacheln auf der Box, je Album bzw. Podcast; Rubrik aus dem Namen der Playlist oder `[zepobox:category=…]`; Abstand 5 min–4 h, „Jetzt abgleichen“; von den Eltern gelöschte Einträge kommen nicht wieder (zurückholbar). Rücksprung von Spotify wie im Fork direkt zur Box über https; ohne installiertes Zertifikat warnt der Browser dabei einmal |
| Spotify: Künstler-Abos („Verwaltete Inhalte“) | ✅ | wie im Fork: alle Alben eines Künstlers, wahlweise mit Singles und EPs, Folge von–bis, einzelne Alben ausschließen, neue kommen von selbst; geht ohne verbundenes Konto |
| Spotify einrichten (Assistent, Bauplan 3.1a) | ✅ | Schlüssel einfügen, Soloist startet neu, Seite wird grün, sobald gekoppelt |
| Einrichtung fortsetzen (nach dem QR-Code einer neuen Box) | ✅ | neu: Liste Spotify, Inhalte, Passwort; „Einrichtung abschließen“ schaltet das Display auf die Startseite |
| Bibliothek › Ideen: Inhalte auf die Box bringen | ✅ | neu: Anleitung je Quelle (Spotify, ARD Audiothek, Podcast, Radio) mit Sprung zur passenden Suche; Kacheln einer MuPiBox übernehmen (`data.json` hochladen) |
| Spielzeit: Schlaftimer, Sofort-Aktionen | ✅ | |
| Spielzeit: Tageslimits, Ruhezeiten | ✅ | wie im Fork: Minuten je Wochentag (0 = gesperrt), Tageswechsel-Stunde, Nachlauf (sofort / Titel / Album, höchstens 5 min–3 h; Podcasts dürfen die Folge beenden, Radio stoppt sofort), Ausblenden über 20 s; Zeitfenster mit Bezeichnung, auch über Mitternacht; „Ruhe sofort“, „Sperren aufheben“, „+ Bonus-Zeit“; Zähler übersteht einen Neustart |
| Einstellungen › Lautstärke (Start, Höchst) | ✅ | Hörschutz, eigenes Maximum für Kopfhörer; beim Start fester Wert oder wie zuletzt; Lautstärke angleichen für Podcasts und Radio |
| Einstellungen › Ein- und Ausschalten | ✅ | von selbst aus, Display aus, Haltezeit des Tasters, Lampe im Taster (GPIO, zwei Helligkeiten); die Lampe auf der Box noch zu prüfen |
| Einstellungen › Display & Bedienung | ✅ | Helligkeit (ab Werk 100 %), „Abends dunkler“ (von–bis, eigene Helligkeit), Rubriken am Display ausblenden, Haltezeiten, Anzahl „Weiterhören“, Podcasts, hängenden Titel neu laden; Drehung und Auflösung entfallen (ein Display-Modell) |
| Start: Sofort-Aktionen (+15 min, Ruhe sofort, Durchsage) | ✅ | wie im Fork; Durchsage spricht die Box laut, mit Vorlagen |
| Einstellungen › Bluetooth, WLAN | ✅ | dieselben Funktionen wie am Display; Bluetooth verbindet auf Wunsch von selbst; WLAN: verstecktes Netz, Passwort ändern, neu starten |
| Handbuch | ✅ | eigenes, `web/handbuch.js`; mit Suche, auch ohne Anmeldung |
| Einstellungen › Sprachausgabe | ✅ | Probe, Ansagen mit eigenem Text, Durchsagen, vorgelesene Namen |
| Einstellungen › Suche | ✅ | findet die Seite zu einem Stichwort |
| Einstellungen › Home Assistant (Kopplung) | ✅ | wie im Fork: Schalter, Schlüssel kopieren, „Koppeln erlauben (60 s)“, Gekoppelt-Liste mit „Entfernen“ |
| Einstellungen › Passwort & Anmeldung | ✅ | angemeldete Geräte einzeln oder alle abmelden; „Anmeldung verlangen“ abschaltbar (nach Bestätigung) |
| Einstellungen › Backup (herunterladen, einspielen, zurücksetzen) | ✅ | Medienliste, eigene Cover, Einstellungen, Weiterhören, Spielzeit, Smart-Sync und Künstler-Abos (ohne Passwort, Schlüssel und Spotify-Zugang) |
| Umzug von der MuPiBox und zurück | ✅ | neu: das Backup der einen Box lässt sich in der anderen einspielen (`src/mupibox.rs`); Unbekanntes bleibt für den Rückweg erhalten. Mit erfundenen Daten geprüft, mit einer echten MuPiBox noch nicht |
| Folge vor dem Hinzufügen anhören | ✅ | Podcasts und ARD, spielt am Handy; Verlauf und Spielzeit der Box merken davon nichts |
| Einstellungen › Updates | ✅ | drei Kanäle (Stabil, Entwicklung, Letzter Tag), abschaltbar beim Bau der SD-Karte ([Updates](updates.md)); neben jeder Version ihr Datum; eigener Dienst `zepobox-update` (root); die Box darf nur ihn starten; läuft die neue Version nicht, kommt die vorige von selbst zurück |
| Einstellungen › Neu starten & Ausschalten, Über die Box, Rechtliches | ✅ | Über die Box zeigt auch den Speicherplatz der SD-Karte |
| Einstellungen › Protokolle | ✅ | je Dienst, Suche, Mitlaufen, Herunterladen, ausführlich; „Ton“ zeigt die Meldungen von PipeWire und den Zustand des Ausgangs; Geräte- und IP-Adressen sind geschwärzt |
| Einstellungen › Display live | ✅ | nie, solange Code, QR-Code oder WLAN-Passwort zu sehen sind |
| Einstellungen › Zustand & Fehlerberichte (Diagnose) | ✅ | neu (nicht im Fork): Ampel je Bereich, Befunde der letzten 7 Tage mit Tipp, Diagnose-Datei herunterladen; anonyme, verschlüsselte Fehlerberichte (Vorgabe an, bei der Einrichtung einmal gefragt, abschaltbar); „Problem jetzt melden“ sendet einmal sofort, auch wenn das automatische Senden aus ist. Konzept: `docs/diagnose-konzept.md` |
| Einstellungen › Theme, Ansicht, Displaytexte | ✅ | |
| Einstellungen › Start- und Wartungsbilder | ✅ | 24 Szenen oder eigenes Foto, zufällig oder fest, mit Vorschau; auf der Box noch zu prüfen |
| Einstellungen › Verschlüsselung (HTTPS) | ✅ | wie im Fork: Zertifikat der Box (gilt nur im Heimnetz) mit Anleitung je Gerät, eigenes Zertifikat hochladen, „http auf https umleiten“, Adresse für Links |
| Soundkarte, Drehregler, MuPiHAT, Lüfter, LAN, Freigaben, Chromium, Experten, Sprache | ➖ | gibt es auf der neuen Box nicht oder nicht nötig |
| Telegram, MQTT, WLED, TIDAL, NAS, Upload eigener Dateien | ➖ | entschieden 20.12.2026 |

## Home Assistant (`/api/ha/v1`, Integration „MuPiBox“ über HACS)

Dieselbe Schnittstelle wie im Fork (Vertrag 1.1.1), damit die Integration unverändert passt: HTTPS auf Port 8443,
Bekanntgabe im Heimnetz als `_mupibox._tcp`, Kopplung mit Schlüssel und Code am Display.

| Funktion (Fork) | ZePoBox | Bemerkung |
|---|---|---|
| Kopplung: Schlüssel (SPKI-Fingerabdruck), CA der Box, Code am Display, Rechte wählen | ✅ | Display-Fenster wie im Fork, auf Deutsch; Token nur als Hash gespeichert |
| Zustand: Wiedergabe, Lautstärke, Gerät (WLAN, Adresse, Laufzeit), CPU/Temperatur/RAM/Speicher | ✅ | Cover auch von Podcasts, Radio und eigenen Bildern (`/media/cover/current`) |
| Steuern: Play, Pause, Stopp, Titel vor/zurück, Lautstärke, stumm, Spulen | ✅ | Hörschutz gilt auch für Home Assistant; geht etwas nicht, sagt die Box warum |
| Medien durchsuchen und abspielen (Kategorien › Künstler › Alben) | ✅ | Podcasts und ARD: angefangene Folge, sonst die neueste |
| Hören mit (Lautsprecher/Kopfhörer) | ✅ | |
| Schlaftimer (0–720 min) | ✅ | |
| Nachricht am Display, Ansage | ✅ | nur mit Recht „Nachrichten“; Ansagen nacheinander |
| Neu starten, Ausschalten | ✅ | nur mit Recht „Ausschalten“ |
| Bild vom Display (Kamera) | ✅ | nie, solange Code, Eltern-QR-Code oder WLAN-Passwort zu sehen sind |
| Update verfügbar? | ✅ | installiert wird nur auf der Eltern-Seite |
| Was das Kind sucht, holt und sich wünscht | ✅ | |
| Favoriten, Spielzeit/Profile, Wartung | ➖ | bietet auch der Fork nicht an |

Geprüft am PC: Kopplung über echtes TLS (Rust-Test und Python mit strenger Zertifikatsprüfung wie in Home Assistant),
alle Antworten mit den Prüffunktionen der Integration (`classic_contract`, `media_contract`, `pairing_contract`,
`sleep_timer_contract`). Mit einem echten Home Assistant noch nicht: siehe [sd-karte.md](sd-karte.md).

## Sicherheit (besser als im Fork, wo es einfach geht)

| Punkt | ZePoBox |
|---|---|
| Passwort | gespeichert nur als salziger Hash (Argon2), nie im Klartext, nie im Protokoll |
| Sitzung | zufälliges Token im Cookie `HttpOnly; SameSite=Strict`, läuft ab; jede Änderung braucht zusätzlich ein CSRF-Token |
| Anmelden raten | nach 5 Fehlversuchen Wartezeit, die wächst |
| Eingaben | Größenbegrenzung für Anfragen, Links nur `https`/`http`/`spotify:`, keine Pfade aus Eingaben |
| Systembefehle | nur feste Programme mit getrennten Argumenten (kein Shell-Aufruf), WLAN-Namen und Passwörter als einzelne Argumente |
| Rechte | Programm läuft als eigener Benutzer ohne root; Ausschalten, Neustart, WLAN und das Update über polkit-Regeln nur für genau diese Aktionen; WPS: D-Bus-Regel nur für den WPS-Teil von `wpa_supplicant` |
| Backup für eine MuPiBox | enthält wie dort die Zugangsdaten von Spotify (die Seite sagt es); nur für Angemeldete. Beim Einspielen werden nur bekannte Dateinamen gelesen, mit Grenzen für Anzahl und Größe auch nach dem Auspacken; geschrieben wird nie an einen Ort, den die Datei nennt |
| Gespeicherte Folgen | nur von http(s)-Adressen, mit Grenzen für Größe und freien Platz |
| Soloist-Schlüssel | Datei nur für den Box-Benutzer lesbar (0600), in der App nie wieder angezeigt |
| Erreichbarkeit | Eltern-Seite antwortet nur Geräten aus dem Heimnetz (private Adressen) und nur unter der Adresse der Box (gegen DNS-Rebinding) |
| Browser | strenge Content-Security-Policy (nur eigene Skripte, keine fremden Rahmen), `nosniff`, kein Referrer |
| Dienst | `NoNewPrivileges`, System nur lesbar (`ProtectSystem=strict`), schreiben nur in die eigenen Ordner; Port 80 ohne root |
| Home Assistant | aus, bis die Eltern es einschalten; nur Heimnetz, nur HTTPS (TLS 1.2/1.3, eigene CA der Box); Koppeln nur 60 s nach „Koppeln erlauben“ und mit dem Code vom Display, nach 5 falschen Codes Schluss; Rechte „Nachrichten“ und „Ausschalten“ nur nach „Alles erlauben“ am Display; Token zufällig, gespeichert nur als SHA-256 (0600); unbekannte Rechte werden nicht vergeben |
| Ansagen | der Text geht nur an Google (https), nie ins Protokoll; die fertige Ansage liegt unter einer Prüfsumme als Name im Zwischenspeicher (höchstens 40 MB) |
| Eltern-Seite über https | eigene CA der Box, die nur für Heimnetz-Adressen und `.local` gilt; der Schlüssel verlässt die Box nie; „http auf https umleiten“ auf Wunsch |
| Spielzeit | gesperrt nimmt die Box nichts Neues an – auch nicht über die Eltern-Seite oder Home Assistant (Antwort 409); Pause, Stopp und Lautstärke gehen immer; Regeln werden auf der Box geprüft (Uhrzeiten, Grenzen, Bezeichnung ohne Steuerzeichen, höchstens 80 Zeichen) |
| Spotify-Konto | dauerhafter Zugang nur für die Box lesbar (0600), nie angezeigt, nie im Backup; Verbinden nur mit einmaligem `state` (15 min) und Rücksprung nur zu Heimnetz-Adressen; neue Client ID trennt das Konto |
| Fremde Inhalte | Antworten fremder Server (Feeds, Cover, Suche) nur bis zu einer festen Größe; Bilder mit riesigen Abmessungen werden nicht ausgepackt; Folgen nur mit http(s)-Adresse |
| Gleichzeitiges Speichern | Medienliste mit Stand: Speichern auf altem Stand wird abgewiesen (der Spotify-Abgleich überschreibt nichts) |
| Tests | siehe [testkonzept.md](testkonzept.md): `cargo test` (u. a. die ganze Eltern-Seite von außen), Browser-Test jeder Seite bei jedem Build, RustSec-Prüfung der Bibliotheken |
| Selbsttest (Poweruser-Modus) | nur mit einer Freigabe, die der Entwickler unterschreibt, nur für eine Box und höchstens 30 Tage; das normale Paket enthält das Testprogramm nicht ([poweruser-konzept.md](poweruser-konzept.md)) |
| Bekannt | WLAN-Passwort und Soloist-Schlüssel stehen beim Start von `nmcli`/Soloist kurz in der Prozessliste (nur für Benutzer der Box sichtbar) |

## Noch offen

Alles, was noch fehlt, steht in [fehlt-gegenueber-mupibox.md](fehlt-gegenueber-mupibox.md).

Nicht nötig: „Kontingente trennen“ (Spotify). Die Wiedergabe läuft über Soloist und bleibt bei einer Sperre der Suche
ohnehin unberührt.
