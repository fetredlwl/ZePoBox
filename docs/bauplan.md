# Bauplan: ZePoBox – neue Kinder-Hörbox (schlanker Neubau nach dem MuPiBox-Konzept)

Stand: 20.12.2026 · Name: **ZePoBox** (**Ze**ro + **Po**dcasts + **Box**). Im Text unten steht noch oft „Hörbox“ als
Bezeichnung für die neue Software.

## 0. Ziel und Entscheidungen

**Ziel:** Eine Software, die die Funktionen unseres MuPiBox-Forks bietet, aber so schlank ist, dass sie auf einem
**Raspberry Pi Zero 2 W (512 MB)** flüssig läuft. Damit wird eine Box unter 100 € Hardware möglich, und die
vorhandenen Pi-3-Boxen werden spürbar entlastet.

Entschieden (20.12.2026):

| Thema | Entscheidung |
|---|---|
| Quellen | **Spotify, Podcasts, ARD Sounds, Online-Radio.** Keine lokalen Dateien, kein NAS, kein TIDAL. |
| Anbindungen | **Home Assistant** bleibt (Steuerung, Zustand, Wunschliste). Telegram, MQTT und WLED entfallen. |
| Sprache | **Nur Deutsch** (Oberfläche, Eltern-App, Handbuch). Keine Übersetzungen. |
| Vorgehen | **Kein Wegwerf-Prototyp.** Gleich die richtige Software, in Stufen, mit Messung nach Stufe 1. |
| Verhältnis zum Fork | **Eigenes Projekt** (eigener Ordner, eigenes Repository). Der MuPiBox-Fork bleibt unverändert auf den Boxen, bis der Neubau sich bewährt hat. |
| Test | Auf einer der vorhandenen Boxen mit **zweiter SD-Karte**. Der Pi Zero 2 W wird nachgestellt. |

## 1. Warum die MuPiBox zu schwer ist und was wir anders machen

| Teil | MuPiBox heute | Neubau |
|---|---|---|
| Oberfläche am Display | Chromium im Kiosk-Modus + Angular | **natives Programm**, zeichnet direkt auf das Display (DRM/KMS), ohne Browser und ohne Desktop |
| Logik | mehrere Node-Dienste unter PM2 (API, Player, Spotify-Steuerung) | **ein** Programm |
| Eltern-Verwaltung | PHP-AdminInterface + Web-App, nginx | kleine Webseite, **vom selben Programm** ausgeliefert, bedient am Handy |
| Spotify-Wiedergabe | spotifyd/librespot (inoffiziell) | **Spotify Soloist** (offiziell) |
| Podcasts / ARD | mpv über den Player-Dienst | **mpv**, direkt gesteuert (JSON-IPC) |
| System | DietPi mit vielen Diensten | Raspberry Pi OS Lite (Debian Trixie), nur das Nötigste |

## 2. Technik

### 2.1 Sprache und Oberfläche
- **Rust** für das ganze Programm: ein Binary, wenig Speicher, keine Laufzeitumgebung.
- **Slint** für die Oberfläche am Display (Backend `linuxkms`, Software- oder GPU-Renderer, Touch über libinput).
  - Lizenz (entschieden 20.12.2026): Unser eigener Code steht unter **MIT**, wie die MuPiBox. Für Geräte wie
    unsere Box gilt Slint als „embedded“ und ist nur unter der **GPLv3** kostenlos. Das fertige Box-Programm
    (unser Code + Slint) wird deshalb unter GPLv3 weitergegeben; unser Code bleibt MIT. Aus der MuPiBox übernommene
    Teile behalten den Hinweis „Copyright MuPiBox.de“ (MIT).
  - Ausweichlösung, falls Slint auf dem Zero nicht flüssig genug ist: **LVGL** (C, MIT-Lizenz) über Rust-Bindings.
    Das entscheidet sich in Stufe 1.
- Eltern-Webseite: einfaches HTML/CSS/JS ohne Framework-Build, ausgeliefert von **axum** (Rust).
- Weitere Bausteine: tokio (Nebenläufigkeit), reqwest (HTTP), tokio-tungstenite (WebSocket zu Soloist),
  serde (JSON), rusqlite oder JSON-Dateien (Daten, siehe 4).

