# Poweruser-Modus: Die Box testet sich selbst

Stand: 23.12.2026 · gebaut, am PC geprüft, auf einer echten Box noch nicht gelaufen.

Nur für die Box des Entwicklers. Sie spielt für ein paar Tage Kind und Eltern zugleich, tippt am Display, bedient die
Eltern-Seite, hört Radio, Podcast und Spotify, und schreibt in die Diagnose, was nicht stimmte. Die tägliche
Auswertung macht daraus Verbesserungen, und die Box holt sich die verbesserte Version von selbst.

## 1. Der Kreislauf

```
 04:10 / 12:10   Box holt das neueste Testpaket (und nach jedem Einschalten)
      │
 rund um die Uhr alle 4 Stunden eine Runde: 43 Tests, danach Neustart mitten im Hören (jedes zweite Mal
      │          fährt die ganze Box neu hoch)
      │          (die erste 10 Minuten nach dem Einschalten; Töne leise, höchstens 20 % und nie lauter
      │          als die Höchstlautstärke der Familie; nie, solange etwas spielt, das ein Mensch gestartet hat)
 nach 0 Uhr      Bericht des Tages geht verschlüsselt an die Empfangsstelle, wie bei jeder Box
      │
 10:07           tägliche Aufgabe am PC: abholen, auswerten. Teil „Poweruser-Tests“: welcher Test, welche Zeile,
      │          was in den Sekunden davor passierte
      ▼
 Fehler beheben → hochladen → GitHub baut beide Pakete → die Box holt das neue und prüft, ob es jetzt geht
```

## 2. Was getestet wird

| Rolle | Wie | Beispiele |
|---|---|---|
| **Kind** | echte Berührungen auf dem echten Fenster (`src/poweruser/finger.rs`) | Reiter, Kachel öffnen, Player-Knöpfe, Weiterhören, Suche tippen, Einstellungen, QR-Code, 70-mal wild tippen und wischen |
| **Eltern** | echte Anmeldung, dieselben Aufrufe wie vom Handy (`eltern.rs`) | jede Seite lesen, Einstellungen und Bibliothek ändern, zwei Handys zugleich, Schlaftimer, Ruhe sofort, Durchsage, Backup zurückspielen |
| **Angreifer** | dieselben Aufrufe ohne Anmeldung, ohne Schutzzeichen, mit Unsinn | muss 401, 403 bzw. 4xx geben |
| **Beide zugleich** | Finger und Handy im selben Augenblick | danach muss alles noch spielen |
| **Wiedergabe** | „spielt“ heißt: Zustand, die Stelle rückt vor, **und** am Ausgang ist Ton zu messen | Podcast, ARD, Radio, Spotify, schneller Wechsel, Pause, Titelwechsel, Titel aus der Liste, etwas anderes mitten im Vorspulen, Aufwachen nach Stille, Dauerlauf |
| **Box** | | wächst der Speicher in der zweiten Hälfte der Runde? weiß sie nach dem Neustart noch, wo es weitergeht? |

Ein Test, der scheitert, läuft sofort ein zweites Mal: *Fehler* heißt immer kaputt, *wackelig* heißt manchmal. Endet
das Programm mitten im Test, meldet es das beim nächsten Start (*abgebrochen*). Ohne Internet oder Spotify wird
*übersprungen*, nicht gemeckert. **Der Mensch hat Vorrang** (Rückmeldung 24.12.2026: Der Test spielte laut, während die
Familie hörte): Fasst jemand das Display an, bricht der laufende Test sofort ab und die Runde endet; was der Test
spielte, hört auf, außer das Kind hat gerade selbst etwas gewählt. Danach wartet der Test mindestens zehn Minuten und
fängt nicht an, solange etwas spielt oder angehalten ist. Nach dem Einschalten prüft er nichts: Wer die Box einschaltet,
will hören. Die Box selbst holt jeden Ausgang, der lauter als die Grenze der Eltern ist, nach wenigen Sekunden zurück.

### Ist wirklich etwas zu hören?

„Läuft gerade“ und trotzdem still: Das gab es auf einer echten Box. Darum misst jeder Wiedergabe-Test am Ausgang
(`src/poweruser/hoeren.rs`): Geht der Ton an ein echtes Tongerät, ist er dort nicht stumm, bewegt sich das Gerät, und wie
laut ist es? Bei leisen Stellen hört die Box länger hin (bis 20 Sekunden), statt gleich „still“ zu melden. Behalten wird
nur der Pegel als Zahl, eine Aufnahme entsteht nicht.

