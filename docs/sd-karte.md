# Für Fortgeschrittene: Installation per SSH und Testliste

> **Du möchtest einfach eine ZePoBox einrichten?** Dann nimm die [Anleitung](anleitung.md) mit dem fertigen Abbild. Dafür
> brauchst du kein SSH und keine Befehle.

Diese Seite ist für alle, die auf einem eigenen Raspberry Pi OS aufbauen, bei der Installation jede Meldung sehen oder die
Box gründlich testen möchten.

Das Skript richtet ein **frisch geschriebenes Raspberry Pi OS Lite** ein und stellt dabei Display, Ton und Startvorgang um.
Es gehört deshalb auf eine eigene SD-Karte. Die Karte einer MuPiBox bleibt, wie sie ist: zum Wechseln
[die Karten tauschen](anleitung.md#von-der-mupibox-zur-zepobox-und-zurück).

## 1. Raspberry Pi OS schreiben

1. Raspberry Pi Imager starten.
2. **Gerät:** Raspberry Pi 3. **Betriebssystem:** *Raspberry Pi OS (other)* › **Raspberry Pi OS Lite (64-bit)**.
   **Speicher:** die neue SD-Karte.
3. Bei der Frage nach eigenen Einstellungen **„Einstellungen bearbeiten“**:
   - Hostname: `zepobox`
   - Benutzername und Passwort: frei wählen (z. B. Benutzer `pi`) und merken
   - WLAN: Name und Passwort deines WLANs, Land **DE**
   - Zeitzone `Europe/Berlin`, Tastatur `de`
   - Reiter **Dienste**: **SSH aktivieren** (mit Passwort)
4. Schreiben lassen, Karte in die ausgeschaltete Box stecken, Strom an.

## 2. ZePoBox installieren

In PowerShell am PC (Benutzer aus Schritt 1):

```powershell
ssh pi@zepobox.local
```

Beim ersten Mal die Frage nach dem Schlüssel mit `yes` beantworten, dann das Passwort eingeben.

Dann im SSH-Fenster:

```bash
curl -fsSLO https://raw.githubusercontent.com/fetredlwl/ZePoBox/main/packaging/install.sh
sudo bash install.sh --display ws-43 --mupihat
```

| Option | Bedeutung |
|---|---|
| `--display ws-43` | Waveshare 4,3″ (DSI, 800 × 480) einschalten. Bei einem anderen Display weglassen; dann gilt, was Raspberry Pi OS selbst erkennt (nicht erprobt). |
| `--mupihat` | Verstärker und Ein-/Aus-Taster des MuPiHAT |
| `--import ~/data.json` | Hörspiele einer MuPiBox gleich mitbringen ([Datei holen](anleitung.md#nur-die-hörspiele-mitnehmen), dann mit `scp data.json pi@zepobox.local:` auf die Box kopieren) |
| `--nur-stabil` | nur stabile Versionen anbieten ([Updates](updates.md)). Geht erst, wenn es eine stabile Version gibt. |

Das Skript lädt Pakete und die ZePoBox (5–15 Minuten). Am Ende steht entweder

- **„Fertig. ZePoBox läuft.“** – oder
- **„… bitte neu starten (sudo reboot)“** – beim ersten Mal üblich, weil es Display und MupiHAT einschaltet.
  Dann `sudo reboot` eingeben.

Danach zeigt das Display den **Einrichtungsassistenten** („Hallo! Ich bin deine neue ZePoBox.“). Ab hier geht alles
am Display und am Handy, die SSH-Verbindung kannst du schließen.

Weiter mit der Anleitung ab [Die Box zum ersten Mal einschalten](anleitung.md#3-die-box-zum-ersten-mal-einschalten). WLAN hat die
Box schon.

## 3. Testliste

Zum Durchprobieren nach einer neuen Version.

| Bereich | So geht's |
|---|---|
| Hörspiel, Podcast, Radio | Cover antippen; im Player Pause, leiser/lauter, Titel vor/zurück, spulen |
| Weiterhören | Hörspiel stoppen, später wieder antippen: es geht an derselben Stelle weiter |
| Schlaftimer | Eltern-App › Start › z. B. „15 min“; die Box wird am Ende leiser und geht aus |
| Tageslimit | Eltern-App › Spielzeit › Tageslimit einschalten, heutigen Tag antippen, z. B. 2 min; nach 2 Minuten Hören spielt der Titel zu Ende, dann zeigt das Display „Heute war genug Musik“. „30 min länger hören“ gibt wieder frei |
| Suchen und hinzufügen | Eltern-App › Bibliothek › Hinzufügen › Radiosender suchen, z. B. „Kinderradio“ suchen, Treffer antippen, „Hinzufügen“; am Display unter „Sonstiges“ antippen |
| Aussehen | Eltern-App › Einstellungen › Farben, z. B. „Weltkugel“ antippen: das Display wechselt sofort; zurück mit „Sonnenhof“ |
| Hör-Verlauf | Etwas über eine Minute hören, dann Eltern-App › Spielzeit › Hör-Verlauf: „Heute“ zeigt die Minuten, der Balken für heute ist orange |
| Ruhezeit | Eltern-App › Spielzeit › „Ruhezeit hinzufügen“ mit Bezeichnung, z. B. „Gute Nacht“, ab der nächsten Viertelstunde; oder „Ruhe sofort“ (wird über 20 s leiser). Zum Entsperren: „Ruhe beenden“ oder die Ruhezeit löschen |
| Automatisch aus | Eltern-App › Einstellungen › Von selbst ausschalten |
| Lampe im Taster | dieselbe Seite: Helligkeit ziehen, die Lampe folgt sofort; Display dunkel: sie wird schwächer; Ausschalten: sie blinkt dreimal. Leuchtet sie nicht, einen anderen Anschluss wählen und neu starten |
| Umzug von der MuPiBox | an der MuPiBox das Backup der Einstellungen herunterladen, hier unter Einstellungen › Backup & Zurücksetzen einspielen; die Seite zählt auf, was übernommen wurde |
| Folgen ohne WLAN | bei einem Podcast „Auf der Box speichern“ wählen, warten, WLAN am Router aus: die gespeicherten Folgen spielen |
| Hörschutz | Eltern-App › Einstellungen › Lautstärke › Maximum |
| Bluetooth-Kopfhörer | Display: Einstellungen › Bluetooth › Suchen › Koppeln; im Player oben rechts zwischen Lautsprecher und Kopfhörer wechseln |
| WLAN | Display: Einstellungen › Netzwerk (Bildschirmtastatur) oder Eltern-App › WLAN |
| WPS | Display: Einstellungen › Netzwerk › „WPS“, dann innerhalb von 2 Minuten die WPS-Taste am Router drücken; die Box verbindet sich und merkt sich das Netz. „Abbrechen“ beendet das Warten |
| Inhalte hinzufügen | Eltern-App › Bibliothek › Hinzufügen › Auf Spotify suchen, Podcasts suchen, Radiosender suchen oder Link einfügen (Spotify-App: „Teilen › Link kopieren“) |
| Anmelden ohne QR-Scanner | Display: WLAN-Zeichen 3 s › Eltern-App; am PC die angezeigte Adresse öffnen und den Code eingeben. Ein falscher Code wird abgewiesen, nach mehreren falschen Versuchen muss man kurz warten |
| Name der Box | Eltern-App › Einstellungen › Name & Speicher › Name; die Box startet kurz neu („Bis gleich! … startet neu“) und heißt danach in der Spotify-App, am Display und in der Eltern-App so |
| Backup | Eltern-App › Einstellungen › Backup & Zurücksetzen |
| Update | Eltern-App › Einstellungen › Updates; ist eine neue Version da: „Jetzt aktualisieren“, das Display zeigt „… bekommt ein Update – bitte nicht ausschalten“, danach startet die Box neu |
| Home Assistant | [koppeln](anleitung.md#home-assistant), dann in Home Assistant: Player (Pause, Lautstärke, Medien durchsuchen), Schlaftimer, Nachricht an die Box, Display-Bild (Kamera) |

Fällt dir etwas auf, notiere bitte **was du gemacht hast** und **was passiert ist**. Das Protokoll steht in der Eltern-App unter
**Einstellungen › Protokolle** oder per SSH:

```bash
journalctl -u zepobox -n 200 --no-pager
```

## 4. Wenn etwas nicht klappt

Das Übliche steht in der [Anleitung](anleitung.md#wenn-etwas-nicht-klappt). Hier geht es um Installation und Technik.

| Problem | Lösung |
|---|---|
| `ssh: Could not resolve hostname zepobox.local` | 1–2 Minuten warten; sonst im Router nach dem Gerät „zepobox“ schauen und die IP-Adresse statt `zepobox.local` nehmen |
| Install-Skript bricht beim Laden des Pakets ab | Auf GitHub unter Actions prüfen, ob der Lauf fertig und grün ist; dann das Skript noch einmal starten (es darf mehrmals laufen) |
| Display flackert, Schrift reißt aus oder Striche laufen durch die Oberfläche | Waveshare 4,3″: In `config.txt` auf dem Laufwerk „bootfs“ muss `display_auto_detect=0` stehen (sonst lädt die Firmware das Overlay des offiziellen 7″-Displays zusätzlich) und `dtoverlay=vc4-kms-dsi-waveshare-800x480` statt `dtoverlay=vc4-kms-dsi-7inch`. Neue Abbilder und `install.sh` setzen beides selbst |
| Die Box findet kein WLAN | Steckt ein WLAN-Stick, sucht die Box mit ihm und dem eingebauten WLAN und nimmt den, der das Netz besser hört. Sonst Router näher stellen oder „WPS-Taste“ probieren. Ein Netz mit verstecktem Namen erscheint nicht in der Liste: „Netz hinzufügen“ und den Namen genau eintippen |
| Kein Ton | `wpctl status` zeigt die Ausgänge; mit MupiHAT muss beim Installieren `--mupihat` dabei gewesen sein |
| Kein Einrichtungsassistent nach der Installation | Er erscheint nur auf einer neuen Box. Lief die Karte schon einmal (Anmeldung, Spotify-Schlüssel oder Weiterhören vorhanden), geht es direkt zur Startseite – alles Weitere dann über die Eltern-App |
| Update-Bild verschwindet mit „Update hat nicht geklappt“ | Die Box läuft mit der bisherigen Version weiter; Internet prüfen und später unter Einstellungen › Updates noch einmal versuchen. Protokoll: `journalctl -u zepobox-update -n 50` |