### 2.2 Audio
- **PipeWire** als Tonsystem. Soloist erwartet PipeWire oder PulseAudio; mpv spielt ebenfalls darüber.
- **Lautstärke an einer Stelle:** Das Programm stellt die Lautstärke über PipeWire (`wpctl`) ein, nicht in Soloist
  und mpv getrennt. So gilt der Hörschutz (Höchstlautstärke) für alle Quellen.
- **Bluetooth-Kopfhörer** (Pflicht): über PipeWire + BlueZ (A2DP). Koppeln über die Eltern-App und am Display.
  - Hörschutz auch hier: Viele Kopfhörer stellen die Lautstärke über „absolute Lautstärke“ (AVRCP) direkt an der
    Box ein. Die Hörbox muss solche Änderungen abfangen und auf die Höchstlautstärke begrenzen.
  - WLAN und Bluetooth teilen sich beim Pi Zero 2 W einen Funkchip auf 2,4 GHz. Aussetzer beim Streamen über WLAN
    und gleichzeitigem Abspielen über Bluetooth sind möglich → Test in Stufe 1 (siehe 7.3).

### 2.3 Aufbau als Bild

```
 Display (Touch) ──► Slint-Oberfläche ─┐
 Tasten/Drehregler ──────────────────► │
                                       ▼
                            ┌─────────────────────┐        WebSocket (127.0.0.1)
 Handy (Eltern-Webseite) ─► │    hoerbox (Rust)   │ ─────────────────────────► Spotify Soloist
 Home Assistant ──────────► │  Zustand · Regeln   │ ─── JSON-IPC ────────────► mpv (Podcasts, ARD)
                            │  Daten · Zeitpläne  │ ─── HTTPS ───────────────► Spotify Web API (Katalog, Suche)
                            └─────────────────────┘ ─── HTTPS ───────────────► RSS-Feeds, ARD-GraphQL
                                       │
                                  PipeWire ──► Lautsprecher / Bluetooth
```

## 3. Quellen

### 3.1 Spotify
- **Abspielen:** Soloist mit lokalem WebSocket (`--ws 127.0.0.1:PORT`): play (Titel, Album, Playlist, Folge), pause,
  weiter/zurück, springen, Lautstärke, Zufall/Wiederholen, Ereignisse mit Titeldaten und Cover.
- **Weiterhören ab Titel N:** Soloists `play` kennt keine Startposition. Lösung: Start über die **Web API**
  (`PUT /me/player/play` mit `offset` und `position_ms`) an das Soloist-Gerät. Die Player-Endpunkte sind laut unserem
  Test vom 22.11.2026 auch dann nutzbar, wenn der Katalog wegen Kontingent gesperrt ist. Rückfall ohne Web API:
  Album starten, stumm vorspulen, Lautstärke zurück.
- **Katalog** (Suche, Alben eines Künstlers, Playlists, Entdecken): Spotify Web API wie im Fork, mit getrennten
  Kontingenten und Sperr-Logik (übernommen aus `spotify-block.ts`).
- **Einrichtung nur über die Eltern-Webseite**, idiotensicher (Entscheidungen 20.12.2026). Ablauf siehe 3.1a.
- **Soloist läuft nach 90 Tagen ab.** Die Box liest das Build-Datum aus `soloist --version` und lädt rechtzeitig
  (ab 14 Tage vor Ablauf, nachts) die neue Version. Beendet sich Soloist mit **Code 10** (abgelaufen), lädt die Box
  sofort neu. Klappt das nicht, zeigt die Eltern-Seite einen Hinweis mit dem Knopf „Jetzt erneuern“.
- **Weitergabe:** Spotify verbietet, Soloist selbst weiterzuverbreiten („Link users to this page instead“). Wir
  packen Soloist deshalb **nie** in unsere Releases. Die Box lädt ihn direkt von Spotifys eigener Adresse. Das ist
  keine Weitergabe durch uns; eine ausdrückliche Aussage von Spotify zum automatischen Laden gibt es aber nicht.

### 3.1a Assistent „Spotify einrichten“ (Eltern-Webseite)

Grundlage: Spotifys Soloist-Doku (gelesen am 20.12.2026). Fakten daraus:
- Schlüssel: auf **`https://developer.spotify.com/dashboard/soloist`** („Spotify Soloist API Key“), angemeldet mit
  dem Spotify-Konto, Bedingungen akzeptieren, „Generate API key“. **Keine App** anlegen, keine Redirect-URIs.
- Das Konto, das den Schlüssel erzeugt, braucht **Premium**. Der Schlüssel gehört dieser Person („Each Spotify
  Soloist user must generate their own key“). Also: **Schlüssel mit dem Spotify-Konto der Box erzeugen.**
