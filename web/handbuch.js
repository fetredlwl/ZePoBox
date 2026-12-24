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
      p('Den Taster kurz drücken. Zuerst blinkt die Lampe im Taster und ein Startbild erscheint, nach etwa einer Minute ist die Startseite da.') +
      h('Eine neue Box einrichten') +
      ol(
        '<b>WLAN wählen</b> und das Passwort eintippen, oder „WPS-Taste“ antippen und am Router die WPS-Taste drücken.',
        'Der Box einen <b>Namen</b> geben. So heißt sie auch in der Spotify-App.',
        'Den <b>QR-Code</b> mit dem Handy scannen. Das Handy muss im selben WLAN sein (nicht im Gast-WLAN).',
        'Am Handy Spotify verbinden und die ersten Hörspiele hinzufügen.',
      ) +
      h('Die Eltern-Seite öffnen') +
      ol(
        'Am Display 3 Sekunden lang auf das <b>WLAN-Zeichen</b> oben rechts drücken.',
        '<b>„Eltern-Seite“</b> antippen.',
        'Den QR-Code scannen, oder die Adresse im Browser öffnen und den 6-stelligen Code eingeben.',
      ) +
      p('Das Gerät bleibt danach angemeldet. Wer sich ohne Display anmelden möchte, setzt unter Einstellungen › Passwort &amp; Anmeldung ein Passwort. Im Heimnetz reicht meist die Adresse <b>http://zepobox.local</b>. Bei zwei Boxen gibst du einer davon unter Einstellungen › Über die Box eine andere Adresse; heißen dürfen beide gleich.') +
      h('So ist die Eltern-Seite aufgebaut') +
      li('<b>Start</b>: was gerade läuft, Lautstärke, Schlaftimer, Sofort-Aktionen und Hinweise.', '<b>Spielzeit</b>: Tageslimits, Ruhezeiten, Hör-Verlauf.', '<b>Bibliothek</b>: alles, was auf der Box ist, und „Hinzufügen“.', '<b>Einstellungen</b>: alles Übrige, mit Suchfeld.'),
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
        '<b>Zurück</b>: Ob die Musik dabei weiterläuft oder aufhört, stellst du unter Einstellungen › Lautstärke ein.',
      ) +
      h('Zeichen und Sperren') +
      li('Bei Tageslimit oder Ruhezeit erscheint ein schlafendes Maskottchen. Pause und Lautstärke gehen weiter, etwas Neues starten nicht.', 'Ab 10 Minuten Rest zeigt das Display die verbleibende Zeit.'),
  ],
  [
    'inhalte',
    'plus',
    'Inhalte hinzufügen',
    'Spotify, Podcasts, ARD, Radio',
    p('Bibliothek › <b>Hinzufügen</b>. Auf der Box liegt immer ein Link: zu einem Album, einer Sendung oder einem Sender. Sie zeigt ihn sofort am Display.') +
      li(
        '<b>Auf Spotify suchen</b>: Alben, Titel, Playlists und Künstler. Bei einem Künstler einzelne Alben wählen oder alle abonnieren.',
        '<b>Podcasts suchen</b>: Podcasts und Sendungen der ARD Audiothek. Neue Folgen kommen von selbst.',
        '<b>Erst reinhören</b>: beim Hinzufügen eines Podcasts „Folgen ansehen und reinhören“ antippen. Die Folge spielt am Handy, die Box bleibt still. (Podcasts von Spotify nur in der Spotify-App.)',
        '<b>Radiosender suchen</b>: nur Sender, die die Box auch spielt.',
        '<b>Link einfügen</b>: in der Spotify-App „Teilen › Link kopieren“, oder die Adresse eines Podcast-Feeds.',
        '<b>Spotify-Suche als Kachel</b>: ein festes Suchwort. Das Kind tippt die Kachel an und sieht die Treffer.',
      ) +
      h('Ordnen') +
      li('<b>Ordner</b>: Bibliothek › „Neuer Ordner“, Namen eintragen und auswählen, was hinein soll, z. B. alle Radiosender. Alles darin liegt am Display hinter einem Cover. Beim Hinzufügen geht es auch gleich: „In einem Ordner“.', 'Einen Ordner in der Bibliothek antippen: Einträge hinzufügen, herausnehmen oder ihn umbenennen. Auch beim einzelnen Eintrag steht das Feld „Ordner oder Künstler“.', 'Ein Tipp auf einen Eintrag öffnet ihn: Name, Rubrik, Cover, Reihenfolge und welche Folgen das Display zeigt.', 'Sortieren am Display (langes Drücken auf ein Cover) schaltest du unter Einstellungen › Display &amp; Bedienung ein.') +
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
      p('Für die Suche braucht die Box eine eigene, kostenlose „App“ bei Spotify (Client ID und Client Secret). Die Seite zeigt jeden Schritt.') +
      h('Automatisch von Spotify holen') +
      p('Playlists in deinem Spotify-Konto, deren Name mit dem Namen der Box beginnt (z. B. „ZePoBox Hörspiele“), landen von selbst auf der Box, jedes Album als eigene Kachel. Steht „Hörspiel“ im Namen, kommen sie zu den Hörspielen. Die Box sieht einmal am Tag nach; „Jetzt abgleichen“ holt Neues sofort.') +
      p('Fragt die Box zu oft, macht Spotify eine Pause und nennt selbst, wie lange. Die Seite zeigt dann Tag und Uhrzeit. Was auf der Box ist, spielt weiter.') +
      li('<b>Konflikte</b>: Einträge, die du von Hand angelegt hast und die auch in einer Playlist stehen. Das automatische Holen lässt sie in Ruhe, bis du „Vom Sync verwalten“ antippst.', 'Löschst du einen abgeglichenen Eintrag, kommt er nicht wieder. „Zurückholen“ macht das rückgängig.') +
      h('Künstler-Abo') +
      p('Neue Alben einer Hörspielreihe kommen von selbst dazu: Künstler suchen, öffnen, „Ganzen Künstler abonnieren“. Bei Musik kommen auch Singles und EPs mit; umstellen lässt sich das im Abo unter „Auch Singles und EPs“.') +
      h('Anmeldung nach einem halben Jahr erneuern') +
      p('Spotify lässt die Verbindung für das automatische Holen 180 Tage gelten. Verlängern kann das nur ein Mensch, nicht die Box. Sie erinnert dich 14 Tage vorher auf der Startseite; dann einmal „Neu mit Spotify verbinden“ antippen.'),
  ],
  [
    'spielzeit',
    'time',
    'Spielzeit',
    'Limits, Ruhezeiten, Schlaftimer, Verlauf',
    li(
      '<b>Tageslimits</b>: Minuten je Wochentag. 0 sperrt den Tag. Ist die Zeit um, darf je nach Einstellung der Titel oder das Album noch zu Ende laufen.',
      '<b>Ruhezeiten</b>: Zeitfenster, in denen die Box nichts Neues spielt, z. B. „Gute Nacht“ von 19:30 bis 6:30 Uhr.',
      '<b>Sofort-Aktionen</b>: „+15 min“, „Ruhe sofort“ und „Durchsage“ (die Box spricht deinen Text).',
      '<b>Schlaftimer</b>: Die Musik wird am Ende leiser, dann geht die Box aus.',
      '<b>Hör-Verlauf</b>: was wann wie lange lief, 30 Tage lang. Er bleibt auf der Box.',
    ),
  ],
  [
    'suche',
    'search',
    'Suche und Wünsche des Kindes',
    'Lupe am Display, Freigaben',
    p('Ab Werk aus. Unter Einstellungen › Suche am Display schaltest du jeden Teil einzeln ein.') +
      li('<b>Nur in der Suche</b>: Du gibst Sachen frei, das Kind findet sie und holt sie sich selbst.', '<b>Wünsche</b>: Das Kind sucht bei Spotify und wünscht sich etwas. Auf die Box kommt es erst, wenn du es unter Bibliothek › Wünsche freigibst.', '<b>Songs und Playlists</b>: Das Kind sammelt einzelne Songs in eigenen Playlists.'),
  ],
  [
    'ton',
    'vol',
    'Ton und Kopfhörer',
    'Hörschutz, Lautstärke angleichen, Bluetooth',
    li(
      '<b>Maximum (Hörschutz)</b>: lauter wird die Box nie, auch nicht über die Eltern-Seite.',
      '<b>Eigenes Maximum für Kopfhörer</b>: gilt, solange über Bluetooth gespielt wird.',
      '<b>Lautstärke angleichen</b>: macht leise Podcasts und Sender lauter und laute leiser, „Sanft“ oder „Kräftig“. Spotify bleibt, wie es ist.',
      '<b>Beim Einschalten</b>: eine feste Lautstärke oder wie zuletzt. Mit fester Lautstärke startet auch jeder neu verbundene Kopfhörer damit, egal wie laut er vorher am Handy war.',
      '<b>Kopfhörer zu leise oder zu laut?</b> Lauter und leiser regelt nur die Box. Stelle den Kopfhörer einmal an seinen eigenen Tasten auf eine mittlere Lautstärke, danach alles an der Box.',
    ) +
      p('Alles unter Einstellungen › Lautstärke.') +
      h('Kopfhörer koppeln') +
      ol('Den Kopfhörer in den Kopplungsmodus bringen (meist lange drücken, bis er blinkt).', 'Einstellungen › Bluetooth › <b>Suchen</b>, dann <b>Koppeln</b>. Geht auch am Display.', 'Im Player zwischen Lautsprecher und Kopfhörer wechseln.') +
      p('Soll das Kind das nicht selbst können: Einstellungen › Display &amp; Bedienung › „Box oder Kopfhörer am Display wählen“ ausschalten.'),
  ],
  [
    'aussehen',
    'pal',
    'Aussehen und Anzeige',
    'Themes, Bilder, Helligkeit, Texte',
    li(
      '<b>Aussehen</b>: Farben des Displays; ein Tipp stellt sofort um.',
      '<b>Ansicht</b>: ein großes Cover oder drei gleich große, Scrollleiste, Kopfzeile.',
      '<b>Start- und Wartungsbilder</b>: beim Hochfahren, beim Update und beim Ausschalten; auch ein eigenes Foto.',
      '<b>Texte auf dem Display</b>: was bei Tageslimit und Ruhezeit dasteht.',
      '<b>Display &amp; Bedienung</b>: Helligkeit, abends dunkler, Rubriken, Haltezeiten, Podcasts.',
    ),
  ],
  [
    'strom',
    'power',
    'Ein- und Ausschalten',
    'Taster, Lampe, von selbst aus',
    li(
      '<b>Ausschalten</b>: den Taster gedrückt halten (ab Werk 3 Sekunden), oder über die Einstellungen am Display oder auf der Eltern-Seite. Erst danach den Strom trennen.',
      '<b>Von selbst aus</b>: wenn eine Weile nichts läuft und niemand etwas drückt.',
      '<b>Lampe im Taster</b>: hell bei leuchtendem Display, gedimmt, wenn es dunkel ist; beim Ausschalten blinkt sie. Helligkeit und Anschluss (GPIO) stehen unter Einstellungen › Ein- und Ausschalten. Ein anderer Anschluss gilt nach einem Neustart.',
    ),
  ],
  [
    'netz',
    'wifi',
    'WLAN und Sicherheit',
    'Netze, verstecktes WLAN, Passwort, HTTPS',
    p('Einstellungen › WLAN:') +
      li(
        '<b>Verbinden</b>: Netz antippen und das Passwort eingeben. Die Box merkt es sich.',
        '<b>Anderes WLAN</b>: ein WLAN, das seinen Namen nicht zeigt, oder per WPS-Taste am Router.',
        '<b>Passwort</b>: das Passwort eines gespeicherten WLANs ändern, z. B. nach einem neuen Router.',
        '<b>WLAN neu starten</b>: hilft, wenn die Box das Netz verloren hat. Hängt es, versucht sie das auch von selbst.',
      ) +
      h('Sicherheit') +
      li('Die Eltern-Seite antwortet nur Geräten im Heimnetz.', 'Unter „Verschlüsselung (HTTPS)“ steht, wie ein Gerät dem Zertifikat der Box vertraut. Dann warnt der Browser nicht mehr.', 'Unter „Passwort &amp; Anmeldung“ siehst du alle angemeldeten Geräte und kannst sie abmelden.'),
  ],
  [
    'wartung',
    'save',
    'Backup, Updates, Umzug',
    'Sichern, einspielen, von und zur MuPiBox',
    h('Backup') +
      p('Einstellungen › Backup › <b>Backup herunterladen</b>. „Backup einspielen“ holt alles zurück. Darin sind Bibliothek, eigene Cover, Einstellungen und Spielzeit, aber weder Passwort noch Spotify-Schlüssel.') +
      h('Von einer MuPiBox zur ZePoBox') +
      ol('An der MuPiBox: Einstellungen › Backup, das Backup der <b>Einstellungen</b> herunterladen (eine ZIP-Datei).', 'Hier: Einstellungen › Backup › Datei wählen › <b>Backup einspielen</b>.', 'Die Seite sagt, was übernommen wurde und was es hier nicht gibt (z. B. eigene Dateien, TIDAL).') +
      h('Von der ZePoBox zur MuPiBox') +
      ol('Hier: <b>Backup für die MuPiBox</b> herunterladen.', 'An der MuPiBox unter Einstellungen › Backup wiederherstellen.', 'Dort kurz Passwort und Ton-Ausgabe ansehen.') +
      p('In dieser Datei stehen wie bei der MuPiBox auch die Spotify-Zugangsdaten. Bitte sicher aufheben.') +
      h('Updates') +
      p('Gibt es eine neue Version, steht das auf der Startseite. Einstellungen › Updates › „Aktualisieren“; das dauert 5 bis 15 Minuten, dabei nicht ausschalten. Startet die neue Version nicht, kommt die vorige von selbst zurück.') +
      p('Dort wählst du auch, woher die Box ihre Versionen holt:') +
      li('<b>Stabil</b>: die geprüfte Version für den Alltag. Sie heißt v1.0, v1.1 …', '<b>Entwicklung</b>: der allerneueste Stand, kann Fehler haben.', '<b>Letzter Tag</b>: ein festgehaltener Entwicklungsstand mit Datum im Namen.') +
      p('Die nächsten Updates kommen aus dem Kanal, den du zuletzt installiert hast. Manche Boxen bieten nur „Stabil“ an: Das wurde beim Bau ihrer SD-Karte so festgelegt.'),
  ],
  [
    'hilfe',
    'info',
    'Wenn etwas nicht geht',
    'Kein Ton, kein WLAN, Spotify spielt nicht',
    h('Die Eltern-Seite öffnet sich nicht') +
      ol('Ist die Box an und das Handy im selben WLAN (nicht im Gast-WLAN)?', 'Am Display unter „Eltern-Seite“ steht die richtige Adresse. Sie kann sich ändern.', 'Router und Box einmal neu starten.') +
      h('Kein Ton') +
      li('Lautstärke und Maximum ansehen.', 'Im Player prüfen, ob „Hören mit“ auf einem Kopfhörer steht.', 'Die Box neu starten.') +
      h('Spotify spielt nicht') +
      li('Hat das Konto Premium, und spielt es gerade nicht auf einem anderen Gerät? Spotify spielt immer nur an einer Stelle.', 'Einstellungen › Neu starten &amp; Ausschalten › „Spotify neu starten“.', 'Steht auf der Startseite ein Hinweis zu Spotify? Antippen, er führt zur richtigen Stelle.') +
      h('Ein Podcast lädt nicht') +
      li('Der Anbieter kann kurz nicht erreichbar sein. Später noch einmal versuchen.', 'Gespeicherte Folgen spielen auch ohne WLAN.') +
      h('Neue Playlist taucht nicht auf') +
      li('Beginnt ihr Name mit den Wörtern, die du unter „Automatisch von Spotify holen“ eingestellt hast?', 'Bibliothek › Spotify › „Jetzt abgleichen“.') +
      h('Nichts davon hilft') +
      p('Einstellungen › <b>Zustand &amp; Fehlerberichte</b> zeigt, wo es hakt, und „Problem jetzt melden“ schickt einen anonymen Bericht. Unter „Protokolle“ steht, was die Box zuletzt gemeldet hat. Bleibt der Ton weg, obwohl etwas läuft: noch nicht neu starten, sondern dort zuerst „Ton“ herunterladen.'),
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
