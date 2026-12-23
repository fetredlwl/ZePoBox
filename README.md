# ZePoBox

Eine Hörbox für Kinder: **Spotify, Podcasts, ARD Sounds und Online-Radio** auf einem kleinen Touch-Display.
Gebaut nach dem Vorbild der [MuPiBox](https://github.com/splitti/MuPiBox), aber so schlank, dass sie auf einem
Raspberry Pi Zero 2 W (oder einem vergleichbaren „Zero“-Board) läuft.

- Ein einziges Programm in Rust, Oberfläche mit [Slint](https://slint.dev) direkt auf dem Display, ohne Browser.
- Spotify über Spotify Soloist (offizieller Connect-Player), Podcasts, ARD Sounds und Radio über mpv.
- Eltern-Verwaltung als kleine Webseite, bedient am Handy.
- Schlaftimer, automatisches Ausschalten, Hörschutz, Bluetooth-Kopfhörer, Home-Assistant-Anbindung.

**Stand:** Stufe 1 und 2 fertig zum Testen auf der Box. Spielt Spotify, Podcasts, ARD Sounds und Radio;
Spielzeit (Tageslimits, Ruhezeiten, Sperrbildschirm), Schlaftimer, automatisches Ausschalten, Hörschutz; Einstellungen am Display (WLAN, Bluetooth, Kopfhörer) und die
Eltern-Seite im Aussehen der MuPiBox-App (mit Suche nach Podcasts, ARD-Sendungen und Radiosendern, dem Hör-Verlauf und 19 Themes für das Display); Home Assistant über die Integration „MuPiBox“ (gleiche Schnittstelle wie der Fork). Details: [docs/funktionsliste.md](docs/funktionsliste.md); was gegenüber der MuPiBox noch fehlt: [docs/fehlt-gegenueber-mupibox.md](docs/fehlt-gegenueber-mupibox.md).

## Ausprobieren

**Am PC** (mit [Rust](https://rustup.rs)): `cargo run` öffnet die Oberfläche im Fenster, mit erfundenen Beispielen
und Ersatz-Abspielern (kein Ton); die Eltern-Seite läuft auf http://localhost:8080 (der Anmelde-Link steht im
Protokoll). `cargo run -- --screenshots bilder` zeichnet alle Seiten als PNG.

**Auf einem Raspberry Pi**, z. B. auf einer zweiten SD-Karte: Schritt für Schritt in
[docs/sd-karte.md](docs/sd-karte.md). Am einfachsten mit dem fertigen Abbild `zepobox-sd-karte.img.xz` aus der
[Vorabversion „dev“](https://github.com/fetredlwl/ZePoBox/releases/tag/dev): im Raspberry Pi Imager unter
„Eigenes Image verwenden“ auf die Karte schreiben; die Box fragt beim ersten Start am Display nach dem WLAN.
Woher sie ihre Updates holt (stabil, Entwicklung, benannte Stände), steht in [docs/updates.md](docs/updates.md).
Oder auf Raspberry Pi OS Lite (Trixie, 64 Bit) installieren:

```
curl -fsSLO https://raw.githubusercontent.com/fetredlwl/ZePoBox/main/packaging/install.sh
sudo bash install.sh --display ws-43 --mupihat
```

`--display ws-43` schaltet das Waveshare 4,3″ DSI ein, `--mupihat` den MupiHAT. Mit `--import data.json`
übernimmt das Skript die Kacheln einer MuPiBox. Danach am Display lange auf das WLAN-Zeichen drücken,
„Eltern-WebApp“ antippen und den QR-Code mit dem Handy scannen: dort Spotify einrichten.

Der Plan steht in [docs/bauplan.md](docs/bauplan.md).

## Lizenz

Der Quellcode der ZePoBox steht unter der [MIT-Lizenz](LICENSE), wie die MuPiBox. Teile, die aus der MuPiBox
übernommen sind, tragen zusätzlich deren Hinweis „Copyright MuPiBox.de“ (ebenfalls MIT).

Die Oberfläche nutzt [Slint](https://slint.dev). Slint ist für Geräte wie diese Box unter der GPLv3 lizenziert.
Das fertige Programm für die Box (ZePoBox zusammen mit Slint) wird deshalb unter der **GPLv3** weitergegeben: Wer
es verändert weitergibt, muss den Quellcode offenlegen. Der eigene Code der ZePoBox bleibt davon unberührt MIT.

Spotify Soloist ist nicht Teil dieses Projekts. Die Box lädt ihn bei der Einrichtung direkt von Spotify.