- Download ohne Anmeldung: `https://soloist-builds.spotifycdn.com/soloist_release_<arm64|arm32|x86_64>.tar.gz`
  (Architektur über `uname -m`).
- Start: `soloist --device-name NAME --api-key KEY --data-dir … --ws 127.0.0.1:PORT --pipewire-device …`.
- Koppeln: kein Passwort, kein Code. In der Spotify-App im **selben WLAN** das Gerät in der Geräteauswahl antippen und
  abspielen. Die Sitzung wird im Datenordner gespeichert und nach Neustarts wiederhergestellt. Neu koppeln: `--pair`.

**Grundsätze für den Assistenten**
- Ein Schritt pro Bildschirm, große Knöpfe, kurze Sätze, ein Bild je Schritt (eigene Zeichnungen, keine Screenshots
  mit echten Konten).
- Alles, was die Box selbst kann, macht sie selbst und zeigt nur einen Fortschritt.
- Jeder Fehler wird erkannt und in einem Satz erklärt, mit genau einem Knopf, der weiterhilft.
- Die Seite ist für das Handy gemacht. Die Box zeigt am Display einen **QR-Code**, der direkt den Assistenten öffnet.

**Ablauf**

| Schritt | Eltern sehen | Box macht |
|---|---|---|
| 0 · Vorab | „Du brauchst: die Anmeldedaten des **Spotify-Kontos dieser Box** (Premium) und ein Handy im selben WLAN.“ Zwei Häkchen zum Bestätigen. | – |
| 1 · Schlüssel holen | Großer Knopf **„Spotify-Seite öffnen“** (öffnet `developer.spotify.com/dashboard/soloist` in neuem Tab). Darunter nummeriert: ① Mit dem Konto **der Box** anmelden. Warnhinweis: „Bist du schon mit deinem eigenen Konto angemeldet? Erst oben rechts abmelden.“ Tipp: Link im privaten Tab öffnen (Knopf „Link kopieren“). ② Bedingungen akzeptieren, falls gefragt. ③ „Generate API key“ antippen. ④ Schlüssel kopieren. ⑤ Hierher zurückkommen. | – |
| 2 · Schlüssel einfügen | Ein Feld „Schlüssel hier einfügen“ (Einfügen-Knopf daneben), Knopf **„Weiter“**. | Leerzeichen und Zeilenumbrüche entfernen. Soloist laden (Fortschritt „Spotify-Player wird geladen“), mit `--version` prüfen, mit dem Schlüssel starten. Startet er nicht wegen des Schlüssels: „Der Schlüssel passt nicht. Kopiere ihn noch einmal ganz.“ → zurück zu 2. |
| 3 · Koppeln | „Öffne Spotify auf einem Handy **im selben WLAN**, angemeldet mit dem Konto der Box. Tippe auf das Geräte-Symbol und wähle **‚ZePoBox …‘**.“ Bild der Geräteauswahl. Die Seite wartet und wird von selbst grün: **„Gekoppelt!“** | Wartet auf die gespeicherte Sitzung bzw. das Abspiel-Ereignis über den WebSocket. Ist die Web API schon verbunden, prüft die Box, ob das Gerät beim **richtigen Konto** auftaucht; sonst: „Die Box ist mit einem anderen Konto gekoppelt. Bitte mit dem Konto der Box wiederholen.“ → `--pair`, zurück zu 3. |
| 4 · Probe | Knopf **„Probe abspielen“**, Frage „Hörst du etwas?“ Ja → fertig. Nein → Ton-Hilfe. | Spielt kurz etwas ab. |
| Danach | Karte „Spotify: eingerichtet · Player erneuert sich automatisch (nächste Erneuerung in … Tagen)“. | Erneuert Soloist selbst (siehe 3.1). |

**Fehlerfälle mit fertigem Text**

