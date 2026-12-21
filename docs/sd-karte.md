# ZePoBox auf einer SD-Karte testen (Raspberry Pi 3 B+)

Diese Anleitung bringt die ZePoBox auf eine **zweite SD-Karte**. Die Karte mit der MuPiBox bleibt, wie sie ist:
zum Zurückwechseln einfach die Karten wieder tauschen.

Du brauchst:

- eine freie microSD-Karte (mindestens 8 GB; alles darauf wird gelöscht),
- einen PC mit SD-Kartenleser und dem [Raspberry Pi Imager](https://www.raspberrypi.com/software/),
- das WLAN-Passwort,
- das Spotify-Konto der Box (mit Premium) und ein Handy im selben WLAN,
- etwa 30 Minuten, in denen niemand mit der Box hören möchte.

> **Vorher prüfen:** Auf GitHub unter **Actions** muss der letzte Lauf grün sein. Erst dann gibt es das fertige Paket,
> das die Installation lädt: <https://github.com/fetredlwl/ZePoBox/releases/tag/dev>

## 1. Kacheln der MuPiBox sichern (freiwillig, empfohlen)

So erscheinen auf der ZePoBox gleich dieselben Hörspiele wie auf der MuPiBox. Die MuPiBox läuft dafür noch mit ihrer
alten Karte. In PowerShell am PC:

```powershell
scp dietpi@mupibox.local:/home/dietpi/.mupibox/Sonos-Kids-Controller-master/server/config/data.json data.json
```

(`mupibox.local` ist der Name der MuPiBox im Netz; hat deine einen anderen, diesen nehmen oder die IP-Adresse.)
Die Datei `data.json` liegt danach im aktuellen Ordner und bleibt auf deinem PC.

## 2. Karte beschreiben

1. Raspberry Pi Imager starten.
2. **Gerät:** Raspberry Pi 3. **Betriebssystem:** *Raspberry Pi OS (other)* › **Raspberry Pi OS Lite (64-bit)**.
   **Speicher:** die neue SD-Karte.
3. Bei der Frage nach eigenen Einstellungen **„Einstellungen bearbeiten“**:
   - Hostname: `zepobox`
   - Benutzername und Passwort: frei wählen (z. B. Benutzer `pi`) und merken
   - WLAN: Name und Passwort deines WLANs, Land **DE**
   - Zeitzone `Europe/Berlin`, Tastatur `de`
   - Reiter **Dienste**: **SSH aktivieren** (mit Passwort)
4. Schreiben lassen, Karte auswerfen.

## 3. Karten tauschen

1. MuPiBox ausschalten (in ihren Einstellungen **Ausschalten**), warten, bis sie aus ist, Strom abziehen.
2. MuPiBox-Karte herausnehmen und **gut beschriftet beiseitelegen**.
3. Neue Karte einstecken, Strom an. Der erste Start dauert 2–3 Minuten; das Display bleibt dabei schwarz oder zeigt
   Text, das ist normal.

## 4. ZePoBox installieren

In PowerShell am PC (Benutzer aus Schritt 2):

```powershell
ssh pi@zepobox.local
```

Beim ersten Mal die Frage nach dem Schlüssel mit `yes` beantworten, dann das Passwort eingeben.

**Mit den Kacheln aus Schritt 1:** in einem **zweiten** PowerShell-Fenster die Datei auf die Box kopieren:

```powershell
scp data.json pi@zepobox.local:
```

Dann im SSH-Fenster:

```bash
curl -fsSLO https://raw.githubusercontent.com/fetredlwl/ZePoBox/main/packaging/install.sh
sudo bash install.sh --display ws-43 --mupihat --import ~/data.json
```

Ohne Kacheln aus der MuPiBox fällt `--import ~/data.json` weg. `--display ws-43` steht für das Waveshare
4,3″-Display, `--mupihat` für den MupiHAT (Verstärker und Ein-/Aus-Taster).

Das Skript lädt Pakete und die ZePoBox (5–15 Minuten). Am Ende steht entweder

- **„Fertig. ZePoBox läuft.“** – oder
- **„… bitte neu starten (sudo reboot)“** – beim ersten Mal üblich, weil es Display und MupiHAT einschaltet.
  Dann `sudo reboot` eingeben.

Danach zeigt das Display die ZePoBox-Startseite.

## 5. Einrichtungsassistent, Eltern-Seite und Spotify

Eine neue Box zeigt am Display den **Einrichtungsassistenten**: Willkommen, WLAN (schon verbunden, wenn das WLAN im
Imager eingetragen war; sonst von Hand wählen oder **„WPS-Taste“** antippen und am Router die WPS-Taste drücken),
Name der Box, Update, dann **„Spotify und Hörspiele“** mit einem QR-Code für das Handy: Spotify und die ersten
Hörspiele richtet man am Handy ein. (Eine Box, die schon vorher lief,
zeigt ihn nicht.)

1. Den QR-Code mit dem Handy scannen (ohne QR-Scanner: die Adresse darunter im Browser öffnen und den Code
   eingeben). Das Handy ist jetzt angemeldet (180 Tage) und landet in „Box einrichten“.
   Der QR-Code erneuert sich am Display von selbst, bis ein Handy ihn benutzt hat.
2. Auf dem Handy **„Spotify verbinden“** antippen und den drei Schritten folgen:
   Schlüssel bei Spotify holen (mit dem Konto **der Box** anmelden), einfügen, dann in der Spotify-App das Gerät
   **„ZePoBox“** (bzw. den gewählten Namen) wählen und kurz etwas abspielen. Die Seite wird grün, sobald es geklappt hat.
3. **„Hörspiele und Musik auf die Box“**: Anleitung je Quelle mit „Link einfügen“; dort lassen sich auch die Kacheln
   der MuPiBox übernehmen (die `data.json` aus Schritt 1 auswählen).
4. Freiwillig: ein Passwort setzen, dann geht die Eltern-Seite auch am PC: `http://zepobox.local`.
5. **„Einrichtung abschließen“**: das Display zeigt „Fertig!“ und, wie man später wieder auf die Eltern-Seite kommt.

Den Namen der Box ändert man später auf der Eltern-Seite unter **Einstellungen › Über die Box** (die Box startet dafür
kurz neu).

Später öffnet sich die Eltern-Seite am Display so: **3 Sekunden lang auf das WLAN-Zeichen** oben rechts drücken ›
**Eltern-WebApp** › QR-Code scannen.

## 6. Was du testen kannst

| Bereich | So geht's |
|---|---|
| Hörspiel, Podcast, Radio | Cover antippen; im Player Pause, leiser/lauter, Titel vor/zurück, spulen |
| Weiterhören | Hörspiel stoppen, später wieder antippen: es geht an derselben Stelle weiter |
| Schlaftimer | Eltern-Seite › Start › z. B. „15 min“; die Box wird am Ende leiser und geht aus |
| Tageslimit | Eltern-Seite › Spielzeit › Tageslimits aktiv, heutigen Tag antippen, z. B. 2 min; nach 2 Minuten Hören spielt der Titel zu Ende, dann zeigt das Display „Heute war genug Musik“. „+ Bonus-Zeit“ gibt wieder frei |
| Suchen und hinzufügen | Eltern-Seite › Bibliothek › Hinzufügen › Reiter „Radio“, z. B. „Kinderradio“ suchen, Treffer antippen, „Hinzufügen“; am Display unter „Sonstiges“ antippen |
| Hör-Verlauf | Etwas über eine Minute hören, dann Eltern-Seite › Spielzeit › Hör-Verlauf: „Heute“ zeigt die Minuten, der Balken für heute ist orange |
| Ruhezeit | Eltern-Seite › Spielzeit › „+ Zeitfenster“ mit Bezeichnung, z. B. „Gute Nacht“, ab der nächsten Viertelstunde; oder „Ruhe sofort“ (wird über 20 s leiser). Zum Entsperren: „Ruhe beenden“ oder Zeitfenster löschen |
| Automatisch aus | Eltern-Seite › Einstellungen › Automatisch ausschalten |
| Hörschutz | Eltern-Seite › Einstellungen › Lautstärke › Maximum |
| Bluetooth-Kopfhörer | Display: Einstellungen › Bluetooth › Suchen › Koppeln; im Player oben rechts zwischen Lautsprecher und Kopfhörer wechseln |
| WLAN | Display: Einstellungen › Netzwerk (Bildschirmtastatur) oder Eltern-Seite › WLAN |
| Inhalte hinzufügen | Eltern-Seite › Bibliothek › Hinzufügen › Link aus der Spotify-App („Teilen › Link kopieren“), ARD Audiothek, Podcast-Feed oder Radio-Stream |
| Backup | Eltern-Seite › Einstellungen › Backup |
| Update | Eltern-Seite › Einstellungen › Updates |
| Home Assistant | siehe unten |

### Home Assistant koppeln

1. Eltern-Seite › Einstellungen › **Home Assistant** › „Home Assistant erlauben“ einschalten. Es erscheint
   „Bereit unter https://…:8443“.
2. In Home Assistant die Integration **MuPiBox** (HACS) hinzufügen. Die Box wird meist von selbst gefunden;
   sonst die Adresse der Box eintippen.
3. Auf der Eltern-Seite „Schlüssel kopieren“ und in Home Assistant einfügen.
4. Auf der Eltern-Seite **„Koppeln erlauben (60 s)“** tippen, dann in Home Assistant auf „Weiter“.
5. Am Display der Box: wenn Home Assistant mehr möchte als Anzeigen und Steuern, „Nur Anzeigen und Steuern“
   oder „Alles erlauben“ wählen. Dann zeigt das Display einen **sechsstelligen Code** – den in Home Assistant
   eingeben.
6. Ausprobieren: Player in Home Assistant (Pause, Lautstärke, Medien durchsuchen), Schlaftimer, Nachricht
   (Benachrichtigung an die Box), Display-Bild (Kamera).

Eine Kopplung löst du auf der Eltern-Seite unter „Gekoppelt“ › „Entfernen“.

Fällt dir etwas auf, notiere bitte **was du gemacht hast** und **was passiert ist**. Das Protokoll der Box hilft beim
Finden; es steht auf der Eltern-Seite unter **Einstellungen › Protokolle** oder per SSH:

```bash
journalctl -u zepobox -n 200 --no-pager
```

## 7. Zurück zur MuPiBox

1. Eltern-Seite › Ausschalten (oder Ein-/Aus-Taster), warten, Strom abziehen.
2. ZePoBox-Karte heraus, MuPiBox-Karte hinein, Strom an. Alles ist wie vorher.

Die ZePoBox-Karte behält ihre Einstellungen für den nächsten Test. Neue Version holen: Eltern-Seite ›
Einstellungen › Updates.

## Wenn etwas nicht klappt

| Problem | Lösung |
|---|---|
| `ssh: Could not resolve hostname zepobox.local` | 1–2 Minuten warten; sonst im Router nach dem Gerät „zepobox“ schauen und die IP-Adresse statt `zepobox.local` nehmen |
| Install-Skript bricht beim Laden des Pakets ab | Auf GitHub unter Actions prüfen, ob der Lauf fertig und grün ist; dann das Skript noch einmal starten (es darf mehrmals laufen) |
| Display bleibt schwarz | `sudo reboot`; hilft das nicht: `journalctl -u zepobox -n 50` |
| Home Assistant findet die Box nicht | In Home Assistant die Adresse der Box eintippen (steht auf der Eltern-Seite unter „Bereit unter …“, ohne `https://` und `:8443`) |
| Home Assistant: „Kopplung nicht erlaubt“ | Auf der Eltern-Seite zuerst „Koppeln erlauben (60 s)“ tippen, dann innerhalb einer Minute in Home Assistant auf „Weiter“ |
| Kein Ton | `wpctl status` zeigt die Ausgänge; mit MupiHAT muss beim Installieren `--mupihat` dabei gewesen sein |
| Bluetooth-Kopfhörer koppeln, aber kein Ton | Kopfhörer aus- und wieder einschalten; im Player oben rechts auf das Kopfhörer-Feld tippen |
| Eltern-Seite geht nicht auf | Handy im selben WLAN (kein Gast-WLAN)? Adresse steht in den Display-Einstellungen oben in der Titelzeile |
| Spotify: Box taucht in der App nicht auf | Handy im selben WLAN, kein VPN, mit dem Konto der Box angemeldet; Eltern-Seite › Bibliothek › Spotify einrichten zeigt den Stand |
