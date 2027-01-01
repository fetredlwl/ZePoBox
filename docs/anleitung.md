# Anleitung: von der leeren SD-Karte zum ersten Hörspiel

Schön, dass du deinem Kind eine ZePoBox einrichtest! Diese Anleitung begleitet dich vom Download bis zum ersten
Hörspiel und zeigt danach, wie ihr die Box im Alltag nutzt. Vorwissen brauchst du keins.

**Einrichten**

1. [Alles bereitlegen](#1-alles-bereitlegen)
2. [Die SD-Karte schreiben](#2-die-sd-karte-schreiben)
3. [Die Box zum ersten Mal einschalten](#3-die-box-zum-ersten-mal-einschalten)
4. [Am Handy weitermachen](#4-am-handy-weitermachen)
5. [Spotify verbinden](#5-spotify-verbinden)
6. [Die ersten Hörspiele hinzufügen](#6-die-ersten-hörspiele-hinzufügen)
7. [Die Box für dein Kind einstellen](#7-die-box-für-dein-kind-einstellen)

**Im Alltag**

- [So bedient dein Kind die Box](#so-bedient-dein-kind-die-box)
- [Neue Hörspiele von selbst bekommen](#neue-hörspiele-von-selbst-bekommen)
- [Bluetooth-Kopfhörer](#bluetooth-kopfhörer)
- [Unterwegs und ohne WLAN](#unterwegs-und-ohne-wlan)
- [Updates und Backup](#updates-und-backup)
- [Home Assistant](#home-assistant)

**Außerdem**

- [Von der MuPiBox zur ZePoBox und zurück](#von-der-mupibox-zur-zepobox-und-zurück)
- [Wenn etwas nicht klappt](#wenn-etwas-nicht-klappt)
- [Die Box startet nicht oder nichts geht mehr](#die-box-startet-nicht-oder-nichts-geht-mehr)

---

## 1. Alles bereitlegen

- **Die Box:** Raspberry Pi 3 B+, Waveshare 4,3″-Display (DSI), MuPiHAT mit Lautsprecher und Taster, Netzteil.
  Eine MuPiBox mit diesen Teilen passt genauso.
- **Eine microSD-Karte** mit mindestens 8 GB. Alles, was darauf ist, wird gelöscht.
- **Einen PC oder Mac** mit SD-Kartenleser.
- **Ein Handy** im selben WLAN wie die Box (nicht im Gast-WLAN) und dein WLAN-Passwort.
- **Ein Spotify-Konto mit Premium**, wenn die Box Spotify spielen soll. Ohne geht es auch: Podcasts, ARD Sounds
  (früher ARD Audiothek) und Radio brauchen kein Konto.

Plane etwa eine Dreiviertelstunde ein. Das meiste davon ist Warten, während etwas lädt.

> **Tipp zum Spotify-Konto:** Spotify spielt immer nur an einer Stelle. Teilt sich die Box ein Konto mit dir, verstummt
> sie, sobald du am Handy Musik startest. Mit Premium Family kann die Box ihr eigenes Konto bekommen.

> **Du hast schon eine MuPiBox?** Nimm für die ZePoBox eine zweite SD-Karte und lege die bisherige beiseite. So kannst du
> jederzeit zurück. Möchtest du Hörspiele und Einstellungen mitnehmen, lies zuerst
> [diesen Abschnitt](#von-der-mupibox-zur-zepobox-und-zurück).

## 2. Die SD-Karte schreiben

1. Lade
   **[zepobox-sd-karte.img.xz](https://github.com/fetredlwl/ZePoBox/releases/download/dev/zepobox-sd-karte.img.xz)**
   herunter (etwa 700 MB). Du musst die Datei nicht entpacken.
2. Installiere den [Raspberry Pi Imager](https://www.raspberrypi.com/software/) und öffne ihn.
3. Wähle nacheinander:
   - **Gerät:** Raspberry Pi 3
   - **Betriebssystem:** ganz unten „Eigenes Image“, dann die heruntergeladene Datei
   - **Speicher:** deine SD-Karte
4. Fragt der Imager nach Anpassungen wie Benutzer oder WLAN, **überspringe** sie („Anpassung überspringen“). Danach fragt dich die Box selbst.
5. Lass die Karte schreiben und nimm sie heraus, wenn der Imager fertig ist.

## 3. Die Box zum ersten Mal einschalten

Stecke die Karte bei gezogenem Netzteil in den Raspberry Pi und schalte den Strom ein. **Der erste Start dauert 2 bis
3 Minuten.** Das Display kann dabei schwarz bleiben, und die Box startet vielleicht einmal von selbst neu. Danach
begrüßt sie dich:

![Display: „Hallo! Ich bin deine neue ZePoBox.“](bilder/einrichtung-willkommen.png)

Das Display führt dich durch die nächsten Schritte:

1. **WLAN:** Tippe dein WLAN an und gib das Passwort ein. Oder tippe auf „WPS-Taste“ und drücke innerhalb von 2 Minuten
   die WPS-Taste an deinem Router.
2. **Name:** Wie soll die Box heißen? Unter diesem Namen findest du sie später auch in der Spotify-App. Bei einem neuen
   Namen startet sie kurz neu.
3. **Update:** Die Box sucht nach einer neueren Version. Findet sie eine, dauert das 5 bis 15 Minuten. Schalte sie
   dabei nicht aus. Danach geht es von selbst weiter.

Zum Schluss zeigt das Display einen QR-Code. Ab hier geht es am Handy weiter.

![Display mit QR-Code für das Handy](bilder/einrichtung-handy.png)

## 4. Am Handy weitermachen

Scanne den QR-Code mit der Handy-Kamera. Es öffnet sich die **Eltern-App**, eine Webseite, die auf der Box selbst
läuft. Du musst nichts installieren, und dein Handy bleibt 180 Tage angemeldet.

Ohne QR-Scanner öffnest du die Adresse unter dem Code im Browser und gibst die 6 Ziffern vom Display ein. So kommst du
auch am PC in die Eltern-App.

Eine Liste zeigt dir, was noch zu tun ist: Spotify, Hörspiele, ein freiwilliges Passwort und die Frage, ob die Box
anonyme Fehlerberichte senden darf. Du kannst jederzeit aufhören und später weitermachen.

**So findest du später zurück in die Eltern-App:** Drücke am Display 3 Sekunden lang auf das **WLAN-Zeichen** oben rechts,
tippe auf „Eltern-App“ und scanne den Code. Auf einem angemeldeten Gerät genügt meist die Adresse
`http://zepobox.local`. Am besten legst du sie dir als Lesezeichen an.

## 5. Spotify verbinden

*Ohne Spotify Premium überspringst du diesen Schritt.*

Damit die Box Spotify spielen darf, braucht sie einen Schlüssel. Er gehört zu dem Spotify-Konto, mit dem du ihn abholst,
und ist nur für dich: Gib ihn nicht weiter.

1. Tippe in der Eltern-App auf **„Spotify verbinden“**.
2. Öffne von dort die Spotify-Seite und melde dich mit dem Konto an, das **die Box** benutzen soll.
3. Tippe auf „Generate API Key“. Fragt ein Fenster nach den Bedingungen von Spotify, kreuze das Kästchen „I accept …“
   an und tippe auf „Accept“. Kopiere dann den Schlüssel mit „Copy“ und füge ihn in der Eltern-App ein.
4. Öffne die Spotify-App auf dem Handy, tippe auf das Geräte-Symbol, wähle den Namen deiner Box und spiele kurz etwas ab.

> **Steht dort schon ein Schlüssel?** Dann kopiere einfach diesen. „Rotate API Key“ ersetzt ihn durch einen neuen, und
> eine andere Box mit demselben Konto braucht dann auch den neuen.

Sobald die Box Musik bekommt, wird die Seite in der Eltern-App grün. Geschafft!

**Willst du in der Eltern-App auch auf Spotify suchen?** Das ist ein zweiter, einmaliger Schritt von einigen
Minuten. Du brauchst ihn auch für Künstler-Abos und für Playlists, die von selbst auf die Box kommen. Unter
**Einstellungen › Spotify** führt dich die Eltern-App bei „Suchen“ in fünf Schritten hindurch, mit Skizzen und allen
Texten zum Kopieren. Du legst dabei bei Spotify eine eigene kleine „App“ an, wieder mit dem Konto **der Box**. Das kostet
nichts extra, das Konto braucht aber auch hierfür Premium. Bis dahin kannst du Alben mit einem Link hinzufügen.

Die Spotify-Seiten sind auf Englisch und ändern sich ab und zu. Sieht dort etwas anders aus als beschrieben, zählt die
Seite von Spotify.

## 6. Die ersten Hörspiele hinzufügen

Tippe in der Eltern-App auf **Bibliothek › Hinzufügen** und wähle, woher es kommen soll:

| Du möchtest | So geht es |
|---|---|
| ein Hörspiel oder Album von Spotify | „Auf Spotify suchen“, Treffer antippen, „Hinzufügen“ |
| etwas, das du in der Spotify-App siehst | dort „Teilen › Link kopieren“, hier „Link einfügen“ |
| einen Podcast oder eine Sendung der ARD | „Podcasts suchen“. Vorher kannst du am Handy in die Folgen reinhören. |
| einen Radiosender | „Radiosender suchen“, zum Beispiel „Kinderradio“ |

Das Cover erscheint sofort am Display. Tippe es an, und die Box spielt.

<img src="bilder/app-bibliothek.png" width="280" alt="Eltern-App: Bibliothek mit den Einträgen der Box">

**Es werden viele?** Mit „Neuer Ordner“ fasst du sie zusammen. Alles darin liegt am Display hinter einem Cover, zum
Beispiel alle Folgen einer Reihe oder alle Radiosender.

Bist du so weit, tippe auf **„Einrichtung abschließen“**. Das Display wechselt zur Startseite, und dein Kind kann loslegen.

## 7. Die Box für dein Kind einstellen

Nimm dir noch fünf Minuten, bevor du die Box übergibst. Das hier lohnt sich:

| Einstellung | Wo in der Eltern-App |
|---|---|
| **Höchstlautstärke** festlegen, auf Wunsch eine eigene für Kopfhörer | Einstellungen › Lautstärke |
| **Tageslimit** je Wochentag und **Ruhezeiten**, zum Beispiel „Gute Nacht“ von 19:30 bis 6:30 Uhr | Spielzeit |
| **Einfache Ansicht** für Kinder von etwa 3 bis 7 Jahren, die noch nicht lesen | Einstellungen › Startseite & Player |
| **Farben** gemeinsam aussuchen | Einstellungen › Farben |
| **Rubriken ausblenden**, die ihr nicht braucht, und das Display abends dunkler stellen | Einstellungen › Helligkeit & Bedienung |
| wann sich die Box **von selbst ausschaltet** | Einstellungen › Von selbst ausschalten |

![Einfache Ansicht: Player mit großen Knöpfen, Lautstärke als Balken und Restzeit als Scheibe](bilder/einfach-player.png)

*Der Player in der Einfachen Ansicht. Die Scheibe zeigt, wie viel Hörzeit noch bleibt.*

---

# Im Alltag

## So bedient dein Kind die Box

![Startseite am Display](bilder/start.png)

- **Einschalten:** den Taster kurz drücken. Nach etwa einer Minute ist die Startseite da.
- **Aussuchen:** oben die Rubrik wählen, durch die Cover wischen und das große Cover antippen.
- **Nicht lesen können ist kein Problem:** Ein Tipp auf den Namen unter dem Cover liest ihn vor.
- **Weiterhören:** Das Uhr-Zeichen zeigt, was zuletzt lief. Es geht an derselben Stelle weiter.
- **Titel auswählen:** im Player auf die Zahl tippen, zum Beispiel „3 / 8“, oder lange auf das große Cover drücken. Ein
  Ring zeigt, wie lange noch.
- **Startseite ordnen:** lange auf ein Cover drücken, dann an seinen Platz ziehen. Darf dein Kind das nicht, oder ist die
  Einfache Ansicht an, sortierst du in der Eltern-App unter **Bibliothek › Startseite sortieren**.
- **Selbst Geholtes wegnehmen:** Beim langen Drücken erscheint daran ein rotes Kreuz. Was du hinzugefügt hast, bekommt
  keines. In der Einfachen Ansicht geht das nicht.
- **Ausschalten:** den Taster 3 Sekunden gedrückt halten. Zieh das Netzteil erst, wenn die Box aus ist.

**Und für dich zwischendurch** auf der Startseite der Eltern-App: Schlaftimer stellen, 15 Minuten Hörzeit schenken, mit
„Ruhe sofort“ sanft ausblenden oder mit einer „Durchsage“ zum Essen rufen. Die Box spricht deinen Text.

## Neue Hörspiele von selbst bekommen

- **Podcasts und ARD-Sendungen** bringen neue Folgen immer von selbst mit.
- **Künstler-Abo:** Suche eine Hörspielreihe, öffne sie und tippe auf „Ganzen Künstler abonnieren“. Die ersten Alben
  sind gleich da, bei großen Reihen kommen die übrigen nach und nach. Neue Alben kommen von selbst dazu.
- **Playlists aus Spotify:** Beginnt der Name einer Playlist mit dem Namen der Box, zum Beispiel „ZePoBox Hörspiele“,
  holt die Box sie einmal am Tag. So fügst du unterwegs in der Spotify-App etwas hinzu, und es ist
  später auf der Box. Verbinde dafür einmal das Konto unter **Einstellungen › Spotify**.

Für Künstler-Abos und Playlists muss die [Spotify-Suche](#5-spotify-verbinden) eingerichtet sein. Die Verbindung für
Playlists gilt bei Spotify 180 Tage; die Box erinnert dich rechtzeitig daran, sie zu erneuern.

**Darf dein Kind selbst suchen?** Das ist ab Werk aus. Unter **Einstellungen › Suche & Wünsche** entscheidest du für
jeden Teil einzeln. Was sich dein Kind aus Spotify wünscht, kommt erst auf die Box, wenn du es freigibst. In der Suche
nach Kinder-Podcasts und Kinderradio darf es sich selbst bedienen, sobald du sie einschaltest.

## Bluetooth-Kopfhörer

1. Bringe den Kopfhörer in den Kopplungsmodus. Meist hältst du dafür seine Taste gedrückt, bis er blinkt.
2. Tippe in der Eltern-App unter **Einstellungen › Kopfhörer & Bluetooth** auf „Suchen“ und dann auf „Koppeln“.
3. Beim nächsten Mal verbindet sich der Kopfhörer von selbst. Klappt es nicht gleich, tippe ihn im Player unter
   „Hören mit“ an.

Im Player wechselt ein Tipp auf die Lautstärke oben rechts zwischen Box und Kopfhörer. Der Hörschutz gilt für beide.

## Unterwegs und ohne WLAN

Öffne in der Bibliothek einen Podcast und wähle **„Auf der Box speichern“**, zum Beispiel die 3 neuesten Folgen. Warte,
bis sie geladen sind. Ohne WLAN zeigt die Box dann genau diese Folgen.

Spotify und Radio brauchen immer Internet. Tippt dein Kind ohne Internet darauf, sagt die Box: „Das geht gerade nicht.
Die Box hat kein Internet.“ Am Ferienort verbindest du die Box am Display mit dem WLAN dort: 3 Sekunden auf
das WLAN-Zeichen drücken, dann „WLAN“. Strom braucht die Box überall, sie läuft am Netzteil.

## Updates und Backup

**Updates:** Gibt es eine neue Version, steht das auf der Startseite der Eltern-App. Tippe unter **Einstellungen › Updates**
auf „Aktualisieren“ und lass die Box 5 bis 15 Minuten in Ruhe. Startet die neue Version nicht, kommt die vorige von
selbst zurück. Läuft sie, macht aber Ärger, hilft dir [dieser Abschnitt](#nach-einem-update-stimmt-etwas-nicht). Was die
verschiedenen Versionen bedeuten, steht unter [Updates](updates.md).

**Sicherheits-Updates:** „Aktualisieren“ holt auch die Sicherheits-Updates des Betriebssystems, und zwar sofort, bei
einer neuen ZePoBox gleich nach dieser. Musik kann dabei weiterlaufen. Bitte nicht den Stecker ziehen. Schaltest du die
Box aus, während gerade eingespielt wird, geht sie danach aus (spätestens nach 15 Minuten). Unter Updates steht der „System-Stand“. Ist er älter als 30 Tage,
erinnert dich die Startseite der Eltern-App. Von selbst holt die Box nichts, schau also ab und zu hinein.

**Backup:** Unter **Einstellungen › Backup & Zurücksetzen** lädst du Bibliothek, Cover, Einstellungen und Spielzeit als Datei
herunter. Auf einer neuen Karte spielst du sie dort wieder ein. Passwort und Spotify-Schlüssel sind aus
Sicherheitsgründen nicht dabei; Spotify verbindest du also neu.

## Home Assistant

Die Box lässt sich als Player in Home Assistant einbinden: Wiedergabe, Lautstärke, Schlaftimer, Nachrichten ans Display.

1. Schalte in der Eltern-App unter **Einstellungen › Home Assistant** „Home Assistant erlauben“ ein.
2. Füge in Home Assistant die Integration **MuPiBox** hinzu (über HACS). Meist wird die Box von selbst gefunden,
   sonst trägst du ihre Adresse ein.
3. Tippe in der Eltern-App auf „Schlüssel kopieren“ und füge ihn in Home Assistant ein.
4. Tippe auf **„Koppeln erlauben (60 s)“** und innerhalb einer Minute in Home Assistant auf „Weiter“.
5. Wähle am Display, was Home Assistant darf, wenn die Box danach fragt. Gib dann den sechsstelligen Code vom Display
   in Home Assistant ein.

---

# Von der MuPiBox zur ZePoBox und zurück

> Gemeint ist hier die klassische MuPiBox. Es gibt inzwischen auch **MuPiBox NG**, eine Neuentwicklung. Der Kartentausch
> geht mit ihr genauso, das Mitnehmen von Hörspielen und Einstellungen ist mit NG aber nicht erprobt.

**Die ZePoBox bekommt immer ihre eigene SD-Karte.** Auf der Karte deiner MuPiBox ändert sich dadurch nichts. Du musst dich
also nicht entscheiden, sondern kannst beide in Ruhe vergleichen.

### Umsteigen

1. **Hörspiele und Einstellungen sichern** (wenn du sie mitnehmen möchtest). Hat deine MuPiBox die Eltern-App mit
   Backup-Seite, lade dort das Backup der **Einstellungen** herunter, eine ZIP-Datei. Hat sie die nicht, lies
   [Nur die Hörspiele mitnehmen](#nur-die-hörspiele-mitnehmen).
2. **MuPiBox ausschalten**, warten, bis sie aus ist, und das Netzteil ziehen.
3. **Karte herausnehmen**, beschriften und gut aufheben. Das ist dein Rückweg.
4. **ZePoBox-Karte einstecken** und die Box einrichten, wie [oben](#2-die-sd-karte-schreiben) beschrieben.
5. **Backup einspielen:** in der Eltern-App der ZePoBox unter **Einstellungen › Backup & Zurücksetzen**. Die Seite zählt auf,
   was übernommen wurde und was es hier nicht gibt, zum Beispiel eigene MP3-Dateien oder TIDAL.

Im Backup stehen auch deine Spotify-Zugangsdaten. Gib die Datei nicht weiter. Der Umzug ist noch wenig erprobt. Fehlt
danach etwas, liegt es unverändert auf der alten Karte.

### Zurück

1. ZePoBox ausschalten und das Netzteil ziehen.
2. MuPiBox-Karte einstecken, Strom an. Deine MuPiBox ist wieder da, so wie du sie verlassen hast.

Hast du inzwischen auf der ZePoBox Hörspiele gesammelt, kannst du sie mitnehmen. Lade **vor** dem Tausch unter
**Einstellungen › Backup & Zurücksetzen** das „Backup für eine MuPiBox“ herunter und spiele es auf der MuPiBox unter
Einstellungen › Backup ein. Sieh dort danach kurz Passwort und Ton-Ausgabe nach.
Einzelne Lieder gehen nicht mit, und Podcasts liegen dort nicht mehr in einem Ordner. Was das bei dir betrifft, sagt
die Eltern-App vor dem Herunterladen.

Hebe die ZePoBox-Karte auf: Sie merkt sich alles, falls ihr später wieder wechselt.

### Nur die Hörspiele mitnehmen

Auch ohne Backup-Seite lassen sich die Einträge deiner MuPiBox mitnehmen. Sie stehen dort in einer Datei namens
`data.json`. Hole sie am PC, solange die MuPiBox noch läuft. Unter Windows öffnest du dafür PowerShell:

```powershell
scp dietpi@mupibox.local:/home/dietpi/.mupibox/Sonos-Kids-Controller-master/server/config/data.json data.json
```

Heißt deine MuPiBox im Netz anders, ersetze `mupibox.local` durch ihren Namen oder ihre IP-Adresse. Gefragt wird nach dem
Passwort des Benutzers `dietpi`. Die Datei liegt danach in dem Ordner, den PowerShell anzeigt.

Auf der ZePoBox öffnest du **Bibliothek › Ideen und Anleitung** und wählst die Datei bei „Von einer MuPiBox übernehmen“ aus.

---

# Wenn etwas nicht klappt

### Beim Einrichten

| Was du siehst | Was hilft |
|---|---|
| Das Display bleibt länger als 5 Minuten schwarz | Strom abziehen, kurz warten, wieder einstecken. Bleibt es dunkel, schreibe die Karte neu und prüfe, ob deine Bauteile [passen](#1-alles-bereitlegen). |
| Der Imager bietet „Eigenes Image“ nicht an | Den Imager auf die neueste Version bringen. |
| Dein WLAN steht nicht in der Liste | Die Box näher an den Router stellen. Ein WLAN mit verstecktem Namen trägst du mit „Netz hinzufügen“ ein. |
| WPS: „Kein Router hat sich gemeldet“ | WPS am Router einschalten. Mit reinem WPA3 geht WPS nicht, dann das WLAN antippen und das Passwort eingeben. |
| Die Eltern-App öffnet sich nicht | Ist das Handy im selben WLAN, nicht im Gast-WLAN? Ist ein VPN an? Schalte es kurz aus. |
| Der 6-stellige Code wird abgelehnt | Er gilt 3 Minuten und nur einmal. Am Display steht immer der aktuelle. Nach mehreren Fehlversuchen kurz warten. |
| Die Box fehlt in der Spotify-App | Handy im selben WLAN, kein VPN, und in Spotify mit dem Konto der Box angemeldet? |

### Im Alltag

| Was du siehst | Was hilft |
|---|---|
| Kein Ton | Lautstärke prüfen. Steht im Player ein Kopfhörer statt der Box? Läuft etwas und bleibt trotzdem stumm: noch nicht neu starten, sondern unter **Einstellungen › Protokolle** zuerst „Ton“ herunterladen. Dann die Box neu starten. |
| Spotify hört plötzlich auf | Spielt dasselbe Konto gerade woanders? Spotify spielt nur an einer Stelle. |
| Spotify spielt gar nicht | Unter **Einstellungen › Neu starten** „Spotify neu starten“ antippen. |
| Der Kopfhörer ist gekoppelt, bleibt aber stumm | Kopfhörer aus- und einschalten, dann im Player oben rechts auf die Lautstärke tippen und ihn auswählen. |
| Eine neue Playlist erscheint nicht | Beginnt ihr Name mit dem Namen der Box? „Jetzt holen“ unter **Einstellungen › Spotify** holt sie sofort. |
| Die Box startet mitten im Spielen neu | Nach einem Programmfehler hilft sie sich so selbst. Danach zeigt sie die Startseite, und das Kind kann weiterhören. Passiert es öfter: **Einstellungen › Problem melden**. |
| „… aus der Sicherungskopie“ | Eine Datei auf der Speicherkarte war beschädigt, die Box hat ihre Kopie genommen. Sieh kurz nach, ob etwas fehlt. Passiert es öfter, ist vielleicht die Karte defekt. |
| „… nicht gespeichert“ | Die Speicherkarte ist vielleicht voll oder defekt. Bis zum nächsten Neustart bleibt alles, wie es ist. |
| „Bitte erst anmelden“ | Wichtiges wie Updates oder Zurücksetzen geht nur angemeldet: Code am Display unter „Eltern-App“ oder dein Passwort. |
| „Update hat nicht geklappt“ | Die Box läuft mit der bisherigen Version weiter. Versuche es später noch einmal. |
| Seit einem Update stimmt etwas nicht | [Zurück zur vorigen Version](#nach-einem-update-stimmt-etwas-nicht) |
| Home Assistant: „Kopplung nicht erlaubt“ | Erst in der Eltern-App „Koppeln erlauben (60 s)“ antippen, dann innerhalb einer Minute in Home Assistant auf „Weiter“. |

### Nach einem Update stimmt etwas nicht

Du kannst zu der Version zurück, die vorher auf der Box lief. Die Box muss dafür im Internet sein.

1. **Neu starten.** Tippe in der Eltern-App auf **Einstellungen › Neu starten** und probiere es noch einmal. Manchmal reicht das schon.
2. **Zurückgehen.** Öffne **Einstellungen › Updates** und tippe auf „Seit dem Update stimmt etwas nicht?“. Tippe dort auf
   „Vorige Version holen“ und bestätige.
3. **Warten.** Das dauert 5 bis 15 Minuten. Schalte die Box solange nicht aus. Sie startet von selbst neu.
4. **Nachsehen.** Unter „Andere Versionen“ steht bei „Installiert“ jetzt die Version von vorher.

Die Bibliothek, die Stellen in den Hörspielen und deine Einstellungen bleiben erhalten.

**Und danach?** Die Box meldet sich, sobald es eine neuere Version gibt als die, die Ärger gemacht hat.

> **Beim ersten Mal ist es anders:** Gehst du zu dev-0.0.18 oder einer älteren Version zurück, bietet dir die Box die neue Version
> gleich wieder an. Tippe dann nicht auf „Aktualisieren“, sonst ist der Fehler wieder da. Merk dir das Datum, das dort steht, und
> warte, bis eine Version mit einem späteren Datum kommt.

**Du findest „Seit dem Update stimmt etwas nicht?“ nicht?** Das kann drei Gründe haben:

- Die Box ist gerade nicht im Internet. Prüfe das WLAN und öffne die Seite noch einmal.
- Es läuft schon die Version von vorher: Du bist bereits zurückgegangen, oder die Box hat es von selbst getan.
- Es gibt keine ältere Version, zu der die Box zurück kann.

Sag uns bitte kurz Bescheid, was nicht stimmt: **Einstellungen › Problem melden**.

### Die Box startet nicht oder nichts geht mehr

Geh die Schritte der Reihe nach durch, bis die Box wieder läuft.

1. **Kurz warten.** Zeigt das Display ein Update an, lass die Box bis zu 30 Minuten in Ruhe. Ist es nur dunkel, tippe es an:
   Vielleicht hat es sich nur ausgeschaltet.
2. **Neu starten.** Halte den Taster 3 Sekunden gedrückt. Rührt sich nichts, zieh das Netzteil, warte eine Minute und stecke es
   wieder ein. Geht die Box nicht von selbst an, drücke kurz den Taster. Warte dann 5 Minuten.
3. **Strom prüfen.** Sitzt der Stecker fest? Probiere eine andere Steckdose.
4. **Karte prüfen.** Zieh das Netzteil, nimm die SD-Karte heraus, stecke sie fest wieder ein und starte noch einmal.
5. **Neue Karte nehmen.** Bleibt die Box dunkel oder hängt sie immer wieder, ist vielleicht die Karte kaputt. Nimm eine andere
   Karte und richte sie ein wie [am Anfang](#2-die-sd-karte-schreiben). Hebe die alte auf, sie wird dabei nicht verändert.

**Nach dem Einrichten der neuen Karte:**

- Spiele unter **Einstellungen › Backup & Zurücksetzen** dein Backup ein. Bibliothek, eigene Cover, Einstellungen, Spielzeit
  und die Stellen der Hörspiele sind dann wieder da, so wie am Tag des Backups.
- Diese Dinge machst du neu, weil sie nicht im Backup stehen: WLAN, Name, [Spotify verbinden](#5-spotify-verbinden),
  Kopfhörer koppeln, Passwort der Eltern-App und Home Assistant.

Startet die Box auch mit der neuen Karte nicht, liegt es wohl am Netzteil oder an einem Bauteil.

> **Damit es schnell geht:** Lade ab und zu ein Backup herunter, am besten nach größeren Änderungen, und lege eine zweite
> SD-Karte bereit. Ohne Backup musst du alles neu hinzufügen.
>
> **Hattest du vorher eine MuPiBox?** Mit ihrer alten Karte kann dein Kind sofort weiterhören, und du kümmerst dich später in
> Ruhe um die neue.

### Immer noch nicht?

Unter **Einstellungen › Problem melden** zeigt die Box selbst, wo es hakt, und gibt Tipps. Das **Handbuch** in der
Eltern-App beschreibt jede Funktion und hat eine Suche.

Oder frag nach: Schreib ein [Issue auf GitHub](https://github.com/fetredlwl/ZePoBox/issues). Hilfreich sind drei Dinge: was
du gemacht hast, was dann passiert ist und welche Version läuft (steht unter **Einstellungen › Name & Speicher**).

Kommt die Box gar nicht ins Netz, lass sie mindestens 5 Minuten laufen, schalte sie aus und stecke die Karte in den PC. Auf dem
Laufwerk „bootfs“ liegt die Datei `zepobox-bericht.txt`. WLAN-Namen und Adressen sind darin geschwärzt, sieh sie vor dem
Weitergeben trotzdem kurz durch.