| Fall | Erkennung | Text + Knopf |
|---|---|---|
| Kein Premium | Spotify-Seite verweigert den Schlüssel (Eltern sehen es dort) | Hinweis schon in Schritt 1: „Ohne Premium gibt Spotify keinen Schlüssel heraus.“ |
| Gerät taucht in der App nicht auf | nach 2 min keine Kopplung | „Ist das Handy im selben WLAN? Kein Gast-WLAN, kein VPN.“ Knopf „Nochmal suchen“ (Soloist neu starten) |
| Falsches Konto gekoppelt | Abgleich über Web API (siehe Schritt 3) | „Mit dem Konto der Box neu koppeln“ |
| Schlüssel widerrufen/ungültig | Soloist startet nicht, Fehler zum Schlüssel | „Spotify hat den Schlüssel nicht angenommen.“ Knopf „Neuen Schlüssel holen“ → Schritt 1 |
| Abgelaufen, Download klappt nicht | Code 10 + Download-Fehler | „Spotify-Player muss erneuert werden.“ Knopf „Jetzt erneuern“ |
| Kein Internet | Download schlägt fehl | „Die Box ist nicht online.“ Knopf „WLAN prüfen“ |

**In Stufe 1 zu prüfen** (steht nicht in der Doku): wie Soloist einen falschen Schlüssel meldet (Ausgabe, Exit-Code),
wie der Schlüssel aussieht (für eine einfache Formatprüfung), ob die Kopplung auch über die Spotify-Desktop-App geht,
ob ein Schlüssel für mehrere Boxen desselben Kontos reicht. Dazu: die Spotify-Web-API-Anmeldung (für Suche und
Katalog) in denselben Assistenten einbauen, damit Eltern nur **einmal** „Spotify einrichten“ durchlaufen.

### 3.2 Podcasts
- RSS-Feeds abrufen und auswerten, Folgen mit mpv streamen.
- Übernommen aus dem Fork: Folgenauswahl, Weiterhören, Podcast-Suche (`search-podcasts.ts`, `podcast-search.ts`).
- Offline-Folgen (`podcast-offline.ts`): erst in Stufe 3, auf dem Zero nur mit Platz auf der SD-Karte.

### 3.3 ARD Sounds
- Öffentliche GraphQL-Schnittstelle `api.ardaudiothek.de`, ohne Konto. Liefert Sendungen, Folgen und MP3-Adressen.
- **Im Fork schon gebaut** (`ard-sounds.ts`): Sendungen werden wie Podcasts behandelt (`ard:<id>`), mit
  Kinder-Erkennung, Folgen-Obergrenze und Ablaufdatum der Folgen. Die Logik wird nach Rust übertragen.
- Folgen dürfen nur heruntergeladen werden, wenn die ARD das erlaubt (`allowDownload`). Sonst nur streamen.

### 3.4 Online-Radio
- Sender als Stream-Adresse, gespielt mit mpv (kein Weiterhören, nur „läuft gerade“ mit Sendername und Logo).
- Sendersuche wie im Fork (`radio-search.ts`, `search-radio.ts`) in Stufe 3.

## 4. Daten

- **Medienliste, Einstellungen, Zustand** (Weiterhören, Spielzeit-Verbrauch, Verlauf) in einer kleinen
  SQLite-Datei oder in JSON-Dateien. Schreibvorgänge atomar (temporäre Datei + Umbenennen), wie im Fork
  (`file-lock.ts`, `file-backup.ts`).
- **Übernahme aus der MuPiBox:** ein Import-Schritt in der Eltern-App liest die Medienliste und die wichtigsten
  Einstellungen der MuPiBox (aus einem MuPiBox-Backup). Lokale Medien, NAS und TIDAL werden übersprungen.
- **Datenschutz und Spotify-Regeln:** Keine echten Daten der Boxen (Medienlisten, Spotify-Antworten) im Repository
  oder in Testdateien. Für Tests und Entwicklung nur **erfundene Beispieldaten**. Katalogdaten nur kurz
  zwischenspeichern (Spotify-Regeln ab 07.01.2027).
- **Backup/Restore:** ein Archiv mit Medienliste, Einstellungen und Zustand, herunterladbar über die Eltern-App.

## 5. Funktionsumfang

Grundlage: Handbuch und Code unseres Forks. Vorschlag, was übernommen wird:

