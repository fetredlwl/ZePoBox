// Handbuch der ZePoBox (wie das der MuPiBox): geht auch ohne Anmeldung, auf der Anmeldeseite unter „Handbuch“.
// Ändert sich eine Funktion, gehört der Text hier dazu.

const li = (...x) => `<ul class="help hb-list">${x.map((t) => `<li>${t}</li>`).join('')}</ul>`
const ol = (...x) => `<ol class="help steps">${x.map((t) => `<li>${t}</li>`).join('')}</ol>`
const p = (t) => `<p class="help">${t}</p>`
const h = (t) => `<h3>${t}</h3>`

// [Kennung, Symbol, Titel, Kurztext, Inhalt]
export const KAPITEL = [
  [
    'erste-schritte',
    'home',
    'Erste Schritte',
    'Einschalten, WLAN, Handy verbinden',
    h('Die Box einschalten') +
      p('Den Knopf an der Box kurz drücken. Zuerst blinkt die Lampe im Knopf und ein Startbild erscheint, nach etwa einer Minute ist die Startseite da.') +
      h('Eine neue Box einrichten') +
      ol(
        '<b>WLAN wählen</b> und das Passwort eintippen, oder „WPS-Taste“ antippen und am Router die WPS-Taste drücken.',
        'Der Box einen <b>Namen</b> geben. So heißt sie auch in der Spotify-App.',
        'Den <b>QR-Code</b> mit dem Handy scannen. Das Handy muss im selben WLAN sein (nicht im Gast-WLAN).',
        'Am Handy Spotify verbinden und die ersten Hörspiele hinzufügen.',
      ) +
      h('Die Eltern-App öffnen') +
      ol(
        'Am Display 3 Sekunden lang auf das <b>WLAN-Zeichen</b> oben rechts drücken.',
        '<b>„Eltern-App“</b> antippen.',
        'Den QR-Code scannen, oder die Adresse im Browser öffnen und den 6-stelligen Code eingeben.',
      ) +
      p('Das Gerät bleibt danach angemeldet. Wer sich ohne Display anmelden möchte, setzt unter Einstellungen › Anmeldung &amp; Passwort ein Passwort. Im Heimnetz reicht meist die Adresse <b>http://zepobox.local</b>. Bei zwei Boxen gibst du einer davon unter Einstellungen › Name &amp; Speicher eine andere Adresse; heißen dürfen beide gleich.') +
      h('So ist die Eltern-App aufgebaut') +
      li('<b>Start</b>: was gerade läuft, Lautstärke, Schlaftimer, Sofort-Aktionen und unter „Für dich“, was auf dich wartet.', '<b>Spielzeit</b>: Tageslimit, Ruhezeiten, Hör-Verlauf.', '<b>Bibliothek</b>: alles, was auf der Box ist. Darüber „Hinzufügen“, „Neuer Ordner“ und „Startseite sortieren“; unter „Mehr“ stehen Wünsche, Freigaben, Abos &amp; Alben und Spotify.', '<b>Einstellungen</b>: alles Übrige, mit Suchfeld.'),
  ],
  [
    'display',
    'touch',
    'Das Display bedienen',
    'Startseite, Player, Weiterhören',
    h('Startseite') +
      li(
        'Oben wählt das Kind <b>Hörspiele, Musik oder Radio & Podcasts</b>. Nicht gebrauchte Rubriken lassen sich ausblenden.',
        'Durch die Cover wischen. Ein Tipp auf das große Cover spielt es ab oder öffnet einen Ordner: Alben eines Künstlers, Folgen eines Podcasts, Treffer einer Spotify-Suche.',
        'Ein Tipp auf den <b>Namen</b> unter dem Cover liest ihn vor.',
        'Das <b>Uhr-Zeichen</b> öffnet „Weiterhören“: was zuletzt lief, geht an derselben Stelle weiter.',
        'Ist die Suche eingeschaltet, öffnet die <b>Lupe</b> die Suche am Display.',
      ) +
      h('Player') +
      li(
        'In der Mitte Pause und Weiter, daneben Titel zurück und vor, 30 Sekunden spulen und leiser oder lauter.',
        '<b>Titelliste</b>: ein Tipp auf „3 / 8“ oder langes Drücken auf das Cover.',
        '<b>Zufall</b> (gekreuzte Pfeile): mischt die Titel. Zu sehen bei Spotify in Musik und Radio & Podcasts, nicht bei Hörspielen.',
        '<b>Hören mit</b>: Ein Tipp auf das Zeichen oder die Prozente oben rechts öffnet die Auswahl zwischen Box und Bluetooth-Kopfhörern, mit Zustand und Akkustand (wenn der Kopfhörer ihn meldet). Dafür muss ein Gerät gekoppelt sein.',
        '<b>Zurück</b>: Ob die Musik dabei weiterläuft oder aufhört, stellst du unter Einstellungen › Helligkeit &amp; Bedienung ein.',
        '<b>„Vom Handy gestartet“</b>: Jemand hat in der Spotify-App etwas auf der Box gestartet, das nicht in der Bibliothek steht. Spielzeit und Ruhezeit gelten auch dafür.',
      ) +
      h('Zeichen und Sperren') +
      li('Bei Tageslimit oder Ruhezeit erscheint ein schlafendes Maskottchen. Pause und Lautstärke gehen weiter, etwas Neues starten nicht.', 'Ab 10 Minuten Rest zeigt das Display die verbleibende Zeit.'),
  ],
  [
    'inhalte',
    'plus',
    'Etwas hinzufügen',
    'Spotify, Podcasts, ARD, Radio',
    p('Bibliothek › <b>Hinzufügen</b>. Auf der Box liegt immer ein Link: zu einem Album, einer Sendung oder einem Sender. Sie zeigt ihn sofort am Display.') +
      li(
        '<b>Auf Spotify suchen</b>: Alben, Titel, Playlists und Künstler. Bei einem Künstler einzelne Alben wählen oder alle abonnieren.',
        '<b>Podcasts suchen</b>: Podcasts und Sendungen von ARD Sounds (früher ARD Audiothek). Neue Folgen kommen von selbst.',
        '<b>Erst reinhören</b>: beim Hinzufügen eines Podcasts „Folgen ansehen und reinhören“ antippen. Die Folge spielt am Handy, die Box bleibt still. (Podcasts von Spotify nur in der Spotify-App.)',
        '<b>Radiosender suchen</b>: nur Sender, die die Box auch spielt.',
        '<b>Link einfügen</b>: in der Spotify-App „Teilen › Link kopieren“, oder die Adresse eines Podcast-Feeds.',
        '<b>Spotify-Suche als Kachel</b>: ein festes Suchwort. Das Kind tippt die Kachel an und sieht die Treffer.',
      ) +
      h('Ordnen') +
      li('<b>Ordner</b>: Bibliothek › „Neuer Ordner“, Namen eintragen und auswählen, was hinein soll, z. B. alle Radiosender. Alles darin liegt am Display hinter einem Cover. Beim Hinzufügen geht es auch gleich: im Feld „Ordner“.', 'Einen Ordner in der Bibliothek antippen: Einträge hinzufügen, herausnehmen oder ihn umbenennen. Auch beim einzelnen Eintrag steht das Feld „Ordner“.', 'Ein Tipp auf einen Eintrag öffnet ihn: Name, Rubrik, Cover, Reihenfolge und welche Folgen das Display zeigt.', 'Sortieren am Display (langes Drücken auf ein Cover) schaltest du unter Einstellungen › Suche &amp; Wünsche ein.') +
      h('Folgen auf der Box speichern') +
      p('Beim Eintrag eines Podcasts „Auf der Box speichern“ wählen, z. B. die 3 neuesten Folgen. Die Box lädt sie von selbst nach und räumt alte weg. Ohne WLAN zeigt sie nur die gespeicherten. Unter „Folgen ansehen“ lassen sich auch einzelne Folgen speichern. Spotify erlaubt das Speichern nicht.'),
  ],
  [
    'spotify',
    'music',
    'Spotify',
    'Verbinden, automatisch holen, Abos, Anmeldung',
    h('Damit die Box Spotify spielt') +
      p('Nötig ist <b>Spotify Premium</b>. Unter Einstellungen › Spotify (auch in der Bibliothek) führt die Box durch die Einrichtung: Schlüssel eintragen, dann in der Spotify-App das Gerät mit dem Namen der Box wählen und kurz etwas abspielen.') +
      h('Suchen') +
      p('Für die Suche braucht die Box eine eigene, kostenlose „App“ bei Spotify (Client ID und Client Secret). Die Seite führt dich in fünf Schritten hin, mit einer Skizze zu jedem.') +
      h('Automatisch von Spotify holen') +
      p('Playlists in deinem Spotify-Konto, deren Name mit dem Namen der Box beginnt (z. B. „ZePoBox Hörspiele“), landen von selbst auf der Box, jedes Album als eigener Eintrag. Steht „Hörspiel“ im Namen, kommen sie zu den Hörspielen. Die Box sieht einmal am Tag nach; „Jetzt holen“ holt Neues sofort.') +
      p('Fragt die Box zu oft, macht Spotify eine Pause und nennt selbst, wie lange. Die Seite zeigt dann Tag und Uhrzeit. Was auf der Box ist, spielt weiter.') +
      li('<b>Doppelt vorhanden</b>: Einträge, die du von Hand angelegt hast und die auch in einer Playlist stehen. Das automatische Holen lässt sie in Ruhe, bis du „Automatisch verwalten“ antippst.', 'Löschst du einen automatisch geholten Eintrag, kommt er nicht wieder. „Zurückholen“ macht das rückgängig.') +
      h('Künstler-Abo') +
      p('Neue Alben einer Hörspielreihe kommen von selbst dazu: Künstler suchen, öffnen, „Ganzen Künstler abonnieren“. Die ersten Alben sind gleich da, bei großen Reihen holt die Box die übrigen nach und nach. Ändern und beenden: Bibliothek › Mehr › Abos &amp; Alben. Bei Musik kommen auch Singles und EPs mit; umstellen lässt sich das im Abo unter „Auch Singles und EPs“.') +
      h('Anmeldung nach einem halben Jahr erneuern') +
      p('Spotify lässt die Verbindung für das automatische Holen 180 Tage gelten. Verlängern kann das nur ein Mensch, nicht die Box. Sie erinnert dich 14 Tage vorher auf der Startseite; dann einmal „Neu mit Spotify verbinden“ antippen.'),
  ],
  [
    'spielzeit',
    'time',
    'Spielzeit',
    'Limits, Ruhezeiten, Schlaftimer, Verlauf',
    li(
      '<b>Tageslimit</b>: Zeit je Wochentag. 0 sperrt den Tag. „Mehrere Tage auf einmal“ setzt dieselbe Zeit z. B. für Mo–Fr. Unter „Mehr“: ob der Titel oder das Album noch zu Ende laufen darf, wenn die Zeit um ist, und um wie viel Uhr der neue Tag beginnt.',
      '<b>Ruhezeiten</b>: Zeiten, in denen die Box nichts Neues spielt, z. B. „Gute Nacht“ von 19:30 bis 6:30 Uhr.',
      '<b>Sofort-Aktionen</b>: „+15 min“, „Ruhe sofort“ (30 Minuten, 1 Stunde oder bis 7 Uhr früh; die Musik wird leiser und stoppt nach etwa 20 Sekunden) und „Durchsage“ (die Box spricht deinen Text). Auf der Seite „Spielzeit“ wählst du zuerst die Dauer, dann „länger hören“, „ohne Sperre“ oder „Pause“.',
      '<b>Schlaftimer</b>: Die Musik wird am Ende leiser, dann geht die Box aus.',
      '<b>Hör-Verlauf</b>: was wann wie lange lief, 30 Tage lang. Er bleibt auf der Box.',
    ),
  ],
  [
    'suche',
    'search',
    'Suche und Wünsche des Kindes',
    'Lupe am Display, Freigaben',
    p('Ab Werk aus. Unter Einstellungen › Suche &amp; Wünsche schaltest du jeden Teil einzeln ein. Alles außer „Nur in der Suche“ und dem Sortieren braucht „Suche auf dem Display“.') +
      h('Suche auf dem Display') +
      p('Eine Lupe oben links auf der Startseite öffnet eine Suche mit Bildschirmtastatur. Gesucht wird in der Bibliothek der Box, in den sichtbaren Rubriken, und in den Freigaben.') +
      h('Freigaben: „Nur in der Suche“') +
      p('Beim Hinzufügen eines Albums, Künstlers, Podcasts oder einer Playlist gibt es dann den Knopf „Nur in der Suche“. Der Eintrag steht nicht auf der Startseite; das Kind findet ihn mit der Lupe und holt ihn sich selbst. Schaltest du den Knopf wieder aus, bleiben die Freigaben erhalten, und die Suche findet sie weiter. Ansehen und entfernen: Bibliothek › Mehr › Freigaben.') +
      h('Wünsche aus Spotify') +
      p('Eine Kachel „Bei Spotify suchen“ in der Suche findet Alben, Künstler und Podcasts. Das Kind wünscht sich etwas und wählt die Rubrik. Auf die Box kommt es erst, wenn du es unter Bibliothek › Mehr › Wünsche freigibst: auf die Startseite, in die Rubrik, die das Kind gewählt hat. Die Freigabe bleibt: Das Kind kann es selbst entfernen und über die Suche wieder holen, bis du sie widerrufst. Auf jedem Cover steht, was es ist: „Song“, „Album“, „Playlist“ oder „Podcast“; Künstler sind rund. Eine Single mit nur einem Titel führt Spotify als Album, die Box zeigt sie als Song. Spotify wird erst beim Tippen auf die Kachel gefragt, jeweils 10 Treffer; jede Seite merkt sich die Box einen Tag.') +
      h('Einzelne Songs und Playlists') +
      li(
        '<b>Einzelne Songs aus Spotify</b>: Die Suche findet auch Songs, nie solche mit anstößigem Text. Kann das Kind den Song schon hören, legt es ihn gleich in eine seiner Playlists auf der Startseite; sonst wünscht es ihn sich für eine davon. Braucht „Wünsche aus Spotify“.',
        '<b>Playlists in der Suche</b>: Eine Kachel „Playlists“ zeigt die Playlists, die du freigegeben hast (Hinzufügen › Auf Spotify suchen › Meine Playlists › „Nur in der Suche“). Das Kind hört sie an und holt sie selbst auf die Startseite. Songs kommen nur in Playlists, die dem Konto der Box selbst gehören.',
        '<b>Kind darf Playlists anlegen</b>: Hinter der Kachel „Playlists“ legt das Kind mit „Neue Playlist“ eine eigene, private Playlist im Spotify-Konto der Box an und holt sie in eine Rubrik seiner Wahl. Wie viele am Tag, stellst du ein.',
        '<b>Kind darf eigene Playlists löschen</b>: nur, was es am Display selbst angelegt hat. Unter „Einträge verwalten“ gibt es dann „Ganz löschen“, mit einer Nachfrage. Aus: Es kann sie nur von der Startseite nehmen.',
      ) +
      h('Podcasts und Radio für Kinder') +
      li('<b>Podcasts</b>: Eine Kachel sucht nur in den Rubriken für Kinder (Apples Podcast-Verzeichnis und ARD Sounds).', '<b>Radio</b>: nur Sender, die als Kinderradio eingetragen sind (radio-browser.info).', 'Was das Kind hier findet, hört es gleich an oder holt es selbst auf die Startseite, beides <b>ohne deine Freigabe</b>.') +
      h('Eigene Playlists sortieren') +
      li('<b>Kind darf eigene Playlists sortieren</b>: Das Kind öffnet im Player die Titelliste, drückt lange auf ein Lied und zieht es an seinen Platz. „Fertig“ beendet das Sortieren. Die neue Reihenfolge gilt auch bei Spotify, das laufende Lied spielt zu Ende.', 'Das geht nur mit Playlists, die dem Spotify-Konto der Box gehören. Bei Podcasts, Alben, fremden Playlists und bei „Zufall“ sagt die Box dem Kind freundlich, warum nicht.', 'Beim ersten Einschalten fragt die Eltern-App nach einer neuen Anmeldung bei Spotify: Die Box braucht das Recht, Playlists zu ändern.') +
      h('Startseite sortieren') +
      p('Lange auf ein Cover drücken, dann an seinen Platz ziehen. „A–Z“ sortiert wieder alphabetisch. Neues kommt nach vorne.') +
      p('Darf dein Kind nicht sortieren, oder ist die Einfache Ansicht an, sortierst du: <b>Bibliothek › Startseite sortieren</b> (auch unter Einstellungen › Startseite &amp; Player). Beim Umschalten bleibt die Reihenfolge stehen.') +
      h('Selbst Geholtes wegnehmen') +
      p('Drückt dein Kind auf der Startseite lange auf etwas, das es sich selbst geholt hat, erscheint daran ein rotes Kreuz. Nach der Frage „Entfernen?“ ist es weg. Was du hinzugefügt hast, bekommt kein Kreuz: Tippt dein Kind darauf, sagt die Box, dass es dich fragen soll. Liegt es in einem Ordner mit anderem, sucht das Kind erst aus, was weg soll. Das geht immer, nur nicht in der Einfachen Ansicht.'),
  ],
  [
    'ton',
    'vol',
    'Ton und Kopfhörer',
    'Hörschutz, Lautstärke angleichen, Bluetooth',
    li(
      '<b>Maximum (Hörschutz)</b>: lauter wird die Box nie, auch nicht über die Eltern-App.',
      '<b>Eigenes Maximum für Kopfhörer</b>: gilt, solange über Bluetooth gespielt wird.',
      '<b>Lautstärke angleichen</b>: macht leise Podcasts und Sender lauter und laute leiser, „Sanft“ oder „Kräftig“. Spotify bleibt, wie es ist. Auf einem Raspberry Pi 3 kann es beim Start kurz ruckeln.',
      '<b>Beim Einschalten</b>: eine feste Lautstärke oder wie zuletzt. Mit fester Lautstärke startet auch jeder neu verbundene Kopfhörer damit, egal wie laut er vorher am Handy war.',
      '<b>Kopfhörer zu leise oder zu laut?</b> Lauter und leiser regelt nur die Box. Stelle den Kopfhörer einmal an seinen eigenen Tasten auf eine mittlere Lautstärke, danach alles an der Box.',
    ) +
      p('Alles unter Einstellungen › Lautstärke.') +
      h('Kopfhörer koppeln') +
      ol('Den Kopfhörer in den Kopplungsmodus bringen (meist lange drücken, bis er blinkt).', 'Einstellungen › Kopfhörer &amp; Bluetooth › <b>Suchen</b>, dann <b>Koppeln</b>. Geht auch am Display.', 'Im Player zwischen Lautsprecher und Kopfhörer wechseln.') +
      p('Steht bei der Suche „Unbekanntes Tongerät 44:55“, hat der Kopfhörer seinen Namen noch nicht genannt. Koppeln geht trotzdem.') +
      p('„Automatisch verbinden“ (ab Werk an): Geht ein gekoppelter Kopfhörer oder Lautsprecher in der Nähe an, verbindet er sich von selbst. Verbindet er sich nicht gleich, tippe ihn im Player unter „Hören mit“ an.') +
      p('Am Display öffnet ein Tipp auf die Lautstärke oben im Player „Hören mit“, sobald ein Gerät gekoppelt ist.') +
      p('Soll das Kind das nicht selbst können: Einstellungen › Kopfhörer &amp; Bluetooth › „Box oder Kopfhörer am Display wählen“ ausschalten.'),
  ],
  [
    'einfach',
    'grid',
    'Einfache Ansicht für kleine Kinder',
    'Große Bilder und Knöpfe, kaum Text',
    p('Für Kinder, die noch nicht lesen (etwa 3 bis 7 Jahre). Einschalten: Einstellungen › Startseite &amp; Player › „Einfache Ansicht“. Ab Werk ist sie aus.') +
      li(
        '<b>Startseite</b>: ein großes Cover, daneben Pfeile zum Blättern. Antippen spielt, ein Tipp auf den Namen liest ihn vor.',
        '<b>Player</b>: Pause, vor und zurück, leiser und lauter. Alle fünf Balken voll heißt: Lauter lässt es deine Höchstlautstärke nicht zu.',
        '<b>Restzeit</b>: Eine Scheibe wird immer kleiner. Voll steht sie für eine Stunde oder mehr.',
        '<b>Etwas geht nicht</b>: Das Bild sagt „hol einen Großen“, der grüne Haken schließt es. Klein darunter steht der Grund für dich.',
        '<b>Tageslimit erreicht</b>: Tippt dein Kind auf die Figur, liest die Box den Text vor.',
        '<b>Ohne Cover</b>: Die Box malt ein einfaches Bild, für jeden Eintrag immer dasselbe.',
      ) +
      p('Suche, Sortieren, Wegnehmen, Titelliste und Spulen sind dann auf der Box ausgeblendet. In der Eltern-App fehlen solange die Einstellungen, die nicht wirken: die Schalter für Suche, Wünsche und Sortieren, „Cover im Bogen“ und die Scrollleiste. Offene Wünsche kannst du weiter freigeben. Die Startseite sortierst solange du: Bibliothek › Startseite sortieren.') +
      p('Alles bleibt gespeichert und kommt zurück, sobald du die Einfache Ansicht ausschaltest.'),
  ],
  [
    'aussehen',
    'pal',
    'Aussehen und Anzeige',
    'Farben, Bilder, Helligkeit, Texte',
    li(
      '<b>Farben</b>: wie das Display aussieht; ein Tipp stellt sofort um.',
      '<b>Startseite &amp; Player</b>: ein großes Cover oder drei gleich große, Scrollleiste, Kopfzeile.',
      '<b>Startbild</b>: beim Hochfahren, beim Update und beim Ausschalten; auch ein eigenes Foto.',
      '<b>Texte am Display</b>: was bei Tageslimit und Ruhezeit dasteht.',
      '<b>Helligkeit &amp; Bedienung</b>: Helligkeit, abends dunkler, Rubriken, Haltezeiten, Podcasts. Manche Displays (z. B. Waveshare) flackern unter 100 %.',
    ),
  ],
  [
    'strom',
    'power',
    'Ein- und Ausschalten',
    'Knopf, Lampe, von selbst aus',
    li(
      '<b>Ausschalten</b>: den Knopf an der Box gedrückt halten (ab Werk 3 Sekunden), oder über die Einstellungen am Display oder in der Eltern-App. Erst danach den Strom trennen.',
      '<b>Von selbst aus</b>: wenn eine Weile nichts läuft und niemand etwas drückt.',
      '<b>Lampe im Knopf</b>: hell bei leuchtendem Display, gedimmt, wenn es dunkel ist; beim Ausschalten blinkt sie. Helligkeit und Anschluss (GPIO) stehen unter Einstellungen › Von selbst ausschalten › „Lampe im Knopf“. Ein anderer Anschluss gilt nach einem Neustart.',
    ),
  ],
  [
    'netz',
    'wifi',
    'WLAN und Sicherheit',
    'Verbinden, verstecktes WLAN, Passwort, HTTPS',
    p('Einstellungen › WLAN:') +
      li(
        '<b>Verbinden</b>: WLAN antippen und das Passwort eingeben. Die Box merkt es sich.',
        '<b>Anderes WLAN</b>: ein WLAN, das seinen Namen nicht zeigt, oder per WPS-Taste am Router.',
        '<b>Passwort ändern</b>: das Passwort eines gespeicherten WLANs ändern, z. B. nach einem neuen Router.',
        '<b>WLAN neu starten</b>: hilft, wenn die Box das WLAN verloren hat. Hängt es, versucht sie das auch von selbst.',
        '<b>Eingebautes WLAN</b> (unter „Mehr“, nur mit WLAN-Stick): aus heißt, die Box nutzt nur den Stick. Ohne Stick bleibt das eingebaute WLAN immer an.',
      ) +
      h('Sicherheit') +
      li('Die Eltern-App antwortet nur Geräten im Heimnetz.', 'Unter „Sichere Verbindung (HTTPS)“ steht, wie ein Gerät dem Zertifikat der Box vertraut. Dann warnt der Browser nicht mehr.', 'Unter „Anmeldung &amp; Passwort“ siehst du alle angemeldeten Geräte und kannst sie abmelden.'),
  ],
  [
    'wartung',
    'save',
    'Backup, Updates, Umzug',
    'Sichern, einspielen, von und zur MuPiBox',
    h('Backup') +
      p('Einstellungen › Backup &amp; Zurücksetzen › <b>Backup herunterladen</b>. „Backup einspielen“ holt alles zurück. Darin sind Bibliothek, eigene Cover, Einstellungen und Spielzeit, aber weder Passwort noch Spotify-Schlüssel.') +
      h('Von einer MuPiBox zur ZePoBox') +
      ol('An der MuPiBox: Einstellungen › Backup, das Backup der <b>Einstellungen</b> herunterladen (eine ZIP-Datei).', 'Hier: Einstellungen › Backup &amp; Zurücksetzen › Datei wählen › <b>Backup einspielen und Einträge ersetzen</b>.', 'Die Seite sagt, was übernommen wurde und was es hier nicht gibt (z. B. eigene Dateien, TIDAL).') +
      h('Von der ZePoBox zur MuPiBox') +
      ol('Hier: Einstellungen › Backup &amp; Zurücksetzen › „Backup für eine MuPiBox“, dann <b>Backup für die MuPiBox</b> herunterladen.', 'An der MuPiBox unter Einstellungen › Backup wiederherstellen.', 'Dort kurz Passwort und Ton-Ausgabe ansehen.') +
      p('In dieser Datei stehen wie bei der MuPiBox auch die Spotify-Zugangsdaten. Bitte sicher aufheben. Einzelne Lieder nimmt sie nicht mit, und Podcasts liegen dort nicht mehr in einem Ordner. Was das bei dir betrifft, steht vor dem Herunterladen da.') +
      h('Updates') +
      p('Gibt es eine neue Version, steht das auf der Startseite. Einstellungen › Updates › „Aktualisieren“: Das dauert 5 bis 15 Minuten, dabei nicht ausschalten. Startet die neue Version nicht, kommt die vorige von selbst zurück. Läuft sie, macht aber Ärger: siehe „Wenn etwas nicht geht“.') +
      p('„Aktualisieren“ holt auch die <b>Sicherheits-Updates</b> des Betriebssystems, und zwar sofort, bei einer neuen ZePoBox gleich nach dieser. Musik kann dabei weiterlaufen. Bitte nicht den Stecker ziehen. Schaltest du die Box aus, während gerade eingespielt wird, geht sie danach aus (spätestens nach 15 Minuten). Unter Updates steht der „System-Stand“. Ist er älter als 30 Tage, erinnert dich die Startseite. Von selbst holt die Box nichts.') +
      p('Unter „Andere Versionen“ wählst du, woher die Box ihre Versionen holt:') +
      li('<b>Stabil</b>: die geprüfte Version für den Alltag. Sie heißt v1.0, v1.1 …', '<b>Entwicklung</b>: der allerneueste Stand, kann Fehler haben.', '<b>Fester Entwicklungsstand</b>: ein festgehaltener Entwicklungsstand mit Datum im Namen.') +
      p('Die nächsten Updates kommen aus dem Kanal, den du zuletzt installiert hast. Manche Boxen bieten nur „Stabil“ an: Das wurde beim Bau ihrer SD-Karte so festgelegt.'),
  ],
  [
    'hilfe',
    'info',
    'Wenn etwas nicht geht',
    'Kein Ton, kein WLAN, Spotify spielt nicht',
    h('Die Eltern-App öffnet sich nicht') +
      ol('Ist die Box an und das Handy im selben WLAN (nicht im Gast-WLAN)?', 'Am Display unter „Eltern-App“ steht die richtige Adresse. Sie kann sich ändern.', 'Router und Box einmal neu starten.') +
      h('Nach einem Update stimmt etwas nicht') +
      ol('Die Box einmal neu starten. Manchmal reicht das schon.', 'Einstellungen › Updates › „Seit dem Update stimmt etwas nicht?“ › <b>Vorige Version holen</b>. So kommt die Version wieder, die vorher auf der Box lief. Die Box braucht dafür Internet.', '5 bis 15 Minuten warten, dabei nicht ausschalten.') +
      p('Bibliothek, Hörstände und Einstellungen bleiben. Die Box meldet sich, sobald es eine neuere Version gibt als die mit dem Fehler. Nur wenn du zu dev-0.0.18 oder älter zurückgehst, bietet sie die mit dem Fehler gleich wieder an: Dann nicht „Aktualisieren“ antippen, sondern auf eine Version mit späterem Datum warten.') +
      p('Fehlt die Zeile „Seit dem Update stimmt etwas nicht?“, ist die Box gerade nicht im Internet, es läuft schon die Version von vorher, oder es gibt keine ältere.') +
      h('Kein Ton') +
      li('Lautstärke und Maximum ansehen.', 'Im Player prüfen, ob „Hören mit“ auf einem Kopfhörer steht.', 'Läuft etwas und bleibt trotzdem stumm: noch nicht neu starten, sondern unter Einstellungen › Protokolle zuerst „Ton“ herunterladen.', 'Dann die Box neu starten.') +
      h('Spotify spielt nicht') +
      li('Hat das Konto Premium, und spielt es gerade nicht auf einem anderen Gerät? Spotify spielt immer nur an einer Stelle.', 'Einstellungen › Neu starten › „Spotify neu starten“.', 'Steht auf der Startseite ein Hinweis zu Spotify? Antippen, er führt zur richtigen Stelle.') +
      h('Ein Podcast lädt nicht') +
      li('Der Anbieter kann kurz nicht erreichbar sein. Später noch einmal versuchen.', 'Gespeicherte Folgen spielen auch ohne WLAN.') +
      h('Neue Playlist taucht nicht auf') +
      li('Beginnt ihr Name mit den Wörtern, die du unter „Automatisch von Spotify holen“ eingestellt hast?', 'Bibliothek › Mehr › Spotify › „Jetzt holen“.') +
      h('„Beschädigt“ oder „nicht gespeichert“') +
      li('Die Box hält Kopien der wichtigen Dateien und nimmt sie von selbst. Sieh kurz nach, ob etwas fehlt.', 'Passiert das öfter, ist vielleicht die Speicherkarte voll oder defekt.') +
      h('Nichts davon hilft') +
      p('Einstellungen › <b>Problem melden</b> zeigt, wo es hakt, und „Problem jetzt melden“ schickt einen anonymen Bericht. Unter „Protokolle“ steht, was die Box zuletzt gemeldet hat. Bleibt der Ton weg, obwohl etwas läuft: noch nicht neu starten, sondern dort zuerst „Ton“ herunterladen.'),
  ],
]

