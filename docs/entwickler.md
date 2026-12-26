# Handbuch für Entwickler

**Status: aktueller Stand** (25.12.2026)

Du möchtest verstehen, wie die ZePoBox gebaut ist, oder etwas daran ändern? Dann bist du hier richtig. Eine Box brauchst
du dafür nicht: Das ganze Programm läuft auch am PC, mit erfundenen Hörspielen und ohne Ton.

**Auf dieser Seite**

1. [In zehn Minuten zur ersten Änderung](#1-in-zehn-minuten-zur-ersten-änderung)
2. [Wie alles zusammenhängt](#2-wie-alles-zusammenhängt)
3. [Was liegt wo?](#3-was-liegt-wo)
4. [Wo ändere ich was?](#4-wo-ändere-ich-was)
5. [Prüfen](#5-prüfen)
6. [Fehler suchen](#6-fehler-suchen)
7. [Vom Push bis auf die Box](#7-vom-push-bis-auf-die-box)
8. [Eine Änderung einreichen](#8-eine-änderung-einreichen)

## 1. In zehn Minuten zur ersten Änderung

Gemeint ist deine Zeit. Der allererste Bau übersetzt alle Bibliotheken und dauert je nach Rechner deutlich länger,
danach geht es schnell.

**Du brauchst** [Git](https://git-scm.com) und ein aktuelles [Rust](https://rustup.rs). Unter Windows fragt der
Rust-Installer nach den „C++ Build Tools“ von Microsoft: ja sagen. Für den Browser-Test kommt später
[Node.js](https://nodejs.org) dazu.

### Windows und macOS

```
git clone https://github.com/fetredlwl/ZePoBox.git
cd ZePoBox
cargo run
```

Das Display der Box geht als Fenster auf. Die Eltern-App läuft unter http://localhost:8080. Zum Anmelden steht im
Protokoll ein Link mit `#login=…`; er gilt drei Minuten und nur einmal. Abgelaufen? Programm neu starten.

Alles, was du dabei einstellst, landet im Ordner `dev-data`. Löschst du ihn, beginnst du mit einer frischen Box.

### Linux

Unter Linux hält sich das Programm für eine echte Box: Es zeichnet ohne Desktop direkt auf den Bildschirm. Am Linux-PC
startest du es deshalb ohne Display und siehst dir die Eltern-App im Browser an. Zuerst die Pakete (Debian, Ubuntu):

```
sudo apt-get install pkg-config libinput-dev libudev-dev libxkbcommon-dev libgbm-dev libssl-dev libfontconfig-dev fonts-dejavu-core
```

Dann eine Datei `dev-data/config.toml` anlegen:

```toml
simulate = true
data_dir = "dev-data"
cache_dir = "dev-data/cache"
runtime_dir = "dev-data/run"
media_file = "fixtures/media.json"

[spotify]
auto_update = false

[power]
kind = "simulated"

[web]
port = 8080
https_port = 8444
```

```
cargo run -- --ohne-display dev-data/config.toml
```

Die Seiten des Displays bekommst du als Bilder, siehe nächster Abschnitt.

### Das Display als Bilder

```
cargo run -- --screenshots screenshots
```

Das zeichnet jede Seite in 800×480 und 1024×600 als PNG in den Ordner `screenshots`. Mit einem Teil des Namens
dahinter (`--screenshots screenshots player`) entstehen nur die passenden. So siehst du nach einer Änderung sofort, ob
irgendwo etwas verrutscht ist.

## 2. Wie alles zusammenhängt

Die ZePoBox ist **ein einziges Programm**. Es zeichnet das Display, liefert die Eltern-App aus und steuert die beiden
Abspieler. Einen Browser auf der Box gibt es nicht, deshalb kommt sie mit wenig Speicher aus.

```mermaid
flowchart LR
    kind(["Kind"])
    eltern(["Eltern am Handy"])
    haus(["Home Assistant"])

    subgraph box["Das Programm zepobox"]
        ui["Oberfläche am Display<br/>ui/app.slint, src/ui.rs"]
        web["Eltern-App<br/>src/web.rs, web/"]
        ha["Schnittstelle<br/>src/ha/"]
        kern["Kern<br/>src/app.rs"]
    end

    ton["Abspieler<br/>Soloist und mpv"]
    daten[("Dateien auf der Karte<br/>Bibliothek, Einstellungen")]

    kind --> ui
    eltern --> web
    haus --> ha
    ui <-->|"Command / UiMsg"| kern
    web <-->|"Remote / Snapshot"| kern
    ha <-->|"Remote / Snapshot"| kern
    kern <-->|"Befehl / EngineEvent"| ton
    kern <--> daten
```

**Der Kern entscheidet, alle anderen fragen ihn.** Tippt ein Kind auf „Pause“, schickt die Oberfläche einen `Command`.
Drücken die Eltern am Handy auf „Pause“, schickt die Eltern-App ein `Remote`. Beides landet beim Kern, und nur er spricht
mit dem Abspieler. So kann es keine zwei Meinungen darüber geben, was gerade läuft.

Zurück geht es genauso geordnet: Der Kern schickt der Oberfläche fertige Anzeigedaten (`UiMsg`) und legt für Eltern-App
und Home Assistant nach jeder Änderung einen `Snapshot` ab, den sie nur lesen.

Bibliothek und Einstellungen ändert die Eltern-App direkt in den Dateien und sagt dem Kern danach Bescheid.

Die Oberfläche läuft im Haupt-Thread, alles andere in [tokio](https://tokio.rs). Was dauert, etwa Netz oder Dateien,
gehört nie in den Oberflächen-Thread: Sonst ruckelt das Display.

### Der Weg des Tons

```mermaid
flowchart LR
    kachel["Kachel angetippt"] --> kern["Kern<br/>src/app.rs"]
    kern -->|Spotify| soloist["Spotify Soloist<br/>src/soloist.rs"]
    kern -->|"Podcast, ARD, Radio"| mpv["mpv<br/>src/mpv.rs"]
    kern -->|Ansage| sprache["eigenes mpv<br/>src/sprache.rs"]
    soloist --> pipewire["PipeWire<br/>eine Lautstärke für alles<br/>src/system.rs"]
    mpv --> pipewire
    sprache --> pipewire
    pipewire --> laut["Lautsprecher"]
    pipewire --> kopf["Bluetooth-Kopfhörer"]
```

- **Soloist** ist der offizielle Player von Spotify. Die Box lädt ihn selbst dort herunter, weitergeben dürfen wir ihn
  nicht. Jede Fassung läuft nur 90 Tage, darum holt die Box rechtzeitig eine neue. Gesteuert wird er über WebSocket.
- **mpv** spielt alles, was eine normale Adresse im Internet hat. Gesteuert wird es über einen lokalen Socket.
- **Die Lautstärke** stellt die Box nur an einer Stelle, am Ausgang von PipeWire. Deshalb gilt der Hörschutz für jede
  Quelle.
- **Am PC** springt `src/sim.rs` ein: ein Abspieler, der nur so tut, als ob.

## 3. Was liegt wo?

| Ordner | Inhalt |
|---|---|
| `src/` | das Programm in Rust. Jede Datei beginnt mit ein paar Sätzen, wofür sie da ist |
| `ui/` | das Display in [Slint](https://slint.dev): `app.slint`, dazu Schriften und Bilder der Themes |
| `web/` | die Eltern-App: HTML, CSS und JavaScript ohne Framework und ohne eigenen Bauschritt |
| `packaging/` | alles, was auf der Box um das Programm herum liegt: Installation, Updates, Dienste, SD-Karten-Abbild |
| `fixtures/` | erfundene Hörspiele und Podcasts zum Entwickeln und Testen |
| `tests/` | Browser-Tests (`e2e/`), Tests der Shell-Skripte, Prüfung der Funktionsliste |
| `tools/` | Hilfsprogramme für den PC |
| `server/` | Empfang der verschlüsselten Fehlerberichte |
| `docs/` | diese Dokumente |

Die wichtigsten Teile von `src/`:

| Bereich | Dateien |
|---|---|
| Start und Kern | `main.rs` setzt alles zusammen, `app.rs` und `app/` halten den Zustand und reagieren; `absturz.rs` startet nach einem Absturz neu |
| Schäden an der Karte | `schaden.rs` prüft die Dateien beim Start, `kopien.rs` hält Kopien von gestern und letzter Woche |
| Display | `ui.rs` (Brücke zu Slint), `themes.rs`, `covers.rs`, `shots.rs` (Bilder zum Prüfen) |
| Abspielen | `player.rs` (gemeinsame Sprache der Abspieler), `soloist.rs`, `mpv.rs`, `sim.rs`, `sprache.rs` |
| Inhalte | `media.rs` (Bibliothek), `episodes.rs` (Folgen), `offline.rs`, `search.rs`, `spotify_*.rs` |
| Eltern-App | `web.rs` und `web/`, `auth.rs` (Anmeldung), `https.rs` |
| Regeln der Eltern | `playtime.rs`, `suche.rs` (Suche und Wünsche des Kindes) |
| Gerät | `net.rs` (WLAN), `bt.rs` (Bluetooth), `system.rs` (Lautstärke, Strom, Licht), `led.rs` |
| Einstellungen | `config.rs`, `state.rs` (was die Box sich merkt) |
| MuPiBox | `mupibox.rs`, `import.rs` |
| Fehlerberichte | `diagnose/` |
| Home Assistant | `ha/` |

Auf der Box liegt das Programm in `/opt/zepobox`, seine Daten in `/var/lib/zepobox` und die Grundeinstellungen in
`/etc/zepobox`. Es läuft als eigener Benutzer `zepobox` und darf nur in seine eigenen Ordner schreiben.

## 4. Wo ändere ich was?

| Du möchtest … | Dann schau hier |
|---|---|
| das Aussehen des Displays ändern | `ui/app.slint`, danach die Bilder ansehen |
| einen neuen Knopf am Display | `ui/app.slint`, ein `Command` in `src/ui.rs`, die Reaktion in `src/app.rs` |
| eine neue Seite am Display | zusätzlich in `src/shots.rs` eintragen, damit sie mitgeprüft wird |
| eine neue Seite der Eltern-App | Eintrag in `PAGES` in `web/app.js`; der Browser-Test öffnet sie dann von selbst |
| eine neue Adresse der Eltern-App | Route in `src/web.rs`, mit Tests für „nicht angemeldet“ und „falsche Eingabe“ |
| eine neue Einstellung | `src/config.rs`, dazu Eltern-App und Kern |
| eine neue Quelle zum Hören | `Source` in `src/media.rs`; der Compiler zeigt dir, wo sie noch fehlt |
| ein neues Paket oder einen Dienst auf der Box | `packaging/install.sh` |

Die Dateien aus `web/` stecken im Programm. Nach einer Änderung dort also neu starten (`cargo run`) und die Seite im
Browser neu laden.

**So ist der Code geschrieben**

- Kommentare, Meldungen und viele Namen sind deutsch. Texte für Eltern und Kinder sind kurz und ohne Fachwörter.
- Ein Kommentar erklärt das **Warum**, am besten mit Datum, wenn eine Rückmeldung dahintersteckt.
- Bitte **kein `cargo fmt` über das ganze Projekt**. Der Bestand ist noch nicht einheitlich formatiert, und deine
  eigentliche Änderung ginge in Hunderten Zeilen unter.

## 5. Prüfen

Für die meisten Änderungen genügen diese drei Befehle:

```
cargo clippy --all-targets -- -D warnings
cargo test
node tests/uebersicht.mjs
```

Der dritte achtet darauf, dass jede fertige Funktion in der [Funktionsliste](funktionsliste.md) einen Test nennt, und
jede Adresse und jeder Display-Befehl in einem Test vorkommt. Nur einen Test laufen lassen: `cargo test name_des_tests`.

Hast du die Eltern-App geändert, kommt der **Browser-Test** dazu. Er braucht Node.js und eine Bash; unter Windows ist sie
bei Git dabei (Git Bash). Einmal einrichten:

```
cd tests/e2e
npm ci
npx playwright install chromium
cd ../..
```

Dann in der Bash:

```
cargo build
bash tests/e2e/lauf.sh ./target/debug/zepobox
```

Unter Windows heißt das Programm am Ende `zepobox.exe`. Mit `NUR=eltern.mjs` davor läuft nur dieses eine Skript.

Was auf welcher Ebene geprüft wird und was nur ein Mensch vor einer echten Box prüfen kann, steht im
[Testkonzept](testkonzept.md). Zwei Regeln daraus sind besonders wichtig:

- **Ein Fehler wird zuerst ein Test.** Erst zeigt ein Test den Fehler, dann kommt die Korrektur.
- **Nur erfundene Daten.** Keine echten Namen, Zugangsdaten oder Playlists, weder in Tests noch in Bildern.

## 6. Fehler suchen

**Am PC** steht das Protokoll dort, wo du das Programm gestartet hast. Ausführlicher wird es mit der
Umgebungsvariablen `RUST_LOG`:

| Wo | Befehl |
|---|---|
| PowerShell | `$env:RUST_LOG = "info,zepobox=debug"; cargo run` |
| Bash | `RUST_LOG=info,zepobox=debug cargo run` |

**Auf der Box** zeigt die Eltern-App unter **Einstellungen › Protokolle** dasselbe. Mit SSH geht auch:

```
journalctl -u zepobox -f
```

Bleibt das Display dunkel oder flackert es, hilft [die SSH-Seite](sd-karte.md) weiter. Wie Fehlerberichte entstehen und
was nie darin steht, erklärt das [Diagnose-Konzept](diagnose-konzept.md).

> **Vorsicht mit Protokollen:** Darin können der Name der Box und Adressen stehen. Schau sie durch, bevor du sie in ein
> öffentliches Issue kopierst.

## 7. Vom Push bis auf die Box

Jede Änderung auf `main` baut GitHub auf einem ARM-Rechner und prüft sie. Nur wenn alles besteht, wird das neue Paket als
Entwicklungsversion veröffentlicht. Reine Textänderungen starten keinen Bau. Der Ablauf steht in
[`build.yml`](../.github/workflows/build.yml), die Kanäle und das Veröffentlichen einer Version in [Updates](updates.md).

Auf der Box übernimmt dann `packaging/update.sh`:

```mermaid
flowchart TB
    start(["Eltern tippen auf Aktualisieren"]) --> laden["Paket des gewählten Kanals laden"]
    laden --> heil{"Vollständig und erlaubt?"}
    heil -->|nein| bleibt["Es bleibt alles, wie es ist"]
    heil -->|ja| merken["Bisheriges Programm aufheben"]
    merken --> ein["Neue Version einspielen"]
    ein --> klappt{"Einspielen geklappt?"}
    klappt -->|nein| zurueck["Bisheriges Programm wieder einsetzen"]
    klappt -->|ja| boot{"Boot-Einstellungen geändert?"}
    boot -->|ja| neustart["Die ganze Box startet neu"]
    boot -->|nein| laeuft{"Läuft sie stabil?"}
    laeuft -->|ja| fertig(["Fertig"])
    laeuft -->|nein| zurueck
```

„Stabil“ heißt: Die Box antwortet und läuft danach 20 Sekunden ohne Neustart. Dafür hat sie rund zwei Minuten Zeit.

**Eine Lücke solltest du kennen:** Ändert ein Update die Boot-Einstellungen, startet die ganze Box neu, und die Prüfung
danach entfällt. Von selbst zurück geht es in diesem Fall nicht. Änderungen an diesem Teil von `install.sh` gehören
deshalb immer zuerst auf eine echte Box.

## 8. Eine Änderung einreichen

1. Bei etwas Größerem vorher ein [Issue](https://github.com/fetredlwl/ZePoBox/issues) aufmachen. Das erspart dir Arbeit
   an etwas, das schon jemand baut oder das bewusst fehlt. Was bewusst anders ist als bei der MuPiBox, steht im
   [Vergleich](fehlt-gegenueber-mupibox.md).
2. Repository forken und einen Branch von `main` anlegen.
3. Ändern, dazu einen Test. Neue Funktion: eine Zeile in der [Funktionsliste](funktionsliste.md) mit dem Namen des Tests.
4. Die drei Befehle aus [Prüfen](#5-prüfen) laufen lassen.
5. Pull Request öffnen: Was ändert sich für Kind oder Eltern? Wie hast du es geprüft? Bei Änderungen am Aussehen hilft
   ein Bild vorher und nachher, natürlich mit erfundenen Daten.

GitHub baut und prüft den Pull Request genauso wie `main`, veröffentlicht daraus aber nichts. Auf eine Box kommt deine
Änderung erst, wenn sie übernommen ist.

Eine kurze Liste, woran eine gute Änderung zu erkennen ist: Sie macht die Box **einfacher, leichter zu bedienen oder
stabiler**, sie läuft auch auf einem kleinen Raspberry Pi, und sie schickt nichts über die Familie ins Internet.

Mit deinem Beitrag stellst du ihn unter die [MIT-Lizenz](../LICENSE) des Projekts.