| Bereich | Funktion | Stufe |
|---|---|---|
| **Startseite** | Kacheln/Cover, Kategorien, Sortieren, „Läuft gerade“ | 1 |
| **Player** | Cover, Titel, Pause/Weiter/Zurück, Springen, Lautstärke | 1 |
| **Fortsetzen** | Weiterhören je Hörspiel/Podcast an der letzten Stelle | 1 |
| **Quellen** | Spotify, Podcasts, ARD Sounds, Online-Radio | 1 |
| **Eltern-App** | Inhalte hinzufügen/entfernen/sortieren, Cover, Einstellungen, Anmeldung (Passwort, Magic Link) | 2 |
| **Hörschutz** | Höchstlautstärke, Start-Lautstärke | 2 |
| **Schlaftimer** (sehr wichtig, 20.12.2026) | Schaltet die **ganze Box aus**, wenn die Zeit um ist. Wie im Fork: in den letzten 20 s Lautstärke ausblenden, dann stoppen, Lautstärke für den nächsten Start zurücksetzen, sauber herunterfahren. Nur ein Timer je Box (ein neuer ersetzt den alten), stoppbar bis zum Ablauf. Stellbar am Display, in der Eltern-App und über Home Assistant (HA-Schnittstelle `/sleep_timer` beibehalten). | 1 |
| **Automatisch ausschalten** (sehr wichtig) | Box aus nach … Minuten ohne Wiedergabe (0 = nie); Display dunkel nach … Minuten ohne Bedienung | 1 |
| **Spielzeit** | Tageslimits, Ruhezeiten, Sofort-Aktionen | 2 |
| **Hardware** | MupiHAT (Akku-Anzeige, Ausschalter), Drehregler/Taster, Ein-/Ausschalten | 2 |
| **System** | WLAN einrichten, Updates, Backup/Restore, Protokolle | 2 |
| **Suche am Display** | Spotify (Alben, Künstler, Playlists, Songs), Podcasts, ARD | 3 |
| **Vorrat** | „Nur in der Suche“, vom Kind geholt, entfernen | 3 |
| **Home Assistant** | Integration wie bisher: Zustand, Steuerung, Kopplung (bestehende Schnittstelle beibehalten, damit die HA-Erweiterung weiter passt) | 3 |
| **Wunschliste** | Wünsche mit Freigabe über Home Assistant | 3 |
| **Entdecken** | Empfehlungen in der Suche | 3 |
| **Playlists** | Kind legt Playlists an (Spotify-Recht `playlist-modify-private`) | 3 |
| **Themes** | Themes inkl. km-Themes (Namensleiste, runde Cover) | 3 |
| **Bluetooth-Kopfhörer** | Pflicht (20.12.2026). Koppeln, Ausgang umschalten, Hörschutz gilt auch für Kopfhörer (siehe 2.2) | 2 |
| **Hör-Verlauf** | Was wurde wann gehört | 3 |
| **Sprachausgabe** | Ansagen (Restzeit, Ruhezeit, Schlaftimer), Durchsagen der Eltern; Piper offline | 4, wenn der Zero es schafft (vorher messen) |
| **Radio-Suche** | Sender suchen und hinzufügen | 3 |
| ~~Lokale Medien, NAS, TIDAL~~ | | entfällt |
| ~~Übersetzungen~~ | | entfällt (nur Deutsch) |
| ~~Telegram, MQTT, WLED~~ | | entfällt |
| ~~VNC, Lüfter-Steuerung~~ | | entfällt |

## 6. Oberfläche am Display

Es gelten dieselben Regeln aus Kindersicht wie im Fork:
- Hinweise nur, wenn wirklich etwas nicht geht (z. B. Spotify spielt nicht), immer als Popup, nie als Leiste.
- Unterseiten sehen aus wie die Startseite und der Player (gleicher Kopf, Cover, Theme).
- **Nichts scrollt** auf Detailseiten.
- Ein einziger Weg zurück, und zurück führt genau dorthin, wo das Kind war (Suchtext und Treffer bleiben), ohne neue
  Anfragen.
- Namen auf der Namensleiste, nie direkt auf dem Hintergrundbild. Tippen auf einen Namen liest ihn vor (ab Stufe 4).

**Auflösungen:** 1024×600 und 800×480 (vorhandene Boxen), dazu **480×320** (günstiges 3,5″-Display für die neue
Box). Die Oberfläche skaliert. Bei 480×320 werden weniger Kacheln je Seite gezeigt, statt alles kleiner zu machen.

**Automatische Prüfung:** Slint kann Seiten ohne Display als Bild rendern. Daraus wird das Gegenstück zu
`tools/display-check`: Bildschirmfotos aller Seiten in allen drei Auflösungen und zwei Themes, mit Prüfregeln
(nichts scrollt, Text nicht auf dem Hintergrund, ein Zurück). Läuft bei jedem Build.

## 6a. Hardware

