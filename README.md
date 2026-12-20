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

Der Quellcode der ZePoBox steht unter der [MIT-Lizenz](LICENSE), wie die MuPiBox. Teile, die aus der MuPiBox
übernommen sind, tragen zusätzlich deren Hinweis „Copyright MuPiBox.de“ (ebenfalls MIT).

Die Oberfläche nutzt [Slint](https://slint.dev). Slint ist für Geräte wie diese Box unter der GPLv3 lizenziert.
Das fertige Programm für die Box (ZePoBox zusammen mit Slint) wird deshalb unter der **GPLv3** weitergegeben: Wer
es verändert weitergibt, muss den Quellcode offenlegen. Der eigene Code der ZePoBox bleibt davon unberührt MIT.

Spotify Soloist ist nicht Teil dieses Projekts. Die Box lädt ihn bei der Einrichtung direkt von Spotify.
