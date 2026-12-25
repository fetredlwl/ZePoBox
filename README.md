# ZePoBox

**Eine Hörbox, die Kinder selbst bedienen und Eltern vom Handy aus einrichten.**

Hörspiele und Musik von Spotify, Podcasts, ARD Sounds und Radio: Dein Kind sieht Cover, tippt eins an, und es
geht los. Was auf der Box ist, wie laut sie wird und wann Schluss ist, bestimmst du.

![Startseite der Box: ein großes Cover in der Mitte, darunter läuft gerade ein Hörspiel](docs/bilder/start.png)

Die ZePoBox ist ein Selbstbau-Projekt auf einem Raspberry Pi mit Touch-Display, nach dem Vorbild der
[MuPiBox](https://mupibox.de). Zum Einrichten schreibst du eine SD-Karte, steckst sie ein und folgst dem Display.
Du musst nichts programmieren und keine Befehle eintippen.

**[→ Zur Anleitung: von der leeren SD-Karte zum ersten Hörspiel](docs/anleitung.md)**

## Für dein Kind

| | |
|---|---|
| ![Player mit Cover, Pause, Titel vor und zurück, Lautstärke](docs/bilder/player.png) | ![Einfache Ansicht: ein großes Cover und zwei Pfeile](docs/bilder/einfach-start.png) |
| **Große Knöpfe, wenig Ablenkung.** Pause, vor, zurück, lauter, leiser. Wer mittendrin aufhört, hört später an derselben Stelle weiter. | **Einfache Ansicht** für Kinder, die noch nicht lesen: große Bilder, kaum Text, und die Box liest Namen auf Wunsch vor. |
| ![Sperrbildschirm mit schlafendem Maskottchen](docs/bilder/spielzeit.png) | ![Dieselbe Startseite in einem anderen Farbdesign](docs/bilder/farben.png) |
| **Ein freundliches Ende.** Ist die Hörzeit um, schläft das Maskottchen. Auf Wunsch spielt der Titel vorher noch zu Ende. | **19 Farben** zur Auswahl. Ein Tipp in der Eltern-App, und das Display sieht anders aus. |

## Für dich

Die Eltern-App läuft auf der Box selbst. Du scannst einen QR-Code am Display und bist drin, ganz ohne App-Store und
ohne neues Benutzerkonto.

| | | |
|---|---|---|
| ![Eltern-App: Startseite](docs/bilder/app-start.png) | ![Eltern-App: Spielzeit](docs/bilder/app-spielzeit.png) | ![Eltern-App: Bibliothek](docs/bilder/app-bibliothek.png) |
| **Start:** sehen, was läuft, leiser stellen, Schlaftimer setzen | **Spielzeit:** Tageslimits, Ruhezeiten, Hör-Verlauf | **Bibliothek:** Hörspiele, Podcasts und Radio hinzufügen |

Außerdem dabei:

- **Hörschutz:** eine Höchstlautstärke, auf Wunsch eine eigene für Bluetooth-Kopfhörer.
- **Neues kommt von selbst:** Podcast-Folgen, Alben abonnierter Künstler und Playlists aus deinem Spotify-Konto.
- **Hören ohne WLAN:** Podcast-Folgen auf der Box speichern, zum Beispiel für den Urlaub. (Spotify erlaubt das nicht.)
- **Suchen und wünschen:** Wenn du es einschaltest, sucht dein Kind selbst. Wünsche aus Spotify gibst du erst frei.
- **Home Assistant:** Anzeigen und Steuern über die Integration „MuPiBox“.

## Was du brauchst

Das fertige Abbild für die SD-Karte ist genau für diese Bauteile eingerichtet. Mit ihnen läuft die erste Box:

| Teil | Wofür |
|---|---|
| Raspberry Pi 3 B+ mit Netzteil | der Rechner in der Box |
| Waveshare 4,3″ Touch-Display (DSI, 800 × 480) | Anzeige und Bedienung |
| MuPiHAT mit Lautsprecher und Taster | Ton, Ein- und Ausschalten |
| microSD-Karte, mindestens 8 GB | darauf kommt die ZePoBox |

Dazu ein WLAN, ein Handy und für den Anfang ein PC mit Kartenleser. Es sind dieselben Teile wie in vielen
MuPiBoxen. Hast du so eine, brauchst du nur eine zweite SD-Karte.

**Spotify** ist freiwillig und braucht ein Konto mit **Premium**. Podcasts, ARD Sounds (früher ARD Audiothek) und
Radio gehen ohne Konto.

<details>
<summary>Geht es auch mit einem anderen Raspberry Pi oder Display?</summary>

Noch nicht ohne Bastelei. Der kleine Pi Zero 2 W ist das Ziel, dem die ZePoBox ihren Namen verdankt (**Ze**ro,
**Po**dcasts, **Box**), aber er ist noch nicht erprobt: Er hat wenig Arbeitsspeicher und keinen Anschluss für das
Display oben. Für den Raspberry Pi 4 und 5 und andere Displays gibt es noch keine fertige Einstellung.
Wenn du es trotzdem probieren möchtest: [Installation per SSH](docs/sd-karte.md).

</details>

## So kommt sie auf die Box

1. **Laden:** [zepobox-sd-karte.img.xz](https://github.com/fetredlwl/ZePoBox/releases/download/dev/zepobox-sd-karte.img.xz)
   (etwa 700 MB).
2. **Schreiben:** mit dem [Raspberry Pi Imager](https://www.raspberrypi.com/software/) auf die SD-Karte.
3. **Einstecken und einschalten:** Das Display fragt nach WLAN und Namen und zeigt dann einen QR-Code.
4. **Am Handy weiter:** Spotify verbinden, die ersten Hörspiele aussuchen, fertig.

Plane etwa eine Dreiviertelstunde ein, das meiste davon ist Warten. Jeder Schritt steht mit Bildern in der
**[Anleitung](docs/anleitung.md)**.

## Du hast schon eine MuPiBox?

Dann probiere die ZePoBox auf einer **zweiten SD-Karte** aus. Deine MuPiBox bleibt vollständig auf ihrer eigenen Karte.
Gefällt dir die ZePoBox nicht oder möchte dein Kind heute lieber die alte: ausschalten, Karten tauschen, einschalten.

Hörspiele und Einstellungen kannst du mitnehmen, und zwar in beide Richtungen.
[So geht der Umzug](docs/anleitung.md#von-der-mupibox-zur-zepobox-und-zurück)

## Wie weit ist das Projekt?

Die ZePoBox läuft und wird fast täglich verbessert. Du solltest aber wissen, worauf du dich einlässt:

- Es gibt bisher nur **Entwicklungsversionen**, noch keine als „stabil“ freigegebene. Ab und zu klemmt etwas. Startet
  eine neue Version nicht, holt die Box die vorige von selbst zurück.
- Vieles ist am PC geprüft, aber noch nicht lange im Alltag. Neu und wenig erprobt sind vor allem der Umzug von
  und zur MuPiBox und die Kopplung mit Home Assistant.
- Oberfläche, Stimme und Anleitung gibt es nur auf **Deutsch**.
- Nicht dabei sind eigene MP3-Dateien, TIDAL, Telegram und Akkubetrieb mit Anzeige. Brauchst du etwas davon, ist die
  MuPiBox die bessere Wahl. [Der ganze Vergleich](docs/fehlt-gegenueber-mupibox.md)

## Was die Box über euch weiß

Bibliothek, Einstellungen und Hör-Verlauf bleiben auf der Box. Es gibt keine Werbung und keine Nutzungsstatistik, und
die Eltern-App antwortet nur Geräten im Heimnetz. Nach außen geht, was ein Dienst für seine Aufgabe braucht: an Spotify,
was abgespielt wird, an die Suche der Suchbegriff, an Google der Text einer gesprochenen Ansage.

Damit Fehler auffallen, kann die Box **anonyme Fehlerberichte** senden: verschlüsselt, ohne Namen und ohne Gehörtes. Das
ist ab Werk eingeschaltet. Bei der Einrichtung fragt dich die Eltern-App danach, abschalten kannst du es jederzeit unter
**Einstellungen › Problem melden**.

## Hilfe und Rückmeldung

Schau zuerst unter [Wenn etwas nicht klappt](docs/anleitung.md#wenn-etwas-nicht-klappt). Auch die Eltern-App hat ein
Handbuch mit Suche. Bleibt etwas offen, schreib ein [Issue](https://github.com/fetredlwl/ZePoBox/issues): was du gemacht
hast, was passiert ist und welche Version läuft (**Einstellungen › Name & Speicher**).

## Für Entwickler

Ein Programm in Rust, die Oberfläche mit [Slint](https://slint.dev) direkt auf dem Display, ohne Browser. Spotify spielt
über den offiziellen Player Spotify Soloist, alles andere über mpv.

Mit [Rust](https://rustup.rs) läuft die Box auch am PC, mit erfundenen Hörspielen und ohne Ton:

```
cargo run
```

Das Display öffnet sich als Fenster, die Eltern-App unter http://localhost:8080. Der Link zum Anmelden steht im
Protokoll. `cargo run -- --screenshots bilder` zeichnet alle Display-Seiten als PNG.

Unter Linux geht das etwas anders. Das steht zusammen mit Aufbau, Tests und dem Weg zu deiner ersten Änderung im
**[Handbuch für Entwickler](docs/entwickler.md)**.

## Alle Dokumente auf einen Blick

**Einrichten und benutzen**

| Dokument | Inhalt |
|---|---|
| [Anleitung](docs/anleitung.md) | von der leeren SD-Karte bis zum ersten Hörspiel, Alltag, Umzug, Hilfe bei Problemen |
| [Updates](docs/updates.md) | stabile Versionen und Entwicklungsversionen, SD-Karten nur mit stabilen Versionen |
| [Vergleich mit der MuPiBox](docs/fehlt-gegenueber-mupibox.md) | was der ZePoBox noch fehlt |
| [Funktionsliste](docs/funktionsliste.md) | was die Box kann und wodurch es geprüft ist |
| [Installation per SSH](docs/sd-karte.md) | für Fortgeschrittene: eigenes Raspberry Pi OS als Grundlage, dazu eine Testliste |

**Entwickeln**

| Dokument | Inhalt | Status |
|---|---|---|
| [Handbuch für Entwickler](docs/entwickler.md) | Aufbau mit Diagrammen, Einrichten, Prüfen, Mitmachen | aktueller Stand |
| [Testkonzept](docs/testkonzept.md) | was bei jedem Bau geprüft wird | aktueller Stand |
| [Diagnose](docs/diagnose-konzept.md) | was in einem Fehlerbericht steht und was nie | gebaut, kleine Teile noch Plan |
| [Selbsttest](docs/poweruser-konzept.md) | wie sich die Box des Entwicklers selbst prüft | gebaut, auf einer echten Box noch nicht gelaufen |
| [Bauplan](docs/bauplan.md) | Entscheidungen vom Anfang und ihre Gründe | Plan vom 20.12.2026, nicht überall aktuell |

## Lizenz

Der eigene Code steht unter der [MIT-Lizenz](LICENSE), wie die MuPiBox. Teile, die aus der MuPiBox stammen, tragen
zusätzlich deren Hinweis „Copyright MuPiBox.de“ (ebenfalls MIT).

Das fertige Programm für die Box enthält Slint, das für solche Geräte unter der GPLv3 steht. Deshalb wird es unter der
**GPLv3** weitergegeben: Wer es verändert weitergibt, muss den Quellcode offenlegen.

Spotify Soloist gehört nicht zu diesem Projekt. Die Box lädt ihn bei der Einrichtung direkt von Spotify. Die ZePoBox ist
unabhängig und nicht mit Spotify, der ARD oder den anderen genannten Anbietern verbunden.

## Danke, MuPiBox!

Die Idee, das Aussehen und ganz viel Herzblut stammen vom Team der [MuPiBox](https://github.com/splitti/MuPiBox). Ihm
gebührt die Anerkennung, ohne die MuPiBox gäbe es diese Box nicht. Die ZePoBox ist nur mein privates Bastelprojekt.

Möchtest du etwas spenden? Dann bitte [dort](https://mupibox.de/spenden/). Auch die Community ist bei der MuPiBox zu
Hause: auf [mupibox.de](https://mupibox.de) und im [Discord](https://discord.gg/4EjCgpCbbe). Nur Fragen zur ZePoBox stell
bitte [hier](https://github.com/fetredlwl/ZePoBox/issues), denn das Team betreut sie nicht.
