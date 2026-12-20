# ZePoBox

Eine Hörbox für Kinder: **Spotify, Podcasts, ARD Sounds und Online-Radio** auf einem kleinen Touch-Display.
Gebaut nach dem Vorbild der [MuPiBox](https://github.com/splitti/MuPiBox), aber so schlank, dass sie auf einem
Raspberry Pi Zero 2 W (oder einem vergleichbaren „Zero“-Board) läuft.

- Ein einziges Programm in Rust, Oberfläche mit [Slint](https://slint.dev) direkt auf dem Display, ohne Browser.
- Spotify über Spotify Soloist (offizieller Connect-Player), Podcasts, ARD Sounds und Radio über mpv.
- Eltern-Verwaltung als kleine Webseite, bedient am Handy.
- Schlaftimer, automatisches Ausschalten, Hörschutz, Bluetooth-Kopfhörer, Home-Assistant-Anbindung.

**Stand:** Stufe 0 (Grundlagen). Noch nicht benutzbar.

Der Plan steht in [docs/bauplan.md](docs/bauplan.md).

## Lizenz

GPL-3.0-only (die Lizenzdatei folgt).
