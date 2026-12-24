# ZePoBox auf einer SD-Karte testen (Raspberry Pi 3 B+)

Diese Anleitung bringt die ZePoBox auf eine **zweite SD-Karte**. Die Karte mit der MuPiBox bleibt, wie sie ist:
zum Zurückwechseln einfach die Karten wieder tauschen.

Es gibt zwei Wege:

- **Weg A – fertiges Abbild (empfohlen):** Die ZePoBox ist schon auf der Karte. Kein WLAN vorher eintragen, kein
  SSH, keine Befehle: Die Box fragt beim ersten Start am Display nach dem WLAN. So lässt sich auch eine Karte für
  jemand anderen beschreiben, dessen WLAN man nicht kennt.
- **Weg B – Installation per SSH:** Raspberry Pi OS schreiben und die ZePoBox mit einem Befehl darauf installieren.
  Gut zur Fehlersuche, weil man jede Meldung im SSH-Fenster sieht.

Du brauchst:

- eine freie microSD-Karte (mindestens 8 GB; alles darauf wird gelöscht),
- einen PC mit SD-Kartenleser und dem [Raspberry Pi Imager](https://www.raspberrypi.com/software/),
- das WLAN-Passwort (bei Weg A erst an der Box),
- das Spotify-Konto der Box (mit Premium) und ein Handy im selben WLAN,
- etwa 20–45 Minuten, in denen niemand mit der Box hören möchte.

> **Vorher prüfen:** Auf GitHub unter **Actions** muss der letzte Lauf grün sein – mit beiden Teilen, „Box“ und
> „SD-Karten-Abbild“. Erst dann liegen das fertige Abbild und das Paket für die Installation hier:
> <https://github.com/fetredlwl/ZePoBox/releases/tag/dev>

Das Abbild ist für die erste Box eingerichtet: **Raspberry Pi 3 B+** (ein Pi Zero 2 W geht auch), **Waveshare
4,3″-Display (DSI)** und **MupiHAT**.

## 1. MuPiBox sichern (freiwillig, empfohlen)

So verhält sich die ZePoBox gleich wie die MuPiBox: dieselben Hörspiele, Einstellungen, Spielzeit, Wünsche und der
Spotify-Zugang. Die MuPiBox läuft dafür noch mit ihrer alten Karte. In ihrer Eltern-App unter **Einstellungen › Backup**
das Backup der Einstellungen herunterladen (eine ZIP-Datei, die Musik braucht es nicht). Später, wenn die ZePoBox
eingerichtet ist, dort unter **Einstellungen › Backup › Zurückholen** einspielen.

In der Datei stehen Zugangsdaten: gut aufheben und nicht weitergeben.

Nur die Kacheln gehen auch einzeln (nötig für `--import` in Weg B). In PowerShell am PC:

```powershell
scp dietpi@mupibox.local:/home/dietpi/.mupibox/Sonos-Kids-Controller-master/server/config/data.json data.json
```

(`mupibox.local` ist der Name der MuPiBox im Netz; hat deine einen anderen, diesen nehmen oder die IP-Adresse.)
Die Datei `data.json` liegt danach im aktuellen Ordner und bleibt auf deinem PC.

## 2. Karte beschreiben

### Weg A: fertiges Abbild

1. Auf <https://github.com/fetredlwl/ZePoBox/releases/tag/dev> unter **Assets** die Datei
   **`zepobox-sd-karte.img.xz`** herunterladen (etwa 660 MB). Nicht entpacken, der Imager nimmt sie so.
   Soll die Box später **nur stabile Versionen** holen: stattdessen `zepobox-sd-karte-nur-stabil.img.xz` bei der
   letzten [stabilen Version](https://github.com/fetredlwl/ZePoBox/releases/latest) nehmen (siehe [Updates](updates.md)).
2. Raspberry Pi Imager starten.
3. **Gerät:** Raspberry Pi 3. **Betriebssystem:** ganz unten **„Eigenes Image verwenden“** › die heruntergeladene
   Datei. **Speicher:** die neue SD-Karte.
4. **Anpassung überspringen.** Kein Hostname, kein Benutzer, kein WLAN, kein SSH: Das alles bringt die Box selbst
   mit oder fragt es am Display ab.
5. Schreiben lassen, Karte auswerfen. Weiter mit **3. Karten tauschen**, danach gleich **5. Einrichtungsassistent**
   (Schritt 4 entfällt).

Das Backup der MuPiBox (aus Schritt 1) spielst du bei Weg A später auf der Eltern-Seite ein: **Einstellungen › Backup ›
Zurückholen**. Hast du nur die `data.json`: **Box einrichten › Inhalte auf die Box bringen › Von einer MuPiBox
übernehmen**.

### Weg B: Raspberry Pi OS mit Installation per SSH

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
   Text, das ist normal. Bei Weg A kann die Box dabei einmal von selbst neu starten; danach zeigt sie den
   Einrichtungsassistenten.

## 4. ZePoBox installieren (nur Weg B)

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
Mit `--nur-stabil` nimmt die Box nur stabile Versionen (siehe [Updates](updates.md)).

Das Skript lädt Pakete und die ZePoBox (5–15 Minuten). Am Ende steht entweder

- **„Fertig. ZePoBox läuft.“** – oder
- **„… bitte neu starten (sudo reboot)“** – beim ersten Mal üblich, weil es Display und MupiHAT einschaltet.
  Dann `sudo reboot` eingeben.

Danach zeigt das Display den **Einrichtungsassistenten** („Hallo! Ich bin deine neue ZePoBox.“). Ab hier geht alles
am Display und am Handy, die SSH-Verbindung kannst du schließen.

## 5. Einrichtungsassistent

Eine frisch installierte Box führt am Display Schritt für Schritt durch die Einrichtung. Die Punkte oben zeigen, wo
du gerade bist; der Stand bleibt auch über einen Neustart erhalten.

**Am Display:**

1. **Willkommen:** „Los geht's“ antippen.
2. **WLAN:** Bei Weg A „WLAN wählen“, das eigene Netz antippen und das Passwort auf der Bildschirmtastatur
   eingeben – oder **„WPS-Taste“** antippen und innerhalb von 2 Minuten die WPS-Taste am Router drücken.
   Bei Weg B ist die Box schon verbunden (aus dem Imager): „Weiter“.
3. **Name:** so heißt die Box in der Spotify-App, am Display und auf der Eltern-Seite (Vorgabe „ZePoBox“). Bei einem
   neuen Namen startet die Box einmal kurz neu („Bis gleich!“) und macht dann weiter.
4. **Update:** sucht eine neuere Version. Gibt es eine, zeigt das Display **„… bekommt ein Update – bitte nicht
   ausschalten“**; nach 5–15 Minuten startet die Box von selbst neu und macht beim nächsten Schritt weiter. Direkt
   nach der Installation ist sie meist schon aktuell.
5. **Spotify und Hörspiele:** ein QR-Code fürs Handy. Spotify und die ersten Hörspiele richtest du **am Handy** ein,
   das Display zeigt rechts, was schon klappt (WLAN, Spotify, Hörspiele).

**Am Handy** (im selben WLAN wie die Box, kein Gast-WLAN):

1. Den QR-Code mit der Handy-Kamera scannen. **Ohne QR-Scanner:** die Adresse unter dem QR-Code im Browser öffnen
   und den **6-stelligen Code** eingeben (gilt 3 Minuten und nur einmal). Das geht genauso am PC – praktisch, wenn die
   `data.json` der MuPiBox dort liegt. Das Gerät bleibt 180 Tage angemeldet und landet in „Box einrichten“.
2. **„Spotify verbinden“** und den drei Schritten folgen: Schlüssel bei Spotify holen (mit dem Konto **der Box**
   anmelden), einfügen, dann in der Spotify-App das Gerät mit dem Namen der Box wählen und kurz etwas abspielen.
   Die Seite wird grün, sobald es geklappt hat.
3. **„Inhalte auf die Box bringen“**: Spotify, Podcasts, ARD Audiothek und Radio über **„Suchen“** und Treffer antippen,
   oder mit einem Link aus der Spotify-App („Teilen › Link kopieren“). Dort lassen sich auch die Kacheln der MuPiBox
   übernehmen (die `data.json` aus Schritt 1 auswählen) – nicht nötig, wenn du beim Installieren schon
   `--import ~/data.json` angegeben hast.
4. Freiwillig: ein Passwort setzen. Dann geht die Anmeldung auch ohne Display, z. B. am PC: `http://zepobox.local`.
5. **„Einrichtung abschließen“**: das Display zeigt „Fertig! … ist bereit.“ und, wie man später wieder auf die
   Eltern-Seite kommt. „Los geht's“ führt zur Startseite mit den Covern.

Am Display geht es mit **„Später“** auch ohne Handy weiter. Die Startseite der Eltern-Seite weist dann darauf hin,
was noch fehlt (Spotify einrichten, noch keine Hörspiele auf der Box).

**Später** öffnet sich die Eltern-Seite am Display so: **3 Sekunden lang auf das WLAN-Zeichen** oben rechts drücken ›
**Eltern-Seite** › QR-Code scannen (oder Adresse und Code abtippen). Den Namen der Box ändert man auf der
Eltern-Seite unter **Einstellungen › Über die Box** (die Box startet dafür kurz neu). Dort steht auch die Adresse im
Netz: Bei zwei Boxen gibst du einer davon eine eigene, z. B. `leos-box.local`.

## 6. Was du testen kannst

| Bereich | So geht's |
|---|---|
| Hörspiel, Podcast, Radio | Cover antippen; im Player Pause, leiser/lauter, Titel vor/zurück, spulen |
| Weiterhören | Hörspiel stoppen, später wieder antippen: es geht an derselben Stelle weiter |
| Schlaftimer | Eltern-Seite › Start › z. B. „15 min“; die Box wird am Ende leiser und geht aus |
| Tageslimit | Eltern-Seite › Spielzeit › Tageslimits aktiv, heutigen Tag antippen, z. B. 2 min; nach 2 Minuten Hören spielt der Titel zu Ende, dann zeigt das Display „Heute war genug Musik“. „+ Bonus-Zeit“ gibt wieder frei |
| Suchen und hinzufügen | Eltern-Seite › Bibliothek › Hinzufügen › Radiosender suchen, z. B. „Kinderradio“ suchen, Treffer antippen, „Hinzufügen“; am Display unter „Sonstiges“ antippen |
| Aussehen | Eltern-Seite › Einstellungen › Aussehen, z. B. „Weltkugel“ antippen: das Display wechselt sofort; zurück mit „Sonnenhof“ |
| Hör-Verlauf | Etwas über eine Minute hören, dann Eltern-Seite › Spielzeit › Hör-Verlauf: „Heute“ zeigt die Minuten, der Balken für heute ist orange |
| Ruhezeit | Eltern-Seite › Spielzeit › „+ Zeitfenster“ mit Bezeichnung, z. B. „Gute Nacht“, ab der nächsten Viertelstunde; oder „Ruhe sofort“ (wird über 20 s leiser). Zum Entsperren: „Ruhe beenden“ oder Zeitfenster löschen |
| Automatisch aus | Eltern-Seite › Einstellungen › Ein- und Ausschalten |
| Lampe im Taster | dieselbe Seite: Helligkeit ziehen, die Lampe folgt sofort; Display dunkel: sie wird schwächer; Ausschalten: sie blinkt dreimal. Leuchtet sie nicht, einen anderen Anschluss wählen und neu starten |
| Umzug von der MuPiBox | an der MuPiBox das Backup der Einstellungen herunterladen, hier unter Einstellungen › Backup einspielen; die Seite zählt auf, was übernommen wurde |
| Folgen ohne WLAN | bei einem Podcast „Auf der Box speichern“ wählen, warten, WLAN am Router aus: die gespeicherten Folgen spielen |
| Hörschutz | Eltern-Seite › Einstellungen › Lautstärke › Maximum |
| Bluetooth-Kopfhörer | Display: Einstellungen › Bluetooth › Suchen › Koppeln; im Player oben rechts zwischen Lautsprecher und Kopfhörer wechseln |
| WLAN | Display: Einstellungen › Netzwerk (Bildschirmtastatur) oder Eltern-Seite › WLAN |
| WPS | Display: Einstellungen › Netzwerk › „WPS“, dann innerhalb von 2 Minuten die WPS-Taste am Router drücken; die Box verbindet sich und merkt sich das Netz. „Abbrechen“ beendet das Warten |
| Inhalte hinzufügen | Eltern-Seite › Bibliothek › Hinzufügen › Auf Spotify suchen, Podcasts suchen, Radiosender suchen oder Link einfügen (Spotify-App: „Teilen › Link kopieren“) |
| Anmelden ohne QR-Scanner | Display: WLAN-Zeichen 3 s › Eltern-Seite; am PC die angezeigte Adresse öffnen und den Code eingeben. Ein falscher Code wird abgewiesen, nach mehreren falschen Versuchen muss man kurz warten |
| Name der Box | Eltern-Seite › Einstellungen › Über die Box › Name; die Box startet kurz neu („Bis gleich! … startet neu“) und heißt danach in der Spotify-App, am Display und auf der Eltern-Seite so |
| Backup | Eltern-Seite › Einstellungen › Backup |
| Update | Eltern-Seite › Einstellungen › Updates; ist eine neue Version da: „Jetzt aktualisieren“, das Display zeigt „… bekommt ein Update – bitte nicht ausschalten“, danach startet die Box neu |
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
| Display bleibt schwarz | Strom kurz abziehen und wieder anstecken (Weg B: `sudo reboot`); hilft das nicht, Weg B nehmen und `journalctl -u zepobox -n 50` ansehen |
| Display flackert, Schrift reißt aus oder Striche laufen durch die Oberfläche | Waveshare 4,3″: In `config.txt` auf dem Laufwerk „bootfs“ muss `display_auto_detect=0` stehen (sonst lädt die Firmware das Overlay des offiziellen 7″-Displays zusätzlich) und `dtoverlay=vc4-kms-dsi-waveshare-800x480` statt `dtoverlay=vc4-kms-dsi-7inch`. Neue Abbilder und `install.sh` setzen beides selbst |
| Weg A: Imager bietet „Eigenes Image“ nicht an | Imager aktualisieren (ab Version 2); die Datei muss auf `.img.xz` enden |
| Weg A: Die Box findet kein WLAN | Steckt ein WLAN-Stick, sucht die Box mit ihm und dem eingebauten WLAN und nimmt den, der das Netz besser hört. Sonst Router näher stellen oder „WPS-Taste“ probieren. Ein Netz mit verstecktem Namen erscheint nicht in der Liste: „Netz hinzufügen“ und den Namen genau eintippen |
| Etwas geht nicht, und die Box hat kein Netz (kein SSH) | Box mindestens 3 Minuten laufen lassen, ausschalten, Karte in den PC stecken. Auf dem Laufwerk „bootfs“ liegt `zepobox-bericht.txt` (alle 5 Minuten neu): WLAN-Empfänger, USB-Geräte, Anzeige und die passenden Zeilen aus dem Protokoll. WLAN-Namen, Adressen und Seriennummern sind darin geschwärzt; vor dem Weitergeben trotzdem kurz durchsehen |
| Home Assistant findet die Box nicht | In Home Assistant die Adresse der Box eintippen (steht auf der Eltern-Seite unter „Bereit unter …“, ohne `https://` und `:8443`) |
| Home Assistant: „Kopplung nicht erlaubt“ | Auf der Eltern-Seite zuerst „Koppeln erlauben (60 s)“ tippen, dann innerhalb einer Minute in Home Assistant auf „Weiter“ |
| Kein Ton | `wpctl status` zeigt die Ausgänge; mit MupiHAT muss beim Installieren `--mupihat` dabei gewesen sein |
| Bluetooth-Kopfhörer koppeln, aber kein Ton | Kopfhörer aus- und wieder einschalten; im Player oben rechts auf das Kopfhörer-Feld tippen |
| Eltern-Seite geht nicht auf | Handy im selben WLAN (kein Gast-WLAN)? Adresse steht in den Display-Einstellungen oben in der Titelzeile |
| Code wird nicht angenommen | Er gilt 3 Minuten und nur einmal; am Display steht immer der aktuelle (Eltern-Seite neu öffnen). Nach mehreren falschen Versuchen kurz warten |
| WPS: „Kein Router hat sich gemeldet“ | WPS am Router einschalten (Fritz!Box: WLAN › Sicherheit › WPS-Schnellverbindung); reine WPA3-Netze gehen mit WPS nicht – dann „WLAN wählen“ |
| Kein Einrichtungsassistent nach der Installation | Er erscheint nur auf einer neuen Box. Lief die Karte schon einmal (Anmeldung, Spotify-Schlüssel oder Weiterhören vorhanden), geht es direkt zur Startseite – alles Weitere dann über die Eltern-Seite |
| Update-Bild verschwindet mit „Update hat nicht geklappt“ | Die Box läuft mit der bisherigen Version weiter; Internet prüfen und später unter Einstellungen › Updates noch einmal versuchen. Protokoll: `journalctl -u zepobox-update -n 50` |
| Spotify: Box taucht in der App nicht auf | Handy im selben WLAN, kein VPN, mit dem Konto der Box angemeldet; Eltern-Seite › Bibliothek › Spotify zeigt den Stand |