| Test | Was er nachstellt |
|---|---|
| `titel_liste` | Titel mit dem Finger wählen: vor, weit nach hinten, zurück, denselben noch einmal, aus der Pause. Richtiger Titel, zu hören, und wie lange es bis zum Ton dauert (vorläufige Grenze: 5 Sekunden) |
| `titel_reihenfolge` | Nach jedem Sprung steht das Album noch in seiner Reihenfolge da |
| `vorspulen` | Spotify spult stumm vor, und das Kind wählt schon ein anderes Album |
| `aufwachen` | Radio, Spotify und Podcast nach je 16 Sekunden Stille, jede Quelle nach jeder |
| `nach_hochfahren` | Der erste Ton nach dem Einschalten (läuft seit 24.12.2026 nicht mehr von selbst: Nach dem Einschalten will die Familie hören) |
| `ton_messbar` | Geht das Messen selbst? Sonst sähe „nicht gemessen“ aus wie „alles gut“ |

**Grenze:** Gemessen wird am **digitalen** Ausgang. Bleibt der Verstärker oder der Lautsprecher stumm, merkt es die Box
nicht; das hört nur ein Mensch. So steht es auch im Bericht.

**Nie angefasst:** WLAN, Bluetooth-Kopplung, Passwort, Spotify-Anmeldung, Home Assistant, Lampe, Ausschalten. Tippt der
Finger beim Toben auf so etwas, kommt der Befehl nicht durch (`finger::gesperrt`).

## 3. Hin und exakt zurück

**Hin** (`packaging/poweruser.sh`): Der ganze Datenordner der Box wird nicht kopiert, sondern **weggeschlossen**: Er
zieht nach `/var/lib/zepobox-vorher`, das nur root lesen kann. Das Testprogramm beginnt mit erfundenen Daten. Es bekommt
nur, was es zum Laufen braucht: Spotify-Zugang (Soloist, Schlüssel), Anmeldungen der Handys, Lampe und Taster. Bibliothek,
Name, Verlauf, Spielzeit, Wünsche, Spotify-Konto und Bilder sieht es nie. Hat `config.toml` die Bibliothek an einen anderen
Ort gelegt, nimmt das Testprogramm trotzdem nur seinen eigenen Ordner. Programm, Dienste und Boot-Einstellungen
kommen in eine Sicherung.

**Zurück** auf vier Wegen, immer mit demselben Ergebnis:

1. auf der Eltern-Seite ganz normal **Updates › Jetzt aktualisieren**, gleich aus welchem Kanal die Box ihre Updates holt (oder `tools\poweruser.ps1 -Zurueck`),
2. von selbst, wenn die Freigabe abläuft (höchstens 30 Tage),
3. von selbst, wenn die Karte in ein anderes Gerät kommt,
4. sofort, wenn das Testpaket beim Einschalten nicht startet.

Danach ist alles wie davor, auch die Programmversion. Das nächste normale Update bringt dann die neueste. Ausnahmen, die
bleiben: Pakete des Betriebssystems, die ein Testpaket nachinstalliert hat, und der letzte Testbericht, der noch
gesendet wird. Spotify kann nach dem Zurückgehen einmal eine neue Anmeldung verlangen, falls es den Zugang inzwischen
erneuert hat.

Jeder Schritt darf vom Stromausfall unterbrochen werden. `tests/poweruser.sh` bricht das Umschalten an jeder Stelle
einmal ab (über 50) und vergleicht danach jede Datei. Der Test läuft bei jedem Build.

## 4. Warum das nicht bei Freunden landet

