# Funktionsliste: ZePoBox gegenüber dem MuPiBox-Fork

Stand: 21.12.2026. Grundlage: Handbuch des Forks (Inhaltsverzeichnis), die Seiten der Eltern-App (`schema.json`),
die Display-Seiten (`frontend-box`), die Display-Prüfung (`tools/display-check`, Regeln R1–R18) und die
Home-Assistant-Schnittstelle (`ha/ha-api.ts`). Maßstab: **wie bei der MuPiBox**; anders nur, wenn es einfacher,
leichter zu bedienen oder stabiler ist.

Zeichen: ✅ fertig · 🧩 aufwendig, eigene Stufe (noch offen) · ➖ entfällt (Entscheidung 20.12.2026)

Geprüft am PC: Display-Bilder (`zepobox --screenshots`) neben den Bildern aus dem Handbuch des Forks, Eltern-Seite im Browser
(Ersatz-Abspieler, erfundene Beispiele). Auf der Box selbst noch nicht geprüft: siehe [sd-karte.md](sd-karte.md).

## Display

| Funktion (Fork) | ZePoBox | Bemerkung |
|---|---|---|
| Startseite: Reiter Hörspiele/Musik/Sonstiges, Bühne, Name vorlesen, Leiste | ✅ | Bilder wie Handbuch |
| „Weiterhören“ (Verlauf-Knopf) | ✅ | |
| Albumliste eines Künstlers, Folgen eines Podcasts mit Fortschritt | ✅ | |
| Player: Cover, Zeit, leiser/Pause/lauter, Titel zurück/vor, spulen | ✅ | spulen ±30 s |
| Titelliste („3 / 8“) | ✅ | Namen aus Soloists Warteschlange, auf der Box zu prüfen |
| „Läuft gerade“ mit Stopp | ✅ | |
| Einstellungen (lange auf WLAN drücken): Netzwerk, Bluetooth, Neustart/Ausschalten, Eltern-WebApp | ✅ | Kacheln pixelgleich zum Handbuch-Bild |
| WLAN: Netze in Reichweite, verbinden mit Passwort (Bildschirmtastatur), gespeicherte löschen, Adresse der Box | ✅ | über NetworkManager (`nmcli`); feste IP/zwei Adapter/LAN entfallen (die neue Box hat nur WLAN) |
| Bluetooth: an/aus, gekoppelte Geräte, suchen, koppeln, entfernen | ✅ | über BlueZ (`bluetoothctl`) |
| „Hören mit“: Lautsprecher oder Kopfhörer | ✅ | Feld im Player wie im Fork; mit Kopfhörer gilt der Hörschutz (Maximum) alle 3 s |
| Eltern-WebApp: Adresse und QR-Code am Display | ✅ | QR-Code öffnet die Eltern-Seite mit Einmal-Anmeldung (besser als Abtippen) |
| Popups nur bei echtem Problem (R1), ein Zurück (R4) | ✅ | |
| Sortieren durch langes Drücken (R18) | 🧩 | im Fork ein Schalter, ab Werk aus; ZePoBox sortiert wie der Fork ab Werk (A–Z) |
| Spielzeit: Sperrbildschirm, Restzeit-Chip | 🧩 | Stufe 2 (mit Eltern-Seite) |
| Suche am Display (Spotify, Podcasts, ARD, Radio, Wünsche, Playlists) | 🧩 | Stufe 3; Spotify-Suche braucht die Web API mit Anmeldung |
| Themes (67 im Fork) | 🧩 | zuerst Sonnenhof; weitere km-Themes sind nur Farben + Hintergrund → Stufe 3 |
| Display aus, Ausschalten ohne Wiedergabe, Schlaftimer | ✅ | Schlaftimer wie im Fork aus Eltern-Seite/HA |
| Akku-Anzeige | ➖ | neue Box hat keinen Akku |

## Eltern-App (Aussehen wie die MuPiBox-App)