### Vorhandene Boxen (Testgerät)
- Raspberry Pi 3 (Modell genau prüfen, siehe 7.2), **MupiHAT** (Akku, Laden, Verstärker, Ein-/Aus-Taster).
- **Waveshare 4,3″ DSI**, 800×480, kapazitiver Touch. Angeschlossen per Flachbandkabel (DSI).
- Bedienung: ein Ein-/Aus-Taster am MupiHAT, alles andere über den Touchscreen. Kein Drehregler.

Die Hörbox muss dafür können: DSI-Display mit Touch, MupiHAT-Audio und -Taster, Akku-Anzeige über den MupiHAT.

### Neue Box mit Pi Zero 2 W: zwei Dinge, die anders sind

**1. Kein DSI-Anschluss.** Der Zero 2 W hat nur Mini-HDMI und einen Kamera-Anschluss. Das 4,3″-DSI-Display der
vorhandenen Boxen passt also nicht. Möglichkeiten:

| Display | Anschluss | Bewertung |
|---|---|---|
| 3,5″ SPI-Touch, 480×320 (ca. 20 €) | GPIO | billig, etwas träge, kleiner |
| 4,3–5″ HDMI-Display mit USB-Touch (ca. 35–45 €) | Mini-HDMI + USB | fast wie bisher, braucht kurze Kabel/Adapter im Gehäuse |
| DPI-Display (z. B. HyperPixel) | fast alle GPIO | belegt die I2S-Pins für den Verstärker, **ungeeignet** |

**2. Strom: kein Akku, Anschluss außen nur USB-C** (Entscheidung 20.12.2026). Die Box läuft am Netzteil.
- Der Pi Zero 2 W hat für Strom nur **Micro-USB**. Lösung: eine **USB-C-Buchsenplatine** (ca. 1–2 €) im Gehäuse,
  innen an 5 V/GND des Pi gelötet. **Wichtig:** Die Platine muss die beiden 5,1-kΩ-Widerstände an CC1/CC2 haben,
  sonst liefern USB-C-Netzteile mit C-auf-C-Kabel keinen Strom.
- Boards mit **USB-C direkt auf der Platine:** Orange Pi Zero 2W, Radxa Zero 3W, Raspberry Pi 5.
- Netzteil: übliches USB-C-Netzteil mit 5 V/3 A (Pi, Display und Verstärker zusammen brauchen in Spitzen ca. 1,5–2 A).
- Innen dürfen andere Stecker vorkommen (z. B. Micro-USB für den Touch eines HDMI-Displays), außen nur USB-C.

**3. Ein/Aus ohne MupiHAT.** Ziel ist das Verhalten des MupiHAT: ein Taster, sauberes Herunterfahren.

| Lösung | Kosten | Verhalten |
|---|---|---|
| **A: Taster an GPIO3** + `dtoverlay=gpio-shutdown` | < 1 € | Drücken fährt sauber herunter, erneutes Drücken startet. Im ausgeschalteten Zustand zieht der Pi noch etwas Strom aus dem Netzteil (am Netz unkritisch). GPIO3 ist zugleich I2C, darf also nicht für Touch über I2C gebraucht werden. |
| **B: Selbsthalte-Schalter** (z. B. Pololu Pushbutton Power Switch) zwischen USB-C-Buchse und Pi | ca. 6–10 € | Taster schaltet ein. Im Betrieb meldet der Taster sich an einem GPIO, die Box fährt sauber herunter (`gpio-shutdown`), danach schaltet der Pi über `gpio-poweroff` den Strom ganz ab. Ausgeschaltet wirklich aus, Display dunkel. |

Empfehlung: **Lösung B.** Schlaftimer und automatisches Ausschalten sind Pflicht, die Box schaltet sich also oft
selbst aus, meist abends im Kinderzimmer. Bei Lösung A bleibt nach dem Herunterfahren die 5-V-Versorgung an: Display
und Verstärker hängen weiter am Strom, ein Display kann hell bleiben („kein Signal“) und der Verstärker kann rauschen.
Lösung B trennt nach dem Herunterfahren alles vom Strom: wirklich aus, dunkel und still. Am nächsten Morgen startet ein
Druck auf den Taster die Box.
Die Hörbox bekommt dafür eine kleine „Strom“-Schnittstelle im Code, mit Umsetzungen für MupiHAT (vorhandene Boxen)
und für Taster-Lösung (neue Box).