| Was könnte passieren? | Was es verhindert |
|---|---|
| Ein Freund macht ein normales Update | Es kennt nur die Kanäle Stabil, Entwicklung und Letzter Tag ([updates.md](updates.md)). In deren Paketen **steckt das Testprogramm gar nicht** (eigene Übersetzung `--features poweruser`, eigene Vorabversion „poweruser“) |
| Er sucht einen Schalter | Es gibt keinen, weder am Display noch auf der Eltern-Seite |
| Er findet die Adresse zum Einschalten | Sie verlangt eine **Freigabe, unterschrieben mit dem Schlüssel des Entwicklers** (Ed25519). Der liegt mit Passwort nur auf dessen PC; in der Box steckt nur der Teil zum Prüfen |
| Er kopiert eine alte Freigabe | Sie gilt nur für **eine** Box (Kennung aus Karte und Gerät), nur zu einer Zahl, die die Box einmal nennt, und nur eine Stunde lang |
| Er lädt das Testpaket von GitHub und spielt es von Hand auf | Ohne gültige Freigabe verhält es sich wie das normale Programm und testet nichts |
| Ein Fehler in der Eltern-Seite lässt eine falsche Freigabe durch | Der Dienst mit root-Rechten prüft noch einmal selbst |
| Der Entwickler verschenkt seine Box oder Karte | Die Freigabe läuft ab, oder das Gerät passt nicht: Die Box geht von selbst zurück |
| Kein Schlüssel eingetragen | Der Modus ist überall gesperrt, GitHub veröffentlicht kein Testpaket |

Ehrliche Grenze: Wer auf seiner eigenen Karte root ist und das Programm selbst umbaut, kann damit alles tun, auch
testen. Das geschieht dann aber mit Absicht und nur auf seiner Box.

## 5. Am PC parallel dazu

`tools/poweruser.ps1` steuert die Box im Heimnetz und kann, einmal angemeldet, auch ohne Nachfrage laufen:

- `-Status`: Ergebnis je Test, was das Display zeigt (Seitennummer, Anzahl der Kacheln), ob es spielt
- `-Befehl 'test radio_spielt'`: einen Verdacht sofort nachprüfen, statt auf die nächste Runde zu warten
- `-Befehl 'tippe 400 230'`: selbst am Display tippen, während die Eltern-Seite offen ist
- `-Browser`: alle Seiten der Eltern-Seite im echten Browser gegen die echte Box (`tests/e2e/box.mjs`), während sich
  die Box am Display selbst testet

Die Antworten bestehen aus festen Wörtern und Zahlen: keine Namen, keine Titel, kein WLAN, keine Bilder. Erreichbar ist
das nur im Heimnetz und nur mit der Anmeldung an der Eltern-Seite. Von außen gibt es keinen Zugang.

## 6. Anleitung

1. **Einmal:** `tools\poweruser.ps1 -Einrichten` (Passwort ausdenken). Danach hochladen, damit der öffentliche Teil des
   Schlüssels ins Programm kommt. Den Ordner `.zepobox-entwickler` auf einen USB-Stick sichern.
2. Die Box normal aktualisieren.
3. **Einmal je Box:** `tools\poweruser.ps1 -Anmelden -Box zepobox` (Code am Display: WLAN-Zeichen halten, Eltern-Seite).
4. `tools\poweruser.ps1 -Ein -Tage 14`
5. Zurück: normales Update auf der Eltern-Seite.

## 7. Neue Tests

In `src/poweruser/pruefungen.rs` schreiben, Namen in `Test` (`src/diagnose/ereignis.rs`) und in `ALLE` eintragen.
Regel: Aus jedem Fehler, den ein Mensch findet, wird ein Test. `tests/e2e/runde.sh` fährt die ganze Runde am PC (vor jedem Release, nicht bei GitHub),
aufgeteilt auf mehrere Ersatz-Boxen zugleich, und macht danach die Gegenprobe: Mit eingebauten Fehlern, wie es sie auf
einer echten Box gab (`src/sim.rs`), müssen die Tests anschlagen.

Der erste Lauf am PC hat gleich einen echten Fehler gefunden: Der Stopp-Knopf in „Läuft gerade“ öffnete den Player,
statt anzuhalten (die Berührungsfläche des ganzen Feldes lag darüber).
Der Durchgang der Eltern-Seite zeigte außerdem, dass „Zustand“ sekundenlang leer bleiben konnte, während die Karte
schreibt, und dass die Box in dieser Zeit keine Ereignisse aufnahm. Beides ist behoben.
Die Tests der Titelliste fanden den nächsten: Beim Spielen legte das Display die Titelzeilen jede Sekunde neu an. Lag
dabei gerade ein Finger auf einer Zeile, ging das Tippen verloren. Auch das ist behoben.
