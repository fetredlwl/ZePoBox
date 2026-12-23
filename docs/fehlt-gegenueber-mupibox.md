# Was die MuPiBox (Fork) kann und die ZePoBox noch nicht

Stand: 23.12.2026, verglichen mit dem Fork vom 20.12.2026 (Seiten und Schalter der Eltern-App, Player am Display, Handbuch).
Diese Liste wird bei **jedem Update** mitgepflegt: Was dazukommt, wandert nach unten in „Erledigt“.
Was die ZePoBox schon kann, steht in der [Funktionsliste](funktionsliste.md).

## 1. Fehlt noch

| Funktion im Fork | Was in der ZePoBox stattdessen gilt | Aufwand |
|---|---|---|
| **Spotify-Podcast als Ordner**: die Kachel einer Spotify-Sendung öffnet sich und zeigt ihre Folgen | sie spielt gleich los; Podcasts über Feed oder ARD öffnen sich | klein |
| **„Spotify-Suche“ als Kachel**: das Kind tippt sie an und sieht die Treffer zu einem festen Suchwort | gibt es nicht; stattdessen „Nur in der Suche“ und die Suche am Display | mittel |
| **Podcast-Folgen auf der Box speichern** (offline hören) und eine Folge vor dem Hinzufügen anhören | Folgen kommen immer aus dem Netz | mittel |
| **Eigenes Theme** mit eigenem Hintergrundbild (abdunkeln, Schrift hell/dunkel, Akzentfarbe, Schriftart, Schriftgröße) | 19 feste Themes | mittel |
| **67 Themes**, darunter die Kinderwelten (Weltraum, Unterwasser, Feuerwehr, Pferdehof …) | 19 Themes: Sonnenhof, Weltkugel und die Farb-Themes. Bilder des Forks nur, soweit sie weitergegeben werden dürfen | groß |
| Theme **coverflow** (schräge Cover, Vollbild per Wischgeste, Namen ein/aus) | Bühne oder drei gleich große Cover | mittel |
| **Update-Kanäle** (Stabil, Beta, Entwicklung) | nur der Entwicklungsstand | klein |
| **Backup vor jedem Update** von selbst (die drei neuesten bleiben) | das vorige Programm kommt von selbst zurück, wenn das neue nicht läuft; Einstellungen sichert man von Hand | klein |
| **Neuigkeiten**: was eine Version bringt | nur Kennung und Datum der Version | klein |
| **Support-Infos** zum Kopieren (ohne Passwörter und Konten) | Diagnose-Datei und Protokolle zum Herunterladen | klein |
| **Stromsparen des USB-WLAN-Sticks** aus/an, Treiber wählen | Vorgabe des Systems | klein |
| **Ein-/Ausschalter**: LED-Pin und LED-Helligkeit | nur die Haltezeit des Tasters | klein |

**Ton und Kopfhörer**

| Funktion im Fork | Was in der ZePoBox stattdessen gilt | Aufwand |
|---|---|---|
| **Eigene Grenze für Kopfhörer**: ein eigenes Maximum, solange über Bluetooth gespielt wird | ein Maximum für alles | klein |
| **Zufall-Knopf im Player** (Spotify, in Musik und Sonstiges) | Zufall stellen nur die Eltern am Eintrag ein | klein |
| **Zurück im Player**: Musik läuft weiter oder hört auf | sie läuft immer weiter | klein |
| **Ton beim Einschalten und beim Ausschalten** | kein Ton | klein |
| **Lautstärke angleichen** (sanft oder kräftig) für Podcasts und Radio | jede Quelle so laut, wie sie kommt | mittel |
| **Akkustand der Kopfhörer** am Display und in der App | wird nicht angezeigt | klein |
| **„Hören mit“ am Display abschalten** | das Feld ist immer da, sobald ein Kopfhörer gekoppelt ist | klein |
| **Bluetooth-Chip ganz abschalten** | nur Bluetooth an/aus | klein |
| **Kopfhörerbuchse oder HDMI** als zusätzlicher Ausgang | Lautsprecher und Bluetooth | mittel |

**Eltern-Seite**

| Funktion im Fork | Was in der ZePoBox stattdessen gilt | Aufwand |
|---|---|---|
| **Hinweis auf der Startseite**, wenn es eine neue Version gibt | steht nur auf der Seite Updates | klein |
| **Erinnerung vor Ablauf der Spotify-Anmeldung** (gilt 6 Monate; 14 und 3 Tage vorher) | keine Erinnerung | klein |
| **Smart-Sync: Konflikte** zeigen und einen von Hand hinzugefügten Eintrag dem Abgleich übergeben | gibt es nicht | klein |
| **Spotify-Hörbuch über den Link** hinzufügen | Album, Playlist, Künstler, Podcast, Folge und Titel | klein |
| **Abends dunkler**: sanft über 15, 30 oder 60 Minuten, auch während der Ruhezeiten | schaltet zur eingestellten Uhrzeit um | klein |
| **WLAN**: verstecktes Netz eintragen, Passwort eines gespeicherten Netzes ändern, WLAN neu starten | Netze aus der Liste; für ein neues Passwort „Vergessen“ und neu verbinden | klein |
| **Über die Box**: Laufzeit, Dauer des Starts, Auslastung und ein Verlauf der Werte über 24 Stunden | Name, Version, Adresse, Speicherplatz; dazu die Ampel unter „Zustand“ | mittel |
| **Handbuch** in der App | „Ideen und Anleitung“ für die Inhalte | mittel |