const text = (html) => html.replace(/<[^>]*>/g, ' ').replace(/&amp;/g, '&').toLowerCase()

/** Zeigt das Handbuch in `main`: Übersicht mit Suche, ein Tipp öffnet ein Kapitel */
export function zeigeHandbuch(main, { icon, esc }) {
  const zeile = ([id, symbol, titel, kurz]) =>
    `<button class="navrow" data-kap="${id}"><span class="tile">${icon(symbol, 18)}</span><span class="lbl"><b>${titel}</b><small>${kurz}</small></span><span class="chev">${icon('chevron', 18)}</span></button>`
  const liste = (treffer) =>
    treffer.length ? `<section class="card nav-card"><div class="navlist">${treffer.map(zeile).join('')}</div></section>` : '<section class="card"><p class="help">Nichts gefunden.</p></section>'
  const uebersicht = (wort = '') => {
    main.innerHTML = `<div class="search">${icon('search')}<input class="input" id="hb-q" type="search" placeholder="Im Handbuch suchen" aria-label="Im Handbuch suchen" autocomplete="off" value="${esc(wort)}"></div><div id="hb-liste"></div>`
    const q = main.querySelector('#hb-q')
    const zeichnen = () => {
      const w = q.value.trim().toLowerCase()
      const kasten = main.querySelector('#hb-liste')
      kasten.innerHTML = liste(KAPITEL.filter(([, , titel, kurz, inhalt]) => !w || text(`${titel} ${kurz} ${inhalt}`).includes(w)))
      for (const b of kasten.querySelectorAll('[data-kap]')) b.onclick = () => kapitel(b.dataset.kap, q.value)
    }
    q.oninput = zeichnen
    zeichnen()
  }
  const kapitel = (id, wort) => {
    const i = KAPITEL.findIndex((k) => k[0] === id)
    const [, , titel, , inhalt] = KAPITEL[i]
    const weiter = KAPITEL[i + 1]
    main.innerHTML = `<section class="card hb"><h2>${titel}</h2>${inhalt}</section>
      <div class="btns"><button class="btn" id="hb-alle">${icon('back', 18)}Alle Kapitel</button>${weiter ? `<button class="btn" id="hb-weiter">Weiter: ${weiter[2]}</button>` : ''}</div>`
    main.querySelector('#hb-alle').onclick = () => uebersicht(wort)
    const w = main.querySelector('#hb-weiter')
    if (w) w.onclick = () => kapitel(weiter[0], wort)
    window.scrollTo(0, 0)
  }
  uebersicht()
}