**4. Grobe Stückliste (ohne Akku):** Pi Zero 2 W 18 € · SD-Karte 6 € · Display 20–45 € · Verstärker MAX98357A 4 € ·
Lautsprecher 8 € · USB-C-Buchse 2 € · Taster/Schalter 1–10 € · Gehäuse 5 € → **ca. 65–100 €** plus Netzteil
(meist vorhanden).

Alternative mit dem vorhandenen Display: **Raspberry Pi 5 (1 GB)** hat DSI, einen Ein-/Aus-Anschluss und eine Uhr
auf der Platine. Er braucht aber mehr Strom und sprengt das Budget.

## 7. Test und Messung

### 7.1 Aufbau
- **Zweite microSD-Karte** mit Raspberry Pi OS Lite (Trixie) und der Hörbox. Die MuPiBox-Karte bleibt unberührt.
  Testen nur, wenn das Kind die Box nicht braucht. Zurück auf die MuPiBox durch Kartentausch.
- Display- und Audio-Einstellungen (`config.txt`-Zeilen für Display, I2S/MupiHAT) von der MuPiBox-Karte übernehmen.
- **Pi Zero 2 W nachstellen** in `config.txt`: `arm_freq=1000` und `total_mem=512`.

### 7.2 Vergleichswert
Vorher auf der laufenden MuPiBox messen (per SSH ausgeführt, die Ausgabe enthält nur das Pi-Modell,
Programmnamen und Zahlen):
```
tr -d '\0' < /proc/device-tree/model; echo; free -m; ps -eo rss,pcpu,comm --sort=-rss | head -15
```

### 7.3 Zielwerte für Stufe 1 (mit nachgestelltem Zero)

| Messgröße | Ziel |
|---|---|
| Speicher gesamt belegt (inkl. System) | < 300 MB, kein Swap |
| Prozessor bei Wiedergabe, Startseite sichtbar | < 30 % |
| Prozessor im Leerlauf | < 5 % |
| Reaktion auf Tippen | < 100 ms, flüssiges Blättern |
| Einschalten bis Startseite | < 25 s |
| Spotify-Start nach Tippen | < 3 s |
| Bluetooth-Kopfhörer, 30 min Spotify über WLAN **nur 2,4 GHz** | keine hörbaren Aussetzer |

Für den Bluetooth-Test wird die Test-Box auf 2,4-GHz-WLAN festgelegt (wie beim Zero 2 W). Gibt es Aussetzer, ist ein
Board mit 5-GHz-WLAN (Orange Pi Zero 2W, Radxa Zero 3W) die bessere Wahl für die neue Box. Deren WLAN-/Bluetooth-Treiber
sind aber weniger erprobt als beim Raspberry Pi und müssen dann eigens getestet werden.

Werden die Ziele verfehlt: zuerst Ursache messen (Oberfläche oder Soloist?), dann Renderer wechseln (Slint
GPU ↔ Software, notfalls LVGL) oder als Ziel-Hardware den Radxa Zero 3W / Orange Pi Zero 2W mit 1–2 GB nehmen.

## 8. Stufen

**Stufe 0 – Grundlagen (kurz)**
- Repository, Projektgerüst (angelegt 20.12.2026).
- Build über **GitHub Actions**: baut bei jedem Push für den Pi (`aarch64`, Raspberry Pi OS Trixie), führt Tests und
  Display-Prüfung (6) aus. So braucht der PC kein Docker und keinen Cross-Compiler. Zum Entwickeln am PC: Rust
  (rustup) unter Windows, die Oberfläche läuft dort im Fenster.
- Installationsskript für die Test-Karte (Pakete, PipeWire, Autostart als systemd-Dienst).

### Updates
- **Während der Entwicklung:** Ein Skript am PC holt den fertigen Build von GitHub und spielt ihn per SSH auf die
  Test-Box (wie heute `tools/build-deploy.sh` im Fork).
- **Später, im Alltag:** Jede freigegebene Version wird ein **GitHub-Release** (ein fertiges Programm-Archiv). Die
  Box schaut regelmäßig nach, und die Eltern-Seite zeigt „Neue Version verfügbar → Installieren“. Das alte Programm
  bleibt als Rückfall liegen; startet die neue Version nicht, schaltet die Box selbst zurück.
- Damit die Box Releases ohne Anmeldung laden kann, muss das Repository dann **öffentlich** sein. Solange es privat
  ist, gehen Updates nur über das Skript am PC.