## 2. Entfällt (entschieden am 20.12.2026)

Diese Teile sind bewusst nicht dabei. Soll doch etwas davon hinein, genügt ein Wort.

| Bereich | Funktionen im Fork |
|---|---|
| Eigene Dateien | Upload vom Gerät, lokale Medien, NAS, Cover im Albumordner ablegen, Voll-Backup mit Medien |
| Weitere Dienste | TIDAL |
| Meldungen und Smart Home | Telegram-Bot mit Wochenrückblick, MQTT, WLED (Home Assistant geht) |
| Hardware | Akku-Anzeige und Akku-Profile, Lüfter, Drehregler, Taster an GPIO 10, Auswahl der Soundkarte, LAN, feste IP-Adresse, eingebautes WLAN von Hand |
| Display | Drehung, Auflösung, HDMI (es gibt ein Display-Modell) |
| Fernzugriff | Windows-Freigabe (Samba), FTP, VNC (ansehen geht über „Display live“) |
| System | Browser-Optionen (Chromium), Turbo, CPU-Regelung, Swap, SD-Karte übertakten, JSON-Editor, Hostname, DietPi-Dashboard, altes Admin-Interface |
| Sprachen | alles außer Deutsch (Eltern-Seite, Display, Stimme) |

## 3. Anders gelöst

| Thema | Fork | ZePoBox |
|---|---|---|
| Stimme | Google oder Piper, mit Ausweich-Stimme | ausschließlich Google; jede Ansage wird einmal geholt und bleibt dann auf der Box |
| Zertifikat für https | eigenes der Box oder hochgeladenes | genauso (Let’s Encrypt erneuert auch der Fork nicht selbst) |
| Ganzer Künstler | Abo | Abo über die Suche; zusätzlich eine einzige Kachel mit allen Alben (über den Link des Künstlers) |
| Erste Anmeldung | Standard-Passwort | QR-Code oder 6-stelliger Code am Display |
| Einrichtung | Image, Datei auf der Karte | Assistent am Display, danach am Handy |

## 4. Kann nur die ZePoBox

Einrichtungsassistent am Display, WLAN per WPS-Taste, Diagnose mit anonymen Fehlerberichten („Zustand“),
Rückkehr zur vorigen Version nach einem missglückten Update.

## Erledigt

| Datum | Neu in der ZePoBox |
|---|---|
| 22.12.2026 | Hinzufügen wie auf der MuPiBox: eigene Seiten „Auf Spotify suchen“ (Künstler, Alben, Titel, Playlists; Künstler öffnen, Alben aussuchen oder abonnieren; „Meine Playlists“; Ordner auf der Startseite), „Podcasts suchen“, „Radiosender suchen“, „Link einfügen“ |
| 22.12.2026 | Bibliothek nach Künstlern mit Suche und Filtern (Kategorie, Quelle), Abo direkt beim Künstler ändern, „Verwaltete Inhalte“ |
| 22.12.2026 | Künstler-Kachel von Spotify öffnet sich: alle Alben (auch Singles), im Album die Titelliste; Reihenfolge und Auswahl der Alben, Albumliste auf der Eltern-Seite |
| 22.12.2026 | Cover bleiben auf der SD-Karte (bis zu 2000, auch über Neustart und Update); die Box bleibt bedienbar, während Bilder laden |
| 22.12.2026 | Datum neben den Versionen (Updates und „Über die Box“) |
| 22.12.2026 | Start- und Wartungsbilder: 24 eigene Szenen mit dem Namen der Box, zufällig (bis alle dran waren) oder fest, eigenes Foto, Vorschau; auch bei Update, Neustart und Ausschalten |
| 22.12.2026 | „Startet mit“: welcher Reiter nach dem Einschalten offen ist |
| 22.12.2026 | Betriebssystem aktualisieren (Seite Updates) |
| 22.12.2026 | WLAN-Wächter: verbindet neu, wenn das WLAN hängt |
| 22.12.2026 | Spotify repariert sich, wenn es hängt, und spielt an derselben Stelle weiter; „Spotify neu starten“ und „Display und Player neu starten“ von Hand |
| 22.12.2026 | Sortieren durch Ziehen am Display (die Pfeile gibt es weiter) |
| 22.12.2026 | Speicherplatz der SD-Karte unter „Über die Box“, mit Hinweis, wenn die Box nicht die ganze Karte nutzt |
| 22.12.2026 | Verschlüsselung (HTTPS) samt Zertifikat der Box und eigenem Zertifikat; Spotify-Anmeldung direkt über die Box; Stimme von Google; Probe und Durchsage melden, wenn Google nicht erreichbar ist |
| 22.12.2026 | Cover suchen, eigene Cover, Ansicht, Texte auf dem Display, Podcast-Hörstand, Protokolle, Display live, Geräteliste |
| 21.12.2026 | Spotify-Konto, Smart-Sync, Künstler-Abos, Suche und Wünsche am Display |