| Seite (Fork) | ZePoBox | Bemerkung |
|---|---|---|
| Anmeldung mit Passwort | ✅ | einfacher: QR-Code vom Display meldet an (kein Standard-Passwort); Passwort freiwillig für den PC |
| Start (Läuft gerade, Sofort-Aktionen) | ✅ | Pause, Stopp, Titel, Lautstärke, Schlaftimer, Status-Kacheln |
| Hören › Hör-Verlauf | 🧩 | Stufe 3 |
| Bibliothek: Inhalte verwalten (Liste, ändern, löschen, abspielen) | ✅ | Reihenfolge A–Z nach Künstler wie am Display |
| Bibliothek: Link einfügen (Spotify-Album/-Playlist, Podcast-Feed, ARD-Sendung, Radio) | ✅ | erkennt die Art am Link, holt Name und Cover |
| Bibliothek: Podcasts suchen, Radiosender suchen | 🧩 | Stufe 3 |
| Bibliothek: Auf Spotify suchen, Sync | 🧩 | Stufe 3 (Web API) |
| Spotify einrichten (Assistent, Bauplan 3.1a) | ✅ | Schlüssel einfügen, Soloist startet neu, Seite wird grün, sobald gekoppelt |
| Spielzeit: Schlaftimer, Sofort-Aktionen | ✅ | |
| Spielzeit: Tageslimits, Ruhezeiten | 🧩 | Stufe 2b |
| Einstellungen › Lautstärke (Start, Höchst) | ✅ | Hörschutz |
| Einstellungen › Automatisch ausschalten, Display aus | ✅ | |
| Einstellungen › Bluetooth, WLAN | ✅ | dieselben Funktionen wie am Display |
| Einstellungen › Home Assistant (Kopplung) | 🧩 | Stufe 3, gleiche Schnittstelle wie der Fork, damit die HA-Erweiterung passt |
| Einstellungen › Passwort | ✅ | auch: alle anderen Geräte abmelden |
| Einstellungen › Backup (herunterladen, einspielen) | ✅ | Medienliste, Einstellungen, Weiterhören (ohne Passwort und Schlüssel) |
| Einstellungen › Updates | ✅ | eigener Dienst `zepobox-update` (root); die Box darf nur ihn starten |
| Einstellungen › Neu starten & Ausschalten, Über die Box, Protokolle | ✅ | |
| Theme, Ansicht, Startbilder, Displaytexte | 🧩 | Stufe 3 |
| Soundkarte, Drehregler, MuPiHAT, Lüfter, LAN, Freigaben, HTTPS, Chromium, Experten, Sprache | ➖ | gibt es auf der neuen Box nicht oder nicht nötig |
| Telegram, MQTT, WLED, TIDAL, NAS, Upload eigener Dateien | ➖ | entschieden 20.12.2026 |

## Sicherheit (besser als im Fork, wo es einfach geht)

| Punkt | ZePoBox |
|---|---|
| Passwort | gespeichert nur als salziger Hash (Argon2), nie im Klartext, nie im Protokoll |
| Sitzung | zufälliges Token im Cookie `HttpOnly; SameSite=Strict`, läuft ab; jede Änderung braucht zusätzlich ein CSRF-Token |
| Anmelden raten | nach 5 Fehlversuchen Wartezeit, die wächst |
| Eingaben | Größenbegrenzung für Anfragen, Links nur `https`/`http`/`spotify:`, keine Pfade aus Eingaben |
| Systembefehle | nur feste Programme mit getrennten Argumenten (kein Shell-Aufruf), WLAN-Namen und Passwörter als einzelne Argumente |
| Rechte | Programm läuft als eigener Benutzer ohne root; Ausschalten, Neustart, WLAN und das Update über polkit-Regeln nur für genau diese Aktionen |
| Soloist-Schlüssel | Datei nur für den Box-Benutzer lesbar (0600), in der App nie wieder angezeigt |
| Erreichbarkeit | Eltern-Seite antwortet nur Geräten aus dem Heimnetz (private Adressen) und nur unter der Adresse der Box (gegen DNS-Rebinding) |
| Browser | strenge Content-Security-Policy (nur eigene Skripte, keine fremden Rahmen), `nosniff`, kein Referrer |
| Dienst | `NoNewPrivileges`, System nur lesbar (`ProtectSystem=strict`), schreiben nur in die eigenen Ordner; Port 80 ohne root |
| Tests | `cargo test`: u. a. die ganze Eltern-Seite von außen (ohne Anmeldung, falsche Adresse, ohne CSRF-Token, zu große Anfragen, schlechte Links) |
| Bekannt | WLAN-Passwort und Soloist-Schlüssel stehen beim Start von `nmcli`/Soloist kurz in der Prozessliste (nur für Benutzer der Box sichtbar) |

## Noch offen (eigene Stufen)

1. **Home Assistant**: die HA-Erweiterung des Forks spricht `…/api/ha/v1` über HTTPS mit eigenem Zertifikat und Kopplung.
   Damit sie unverändert passt, braucht die Box dieselbe Schnittstelle (Kopplung, Zustand, Steuerung, Schlaftimer,
   Ansagen). Größter offener Punkt.
2. Spielzeit: Tageslimits, Ruhezeiten, Sperrbildschirm.
3. Suche (Podcasts, Radio, Spotify), Hör-Verlauf, weitere Themes, Sortieren (R18).