**Stufe 1 – Kern** → *danach Messung auf der Box, Entscheidung zur Hardware*
- Startseite, Player, Fortsetzen, Lautstärke.
- Schlaftimer, automatisches Ausschalten, Display aus (Ausschalten über die „Strom“-Schnittstelle, auf der Test-Box
  über den MupiHAT).
- Spotify über Soloist (+ Web API für Startposition), Podcasts, ARD Sounds.
- Medienliste vorerst als Datei (aus erfundenen Beispieldaten oder aus dem Import).

**Stufe 2 – Rund um die Box**
- Eltern-Webseite mit Anmeldung, Inhalte verwalten, Import aus MuPiBox-Backup.
- Hörschutz, Spielzeit, Ruhezeiten.
- MupiHAT, Tasten/Drehregler, WLAN, Updates, Backup/Restore.
- **Ab hier kann die Hörbox eine MuPiBox im Alltag ersetzen.**

**Stufe 3 – Fork-Funktionen**
- Suche am Display, Vorrat, Wunschliste mit Home Assistant, Entdecken, Playlists.
- Themes, Bluetooth, Hör-Verlauf, Offline-Folgen.

**Stufe 4 – Feinschliff**
- Sprachausgabe (falls der Zero es schafft), Handbuch, Soloist-Erneuerung automatisieren.
- Hardware-Bauanleitung für die neue Box (Stückliste, Gehäuse).

## 9. Risiken

| Risiko | Folge | Gegenmaßnahme |
|---|---|---|
| Soloist braucht auf 512 MB zu viel | Zero reicht nicht | Messung in Stufe 1; Ausweich-Hardware mit 1–2 GB |
| Soloist-Ablauf nach 90 Tagen | Spotify spielt plötzlich nicht | Erneuerung automatisieren oder rechtzeitig erinnern |
| Spotify-Regeln ab 07.01.2027 (u. a. „nicht für Kinder“, keine dauerhaften Katalogkopien) | gilt für jede Spotify-Box, auch die MuPiBox | Katalog nur kurz zwischenspeichern; Lage beobachten |
| Slint-Leistung auf dem Zero | ruckelige Oberfläche | Renderer wechseln oder LVGL |
| ARD ändert die GraphQL-Schnittstelle | ARD Sounds fällt aus | Fehler sauber abfangen; Podcasts per RSS als Rückfall, wo vorhanden |
| Umfang (mehrere Wochen) | lange ohne Nutzen | Ab Stufe 2 alltagstauglich; Fork läuft so lange weiter |

## 10. Offene Fragen

1. **Pi-Modell der Test-Box:** mit dem Befehl aus 7.2 auslesen.
2. **Display der neuen Box:** SPI 3,5″ oder HDMI 4,3–5″ (siehe 6a). Entscheidet sich nach der Messung in Stufe 1.
3. **Soloist-Erneuerung:** Darf und kann die Box neue Versionen selbst laden? (Nutzungsbedingungen prüfen.)

Geklärt am 20.12.2026: Radio kommt mit; Home Assistant bleibt; Telegram, MQTT und WLED entfallen; Test-Box hat
MupiHAT und Waveshare 4,3″ DSI (800×480), Bedienung nur über Touch und den Ein-/Aus-Taster.

## 11. Ordner und Repository

- **Name: ZePoBox** (entschieden 20.12.2026). Am 20.12.2026 weder im Web noch als GitHub-Repository gefunden; als
  Marke nicht geprüft (wichtig erst bei Veröffentlichung oder Verkauf). Kein „Spotify“, „Spo…“ oder „Soloist“ im
  Namen (Marken von Spotify).
- **Eigener Ordner** neben dem Fork: `Projekt - Mupibox\zepobox`, und **eigenes Git-Repository** `zepobox`. Der Neubau
  teilt keinen Code-Stand mit der MuPiBox; Teile werden gezielt übertragen (ARD, Spotify-Sperre, Suche).
- **GitHub privat** zum Start, spätestens zur Alltagstauglichkeit (Stufe 2) **öffentlich**, damit die Boxen Updates
  selbst laden können (siehe „Updates“ in 8). Öffentlich von Anfang an geht auch: Es kommen keine Namen, Passwörter
  oder Spotify-Daten ins Repository.
- Commits unter der anonymen GitHub-Adresse (`…@users.noreply.github.com`).
- Keine Namen der Kinder oder der Boxen im Repository.
- Dieser Bauplan liegt als `docs/bauplan.md` im Repository (verschoben am 20.12.2026).
